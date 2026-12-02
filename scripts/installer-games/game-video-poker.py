import itertools
import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(r, g, b):
    return (_clamp(r), _clamp(g), _clamp(b))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _scale_rgb(c, k):
    return (_clamp(c[0] * k), _clamp(c[1] * k), _clamp(c[2] * k))


_SENTINEL = object()

RANKS = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"]
RANK_VAL = {r: i + 2 for i, r in enumerate(RANKS)}
SUITS = ["♠", "♥", "♦", "♣"]
COIN_VAL = 20

# Authentic 9/6 Full-Pay Jacks or Better (99.54% RTP at 5-coin MAX BET: Royal 800x!)
PAYTABLE = [
    ("ROYAL FLUSH", (250, 500, 750, 1000, 4000)),
    ("STRAIGHT FLUSH", (50, 100, 150, 200, 250)),
    ("FOUR OF A KIND", (25, 50, 75, 100, 125)),
    ("FULL HOUSE", (9, 18, 27, 36, 45)),
    ("FLUSH", (6, 12, 18, 24, 30)),
    ("STRAIGHT", (4, 8, 12, 16, 20)),
    ("THREE OF A KIND", (3, 6, 9, 12, 15)),
    ("TWO PAIR", (2, 4, 6, 8, 10)),
    ("JACKS OR BETTER", (1, 2, 3, 4, 5)),
]
PAY_IDX = {nm: i for i, (nm, _) in enumerate(PAYTABLE)}

DEFAULT_THEME = {
    "key": "neon-cabinet",
    "name": "NEON JoB CABINET",
    "bg": (8, 11, 28),
    "bg2": (14, 20, 48),
    "panel": (16, 20, 40),
    "border": (68, 122, 212),
    "text": (238, 246, 255),
    "muted": (132, 160, 206),
    "accent": (72, 232, 255),
    "accent2": (255, 88, 178),
    "good": (106, 246, 158),
    "warn": (255, 204, 72),
    "bad": (252, 78, 108),
    "gold": (255, 224, 96),
}


def _eval_job(cards, coins=5):
    vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
    suits = [s for _, s in cards]
    is_flush = len(set(suits)) == 1
    uniq = sorted(set(vals), reverse=True)
    is_straight = len(uniq) == 5 and (uniq[0] - uniq[4] == 4 or uniq == [14, 5, 4, 3, 2])
    cidx = max(0, min(4, coins - 1))
    if is_straight and is_flush:
        nm = "ROYAL FLUSH" if (uniq[0] == 14 and uniq[4] == 10) else "STRAIGHT FLUSH"
        return nm, PAYTABLE[PAY_IDX[nm]][1][cidx]
    counts = {}
    for v in vals:
        counts[v] = counts.get(v, 0) + 1
    groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)
    if groups[0][0] == 4:
        nm = "FOUR OF A KIND"
    elif groups[0][0] == 3 and groups[1][0] == 2:
        nm = "FULL HOUSE"
    elif is_flush:
        nm = "FLUSH"
    elif is_straight:
        nm = "STRAIGHT"
    elif groups[0][0] == 3:
        nm = "THREE OF A KIND"
    elif groups[0][0] == 2 and groups[1][0] == 2:
        nm = "TWO PAIR"
    elif groups[0][0] == 2 and groups[0][1] >= 11:
        nm = "JACKS OR BETTER"
    else:
        return "NO WIN", 0
    return nm, PAYTABLE[PAY_IDX[nm]][1][cidx]


def _optimal_hold(cards):
    """9/6 Jacks or Better optimal hold advisor (99.54% EV strategy)."""
    vals = [RANK_VAL[r] for r, _ in cards]
    suits = [s for _, s in cards]
    name, pay = _eval_job(cards, 1)

    if name in ("ROYAL FLUSH", "STRAIGHT FLUSH", "FULL HOUSE"):
        return [True] * 5, f"PAT {name}"
    if name == "FOUR OF A KIND":
        cnts = {v: vals.count(v) for v in set(vals)}
        q = max(cnts, key=cnts.get)
        return [v == q for v in vals], "HOLD QUADS"

    royal_set = {10, 11, 12, 13, 14}
    for s in SUITS:
        idxs = [i for i in range(5) if suits[i] == s and vals[i] in royal_set]
        if len(idxs) == 4:
            return [i in idxs for i in range(5)], "4 TO ROYAL"

    if name in ("FLUSH", "STRAIGHT"):
        return [True] * 5, f"PAT {name}"
    if name == "THREE OF A KIND":
        cnts = {v: vals.count(v) for v in set(vals)}
        t = max(cnts, key=cnts.get)
        return [v == t for v in vals], "HOLD TRIPS"

    for comb in itertools.combinations(range(5), 4):
        if len({suits[i] for i in comb}) == 1:
            sv = sorted(vals[i] for i in comb)
            if len(set(sv)) == 4 and (sv[3] - sv[0] <= 4 or set(sv).issubset({14, 2, 3, 4, 5})):
                return [i in comb for i in range(5)], "4 TO STR FLUSH"

    if name == "TWO PAIR":
        cnts = {v: vals.count(v) for v in set(vals)}
        return [cnts[v] == 2 for v in vals], "HOLD TWO PAIR"
    if name == "JACKS OR BETTER":
        cnts = {v: vals.count(v) for v in set(vals)}
        return [cnts[v] == 2 for v in vals], "HOLD HIGH PAIR"

    for s in SUITS:
        idxs = [i for i in range(5) if suits[i] == s and vals[i] in royal_set]
        if len(idxs) == 3:
            return [i in idxs for i in range(5)], "3 TO ROYAL"

    for s in SUITS:
        idxs = [i for i in range(5) if suits[i] == s]
        if len(idxs) == 4:
            return [i in idxs for i in range(5)], "4 TO FLUSH"

    cnts = {v: vals.count(v) for v in set(vals)}
    for v, c in cnts.items():
        if c == 2:
            return [val == v for val in vals], "HOLD LOW PAIR"

    for comb in itertools.combinations(range(5), 4):
        sv = sorted(vals[i] for i in comb)
        if len(set(sv)) == 4 and sv[3] - sv[0] == 3 and sv[0] >= 2 and sv[3] <= 13:
            return [i in comb for i in range(5)], "4 TO OPEN STR"

    highs = [i for i in range(5) if vals[i] >= 11]
    for s in SUITS:
        sh = [i for i in highs if suits[i] == s]
        if len(sh) >= 2:
            return [i in sh[:2] for i in range(5)], "2 SUITED HIGH"

    for comb in itertools.combinations(range(5), 3):
        if len({suits[i] for i in comb}) == 1:
            sv = sorted(vals[i] for i in comb)
            if len(set(sv)) == 3 and sv[2] - sv[0] <= 4:
                return [i in comb for i in range(5)], "3 TO STR FLUSH"

    if len(highs) >= 2:
        pick = sorted(highs, key=lambda i: vals[i])[:2]
        return [i in pick for i in range(5)], "2 HIGH CARDS"

    for s in SUITS:
        t_idx = [i for i in range(5) if suits[i] == s and vals[i] == 10]
        h_idx = [i for i in range(5) if suits[i] == s and vals[i] in (11, 12, 13)]
        if t_idx and h_idx:
            return [i in (t_idx[0], h_idx[0]) for i in range(5)], "SUITED 10+HIGH"

    if highs:
        return [i == highs[0] for i in range(5)], "1 HIGH CARD"

    return [False] * 5, "DRAW 5 NEW"


def _card_pips_9x7(rk, su):
    if rk == "A":
        return ("  ╭✦╮  ", f"  │{su}│  ", "  ╰✦╯  ")
    if rk == "2":
        return (f"   {su}   ", "       ", f"   {su}   ")
    if rk == "3":
        return (f"   {su}   ", f"   {su}   ", f"   {su}   ")
    if rk == "4":
        return (f" {su}   {su} ", "       ", f" {su}   {su} ")
    if rk == "5":
        return (f" {su}   {su} ", f"   {su}   ", f" {su}   {su} ")
    if rk == "6":
        return (f" {su}   {su} ", f" {su}   {su} ", f" {su}   {su} ")
    if rk == "7":
        return (f" {su} {su} {su} ", f" {su}   {su} ", f" {su}   {su} ")
    if rk == "8":
        return (f" {su} {su} {su} ", f" {su}   {su} ", f" {su} {su} {su} ")
    if rk == "9":
        return (f" {su} {su} {su} ", f" {su} {su} {su} ", f" {su} {su} {su} ")
    if rk == "10":
        return (f" {su} {su} {su} ", f"{su} {su} {su} {su}", f" {su} {su} {su} ")
    if rk == "J":
        return (" ╭─┬─╮ ", f" │{su}J{su}│ ", " ╰─┴─╯ ")
    if rk == "Q":
        return (" ╭✧★✧╮ ", f" │{su}Q{su}│ ", " ╰═╤═╯ ")
    return (" ╔▲★▲╗ ", f" ║{su}K{su}║ ", " ╚═╩═╝ ")


class Game:
    V2_KEYS = True
    TITLE = "NEON 9/6 VIDEO POKER"
    CONTROLS = "[1-5] Hold карты · [←→] Курсор/Ставка · [↑↓] Hold · [Space/Enter] Draw/Deal · [c/x] Opt/Double 2x · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.bankroll = 1000
        self.coins = 5
        self.bet = self.coins * COIN_VAL
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.flash_kind = "good"

        self.deck = []
        self.hand = []
        self.held = [False] * 5
        self.opt_mask = [False] * 5
        self.opt_reason = ""
        self.cur = 0
        self.phase = "HOLD"  # HOLD | RESULT | DOUBLE | DOUBLE_RES
        self.made_name = "NO WIN"
        self.pending_win = 0
        self.dbl_streak = 0
        self.dbl_cards = []
        self.dbl_pick = -1
        self.hands_played = 0
        self.hands_won = 0

        self.banner = ""
        self.banner_kind = "accent"
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.t = 0.0
        self.particles = []

        self._rebuild_bg()
        self._reset_session(announce=False)

    def _log(self, msg, kind="muted"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 24:
            self.log_lines = self.log_lines[-24:]

    def _note_delta(self, delta):
        if delta != 0:
            self.delta_val = delta
            self.delta_t = 2.6

    def _palette(self):
        th = self.theme
        bg = _rgb(*th["bg"])
        bg2 = _rgb(*th["bg2"])
        panel = _rgb(*th["panel"])
        border = _rgb(*th["border"])
        text = _rgb(*th["text"])
        muted = _rgb(*th["muted"])
        accent = _rgb(*th["accent"])
        accent2 = _rgb(*th["accent2"])
        good = _rgb(*th["good"])
        warn = _rgb(*th["warn"])
        bad = _rgb(*th["bad"])
        gold = _rgb(*th["gold"])

        crt_tint = (14, 24, 68)
        crt_dark = _lerp_rgb(bg, crt_tint, 0.25)
        crt_mid = _lerp_rgb(bg2, crt_tint, 0.30)
        crt_lit = _lerp_rgb(_lerp_rgb(bg2, panel, 0.55), (26, 46, 108), 0.32)
        bezel_bg = _scale_rgb(bg, 0.78)
        pay_bg = _lerp_rgb(bg, panel, 0.55)
        pay_col_hi = _lerp_rgb(pay_bg, accent, 0.16)
        pay_row_hi = _lerp_rgb(gold, (145, 86, 14), 0.52)
        return {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "crt_dark": crt_dark, "crt_mid": crt_mid, "crt_lit": crt_lit,
            "bezel_bg": bezel_bg, "pay_bg": pay_bg, "pay_col_hi": pay_col_hi, "pay_row_hi": pay_row_hi,
        }

    def set_theme(self, theme):
        if isinstance(theme, dict):
            for k in DEFAULT_THEME:
                if k in theme:
                    v = theme[k]
                    if isinstance(v, (tuple, list)) and len(v) == 3:
                        self.theme[k] = _rgb(v[0], v[1], v[2])
                    else:
                        self.theme[k] = v
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.particles = [p for p in self.particles if 0 <= p[0] < self.w and 1 <= p[1] < self.h - 1]
        self._rebuild_bg()

    def _layout_metrics(self):
        w = self.w
        wide = w >= 110
        panel_w = max(32, min(62, int(w * 0.27))) if wide else (23 if w >= 76 else 19)
        return wide, w - panel_w, panel_w

    def _rebuild_bg(self):
        w, h = self.w, self.h
        p = self._palette()
        self._pal = p
        self._ansi_cache.clear()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[None] * w for _ in range(h)]
        bg_bg = [[p["bg"]] * w for _ in range(h)]

        wide, stage_w, panel_w = self._layout_metrics()
        hud_bg = _scale_rgb(p["bg"], 0.85)
        bar_bg = _scale_rgb(p["panel"], 0.85)
        for c in range(w):
            bg_bg[0][c] = hud_bg
            bg_bg[h - 1][c] = bar_bg

        # Vintage Neon Arcade CRT Cabinet Bezel in left stage (rows 1..h-2, cols 0..stage_w-1)
        x0, x1 = 1, stage_w - 2
        y0, y1 = 1, h - 2
        cx = (x0 + x1) * 0.5
        cy = (y0 + y1) * 0.56
        rx = max(10.0, (x1 - x0) * 0.50)
        ry = max(6.0, (y1 - y0) * 0.52)

        for r in range(1, h - 1):
            dy2 = ((r - cy) / ry) ** 2
            for c in range(stage_w):
                if r == y0 or r == y1 or c <= x0 or c >= x1:
                    bg_bg[r][c] = p["bezel_bg"]
                else:
                    d = ((c - cx) / rx) ** 2 + dy2
                    if d < 0.36:
                        bg_bg[r][c] = p["crt_lit"]
                    elif d < 0.78:
                        bg_bg[r][c] = p["crt_mid"]
                    else:
                        bg_bg[r][c] = p["crt_dark"]

        # Glowing double neon bezel frame around CRT stage
        neon_bdr = p["accent"]
        bg_ch[y0][x0], bg_fg[y0][x0] = "╔", neon_bdr
        bg_ch[y0][x1], bg_fg[y0][x1] = "╗", neon_bdr
        bg_ch[y1][x0], bg_fg[y1][x0] = "╚", neon_bdr
        bg_ch[y1][x1], bg_fg[y1][x1] = "╝", neon_bdr
        for c in range(x0 + 1, x1):
            bg_ch[y0][c], bg_fg[y0][c] = "═", neon_bdr
            bg_ch[y1][c], bg_fg[y1][c] = "═", neon_bdr
        for r in range(y0 + 1, y1):
            bg_ch[r][x0], bg_fg[r][x0] = "║", neon_bdr
            bg_ch[r][x1], bg_fg[r][x1] = "║", neon_bdr
        # Corner neon rivets
        if stage_w >= 40 and h >= 18:
            for rr in (y0 + 1, y1 - 1):
                bg_ch[rr][x0 + 1], bg_fg[rr][x0 + 1] = "◈", p["accent2"]
                bg_ch[rr][x1 - 1], bg_fg[rr][x1 - 1] = "◈", p["accent2"]

        # Right Cabinet HUD & Event Log panel
        px0 = stage_w
        panel_bg = p["panel"]
        panel_hdr = _lerp_rgb(p["panel"], p["bg2"], 0.55)
        bdr = p["border"]
        for r in range(1, h - 1):
            for c in range(px0, w):
                bg_bg[r][c] = panel_hdr if r <= 2 else panel_bg
            bg_ch[r][px0] = "║"
            bg_fg[r][px0] = bdr
            bg_ch[r][w - 1] = "║"
            bg_fg[r][w - 1] = bdr
        bg_ch[1][px0], bg_ch[1][w - 1] = "╔", "╗"
        bg_ch[h - 2][px0], bg_ch[h - 2][w - 1] = "╚", "╝"
        for c in range(px0 + 1, w - 1):
            bg_ch[1][c], bg_fg[1][c] = "═", bdr
            bg_ch[h - 2][c], bg_fg[h - 2][c] = "═", bdr

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            self.particles.append([
                x + random.uniform(-2.5, 2.5),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl, ttl, rgb0, rgb1,
            ])

    def _reset_session(self, announce=True):
        self.bankroll = 1000
        self.coins = 5
        self.bet = self.coins * COIN_VAL
        self.pending_win = 0
        self.dbl_streak = 0
        self.hands_played = 0
        self.hands_won = 0
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.particles = []
        self.log_lines = []
        self._log("9/6 Full-Pay JoB · 99.54% RTP (5-Coin Max)", "gold")
        if announce:
            self._log("Cabinet reset · Bankroll 1000 CR", "accent")
        self._deal(from_user=False)
        self.score = float(self.bankroll + self.bet)
        self.best = max(self.best, 1000)

    def _collect_pending(self):
        if self.pending_win > 0:
            got = self.pending_win
            self.bankroll += got
            self.pending_win = 0
            self._note_delta(got)
            self._log(f"COLLECTED +{got} CR to bankroll", "good")
            self.best = max(self.best, self.bankroll)

    def _deal(self, from_user=True):
        self._collect_pending()
        self.bet = self.coins * COIN_VAL
        if self.bankroll < self.bet:
            self.bankroll = 1000
            self._note_delta(1000)
            self._log("CREDIT INSERT +1000 CR", "gold")
            if from_user:
                self.sfx.play("coin")
        self.bankroll -= self.bet
        self.hands_played += 1

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.hand = [self.deck.pop() for _ in range(5)]
        self.held = [False] * 5
        self.cur = 0
        self.phase = "HOLD"
        self.dbl_streak = 0
        self.opt_mask, self.opt_reason = _optimal_hold(self.hand)
        self.made_name, _ = _eval_job(self.hand, self.coins)
        self.banner = "[1-5] HOLD  ·  [←→/↑] CURSOR  ·  [c/x] APPLY 9/6 OPT  ·  [Space/Enter] DRAW"
        self.banner_kind = "accent"
        hand_s = " ".join(f"{r}{s}" for r, s in self.hand)
        self._log(f"#{self.hands_played} Bet {self.bet}CR ({self.coins}c): {hand_s}", "accent")
        if self.made_name != "NO WIN":
            self._log(f"Dealt made hand: {self.made_name}!", "gold")
        self.score = float(self.bankroll)

    def _draw_cards(self):
        replaced = 0
        for i in range(5):
            if not self.held[i]:
                self.hand[i] = self.deck.pop()
                replaced += 1
        name, coin_pay = _eval_job(self.hand, self.coins)
        self.made_name = name
        self.phase = "RESULT"
        if coin_pay > 0:
            self.hands_won += 1
            self.pending_win = coin_pay * COIN_VAL
            big = coin_pay >= 6 * self.coins
            self.border_flash = 0.34 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.flash_t = 0.55 if big else 0.36
            self.flash_kind = "gold" if big else "good"
            self.banner = f"★ {name}! +{self.pending_win} CR  ·  [c/x/↑] DOUBLE 2x  ·  [Space/Enter] COLLECT ★"
            self.banner_kind = "gold" if big else "good"
            self._log(f"DRAW ({replaced}): {name}! +{self.pending_win} CR", "gold" if big else "good")
            self._sparks(self.w * 0.36, self.h * 0.58, 22 if big else 14, self._pal["gold"], self._pal["accent"])
            self.sfx.play("win" if big else "coin")
            self.best = max(self.best, self.bankroll + self.pending_win)
        else:
            self.pending_win = 0
            self.banner = "NO WIN  ·  [Space/Enter] DEAL NEXT  ·  [←→] COINS (1-5)"
            self.banner_kind = "muted"
            self._log(f"DRAW ({replaced}): No win (-{self.bet} CR)", "muted")
            self.sfx.play("deflect")
        self.score = float(self.bankroll + self.pending_win)

    def _start_double(self):
        if self.pending_win <= 0:
            return
        deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(deck)
        self.dbl_cards = [deck.pop() for _ in range(5)]
        self.dbl_pick = -1
        self.cur = 1
        self.phase = "DOUBLE"
        dlr = f"{self.dbl_cards[0][0]}{self.dbl_cards[0][1]}"
        self.banner = f"DOUBLE-UP ({self.pending_win}->{self.pending_win * 2}): BEAT {dlr}! [1-4] OR [←→+Space]"
        self.banner_kind = "gold"
        self._log(f"DOUBLE-UP! Beat Dealer {dlr} for {self.pending_win * 2} CR", "warn")
        self.sfx.play("boost")

    def _resolve_double(self, pick_idx):
        self.dbl_pick = pick_idx
        self.phase = "DOUBLE_RES"
        dv = RANK_VAL[self.dbl_cards[0][0]]
        pv = RANK_VAL[self.dbl_cards[pick_idx][0]]
        dc = f"{self.dbl_cards[0][0]}{self.dbl_cards[0][1]}"
        pc = f"{self.dbl_cards[pick_idx][0]}{self.dbl_cards[pick_idx][1]}"
        if pv > dv:
            self.pending_win *= 2
            self.dbl_streak += 1
            self.border_flash = 0.32
            self.border_flash_col = 226
            self.flash_t = 0.50
            self.flash_kind = "gold"
            self.banner = f"★ DOUBLED x{self.dbl_streak}! {pc} > {dc} = {self.pending_win} CR · [c/↑] AGAIN · [Space] COLLECT ★"
            self.banner_kind = "gold"
            self._log(f"DOUBLE WIN x{self.dbl_streak}! {pc}>{dc} -> {self.pending_win} CR", "gold")
            self._sparks(self.w * 0.36, self.h * 0.58, 20, self._pal["gold"], self._pal["good"])
            self.sfx.play("win")
            self.best = max(self.best, self.bankroll + self.pending_win)
        elif pv == dv:
            self.banner = f"TIE PUSH ({pc} = {dc}) · {self.pending_win} CR · [c/↑] RETRY · [Space] COLLECT"
            self.banner_kind = "accent"
            self._log(f"DOUBLE TIE ({pc} = {dc}) — pot kept {self.pending_win}", "accent")
            self.sfx.play("select")
        else:
            lost = self.pending_win
            self.pending_win = 0
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.flash_t = 0.40
            self.flash_kind = "bad"
            self.banner = f"DOUBLE LOST! {pc} < {dc} (-{lost} CR) · [Space/Enter] DEAL NEXT"
            self.banner_kind = "bad"
            self._log(f"DOUBLE BUST! {pc} < {dc} (lost {lost} CR)", "bad")
            self._sparks(self.w * 0.36, self.h * 0.58, 14, self._pal["warn"], self._pal["bad"])
            self.sfx.play("crash")
        self.score = float(self.bankroll + self.pending_win)

    def _toggle_hold(self, idx):
        self.cur = idx
        self.held[idx] = not self.held[idx]
        c = self.hand[idx]
        st = "HELD" if self.held[idx] else "RELEASED"
        self._log(f"Card #{idx + 1} ({c[0]}{c[1]}) {st}", "gold" if self.held[idx] else "muted")
        self.sfx.play("jump" if self.held[idx] else "select")

    def on_key(self, action):
        self.last_input_t = time.monotonic()
        self.ever_played = True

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
            self._reset_session(announce=True)
            self.sfx.play("select")
            return

        if self.phase == "HOLD":
            if action in ("1", "2", "3", "4", "5"):
                self._toggle_hold(int(action) - 1)
            elif action == "left":
                self.cur = (self.cur - 1) % 5
                self.sfx.play("select")
            elif action == "right":
                self.cur = (self.cur + 1) % 5
                self.sfx.play("select")
            elif action in ("up", "down", "jump"):
                self._toggle_hold(self.cur)
            elif action == "slow":
                self.held = list(self.opt_mask)
                self._log(f"Applied 9/6 OPT: {self.opt_reason}", "good")
                self.sfx.play("boost")
            elif action in ("space", "enter", "action"):
                self._draw_cards()
        elif self.phase in ("RESULT", "DOUBLE_RES"):
            if action in ("slow", "up", "jump") and self.pending_win > 0:
                self._start_double()
            elif action == "left":
                self.coins = 5 if self.coins <= 1 else self.coins - 1
                self.bet = self.coins * COIN_VAL
                self._log(f"Next bet: {self.coins} coin(s) = {self.bet} CR", "accent")
                self.sfx.play("select")
            elif action == "right":
                self.coins = 1 if self.coins >= 5 else self.coins + 1
                self.bet = self.coins * COIN_VAL
                self._log(f"Next bet: {self.coins} coin(s) = {self.bet} CR", "accent")
                self.sfx.play("select")
            elif action in ("space", "enter", "action"):
                self._deal(from_user=True)
                self.sfx.play("select")
        elif self.phase == "DOUBLE":
            if action in ("1", "2", "3", "4"):
                pick = int(action)
                self.cur = pick
                self._resolve_double(pick)
            elif action == "left":
                self.cur = 4 if self.cur <= 1 else self.cur - 1
                self.sfx.play("select")
            elif action == "right":
                self.cur = 1 if self.cur >= 4 else self.cur + 1
                self.sfx.play("select")
            elif action in ("space", "enter", "action", "up", "jump"):
                self._resolve_double(self.cur)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.flash_t = max(0.0, self.flash_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0
        if self.particles:
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles if p[5] - dt > 0 and 1 <= p[0] < self.w - 1 and 1 <= p[1] < self.h - 1
            ]

    def render(self, use_color):
        w, h = self.w, self.h
        p = self._pal
        ch_grid = [r[:] for r in self._bg_ch]
        fg_grid = [r[:] for r in self._bg_fg]
        bg_grid = [r[:] for r in self._bg_bg]

        wide, stage_w, panel_w = self._layout_metrics()
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_grid[r][c] = ch
                fg_grid[r][c] = fg
                if bg is not None:
                    bg_grid[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None, shake=False):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            if shake:
                c += sh_x
            cr, fr, br = ch_grid[r], fg_grid[r], bg_grid[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                cr[cc] = ch
                fr[cc] = fg
                if bg is not None:
                    br[cc] = bg

        def fill_rect(r0, c0, rh, cw, bg, fg=None, ch=" "):
            for rr in range(max(0, r0), min(h, r0 + rh)):
                cr, fr, br = ch_grid[rr], fg_grid[rr], bg_grid[rr]
                for cc in range(max(0, c0), min(w, c0 + cw)):
                    cr[cc] = ch
                    fr[cc] = fg
                    br[cc] = bg

        def draw_shadow(top_r, cx, cw, ch_h):
            if not use_color:
                return
            for rr in range(top_r + 1, min(h - 2, top_r + ch_h + 1)):
                sc = cx + cw
                if 2 <= sc < stage_w - 2:
                    bg_grid[rr][sc] = _scale_rgb(bg_grid[rr][sc], 0.45)
            sr = top_r + ch_h
            if 2 <= sr < h - 2:
                for cc in range(max(2, cx + 1), min(stage_w - 2, cx + cw + 1)):
                    bg_grid[sr][cc] = _scale_rgb(bg_grid[sr][cc], 0.45)

        # Sparks behind cards
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            ix, iy = int(round(px)), int(round(py))
            if 3 <= ix < stage_w - 3 and 2 <= iy < h - 2:
                put(iy, ix, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        in_double = self.phase in ("DOUBLE", "DOUBLE_RES")
        cards_to_draw = self.dbl_cards if in_double else self.hand

        # === 1. VINTAGE NEON CABINET MARQUEE & 5-COIN PAYTABLE ===
        marq = " ✦ JACKS OR BETTER  ·  9/6 FULL-PAY VIDEO POKER  ·  99.54% RTP ✦ "
        if len(marq) > stage_w - 6:
            marq = " ✦ 9/6 JACKS OR BETTER ✦ "
        put_str(2, max(3, (stage_w - len(marq)) // 2), marq, p["gold"], p["bezel_bg"], max_x=stage_w - 2)

        if h >= 28 and stage_w >= 64:
            # Full authentic 9-row x 5-coin arcade cabinet paytable!
            pt_w = min(stage_w - 8, 66)
            pt_x = (stage_w - pt_w) // 2
            lbl_w = max(16, pt_w - 42)
            col_w = 7
            pt_top = 3
            fill_rect(pt_top, pt_x, 12, pt_w, p["pay_bg"], p["text"], " ")
            put_str(pt_top, pt_x, "╔" + "═" * (pt_w - 2) + "╗", p["gold"], p["pay_bg"])
            hdr = f" {'HAND':<{lbl_w}s}"
            put_str(pt_top + 1, pt_x + 1, hdr, p["accent"], p["pay_bg"])
            for ci in range(5):
                is_act_c = (ci + 1 == self.coins)
                cx_c = pt_x + 2 + lbl_w + ci * col_w
                chdr = f"{ci + 1} COIN".rjust(col_w) if ci == 0 else f"{ci + 1} C.".rjust(col_w)
                put_str(pt_top + 1, cx_c, chdr, p["gold"] if is_act_c else p["muted"], p["pay_col_hi"] if is_act_c else p["pay_bg"])
            for rr in range(pt_top + 1, pt_top + 11):
                put(rr, pt_x, "║", p["gold"], p["pay_bg"])
                put(rr, pt_x + pt_w - 1, "║", p["gold"], p["pay_bg"])
            for pi, (nm, mults) in enumerate(PAYTABLE):
                rr = pt_top + 2 + pi
                row_hit = (not in_double) and (nm == self.made_name) and self.phase in ("HOLD", "RESULT")
                r_bg = p["pay_row_hi"] if row_hit else p["pay_bg"]
                r_fg = (255, 252, 200) if row_hit else p["gold"]
                put_str(rr, pt_x + 1, f"{'▶' if row_hit else ' '}{nm:<{lbl_w}s}"[: lbl_w + 1], r_fg, r_bg)
                for ci, mv in enumerate(mults):
                    is_act_c = (ci + 1 == self.coins)
                    cx_c = pt_x + 2 + lbl_w + ci * col_w
                    c_bg = p["pay_row_hi"] if row_hit else (p["pay_col_hi"] if is_act_c else p["pay_bg"])
                    c_fg = (255, 255, 215) if (row_hit and is_act_c) else (p["gold"] if is_act_c else p["text"])
                    put_str(rr, cx_c, f"{mv * COIN_VAL:6d} "[:col_w], c_fg, c_bg)
            put_str(pt_top + 11, pt_x, "╚" + "═" * (pt_w - 2) + "╝", p["gold"], p["pay_bg"])
            after_pt_r = pt_top + 12
        else:
            # Compact 3-column paytable for 80x20
            pt_w = min(stage_w - 4, 72)
            pt_x = (stage_w - pt_w) // 2
            cw_p = max(14, (pt_w - 4) // 3)
            put_str(3, pt_x, "┌" + "─" * (pt_w - 2) + "┐", p["gold"], p["pay_bg"])
            for ri in range(3):
                rr = 4 + ri
                fill_rect(rr, pt_x, 1, pt_w, p["pay_bg"])
                put(rr, pt_x, "│", p["gold"], p["pay_bg"])
                put(rr, pt_x + pt_w - 1, "│", p["gold"], p["pay_bg"])
                for ci in range(3):
                    pidx = ci * 3 + ri
                    nm, mults = PAYTABLE[pidx]
                    hit = (not in_double) and (nm == self.made_name)
                    val = mults[self.coins - 1] * COIN_VAL
                    cell = f" {nm[:max(5, cw_p - 7)]:<{max(5, cw_p - 7)}s}{val:5d}"[:cw_p]
                    put_str(rr, pt_x + 2 + ci * cw_p, cell, (255, 252, 200) if hit else p["text"], p["pay_row_hi"] if hit else p["pay_bg"], max_x=pt_x + pt_w - 1)
            put_str(7, pt_x, "└" + "─" * (pt_w - 2) + "┘", p["gold"], p["pay_bg"])
            after_pt_r = 8

        # === 2. LIVE MADE-HAND / DOUBLE-UP RIBBON ===
        ribbon_r = after_pt_r + (1 if h >= 32 else 0)
        if in_double:
            steps = [self.pending_win * (2 ** k) for k in range(4)]
            lad = "★ DOUBLE-UP HI-LO LADDER:  " + "  ▶  ".join(f"{v} CR" for v in steps) + " ★"
            put_str(ribbon_r, max(3, (stage_w - len(lad)) // 2), lad, p["gold"], p["crt_dark"], max_x=stage_w - 2)
        else:
            if self.made_name != "NO WIN":
                pay_now = PAYTABLE[PAY_IDX[self.made_name]][1][self.coins - 1] * COIN_VAL
                m_str = f"  ★ {self.made_name}  ({pay_now} CR) ★  "
                put_str(ribbon_r, max(3, (stage_w - len(m_str)) // 2), m_str, p["gold"], p["pay_row_hi"], max_x=stage_w - 2)
            else:
                m_str = f"  BET: {self.coins} COINS ({self.bet} CR)  ·  SELECT CARDS TO HOLD  "
                put_str(ribbon_r, max(3, (stage_w - len(m_str)) // 2), m_str, p["accent"], max_x=stage_w - 2)

        # === 3. 5 HUGE 9x7 SUIT-PIPPED CARDS WITH HELD BANNERS & [1-5] KEYCAPS ===
        if h >= 28 and stage_w >= 64:
            cmode, cw, ch_h = "9x7", 9, 7
            gap = 3 if stage_w >= 76 else 2
        elif h >= 20 and stage_w >= 48:
            cmode, cw, ch_h = "7x5", 7, 5
            gap = 2
        else:
            cmode, cw, ch_h = "5x3", 5, 3
            gap = 1

        tot_cw = 5 * cw + 4 * gap
        x0_c = max(3, (stage_w - tot_cw) // 2)
        lift_ok = h >= 24
        card_area_top = ribbon_r + (3 if lift_ok else 2)
        card_area_bot = h - 5 - ch_h
        base_card_r = max(card_area_top, min(card_area_bot, (card_area_top + card_area_bot) // 2))

        for i in range(5):
            cx = x0_c + i * (cw + gap)
            is_cur = (i == self.cur) and (self.phase in ("HOLD", "DOUBLE"))
            is_held = (not in_double) and self.held[i]
            cr = base_card_r - (1 if (lift_ok and is_held) else 0)
            face_down = in_double and ((i > 0 and self.phase == "DOUBLE") or (i > 0 and self.phase == "DOUBLE_RES" and i != self.dbl_pick))

            # Glowing Top HELD / DEALER / PICK Banner
            badge_r = cr - 1
            if badge_r > ribbon_r:
                if in_double:
                    if i == 0:
                        put_str(badge_r, cx, " DEALER ".center(cw)[:cw], p["bad"], p["bezel_bg"])
                    elif self.phase == "DOUBLE_RES" and i == self.dbl_pick:
                        put_str(badge_r, cx, "★ PICK ★".center(cw)[:cw], (255, 252, 200), p["pay_row_hi"])
                    elif is_cur:
                        put_str(badge_r, cx, "▼ PICK ▼".center(cw)[:cw], p["accent"], p["crt_dark"])
                elif is_held:
                    put_str(badge_r, cx, "★ HELD ★".center(cw)[:cw], (255, 252, 205), p["pay_row_hi"])

            # Card Sprite (9x7 / 7x5 / 5x3)
            if cmode != "5x3":
                draw_shadow(cr, cx, cw, ch_h)
            if face_down:
                card_bg = (22, 34, 72)
                bdr = p["accent"] if is_cur else (104, 152, 228)
                pat_fg = (92, 144, 220)
                crest_fg = p["gold"]
                if cmode == "9x7":
                    put_str(cr, cx, "╭───────╮", bdr, card_bg, shake=True)
                    for idx, (ln, lfg) in enumerate((
                        ("◈─◇─◇─◈", pat_fg), ("│╱╲◈╱╲│", pat_fg),
                        ("◇◈✦★✦◈◇", crest_fg), ("│╲╱◈╲╱│", pat_fg), ("◈─◇─◇─◈", pat_fg),
                    )):
                        put(cr + 1 + idx, cx, "│", bdr, card_bg, shake=True)
                        put_str(cr + 1 + idx, cx + 1, ln, lfg, card_bg, shake=True)
                        put(cr + 1 + idx, cx + 8, "│", bdr, card_bg, shake=True)
                    put_str(cr + 6, cx, "╰───────╯", bdr, card_bg, shake=True)
                elif cmode == "7x5":
                    put_str(cr, cx, "╭─────╮", bdr, card_bg, shake=True)
                    put_str(cr + 1, cx, "│╱╲◈╱╲│", pat_fg, card_bg, shake=True)
                    put_str(cr + 2, cx, "│◇✦★✦◇│", crest_fg, card_bg, shake=True)
                    put_str(cr + 3, cx, "│╲╱◈╲╱│", pat_fg, card_bg, shake=True)
                    put_str(cr + 4, cx, "╰─────╯", bdr, card_bg, shake=True)
                else:
                    put_str(cr, cx, "╭───╮", bdr, card_bg, shake=True)
                    put_str(cr + 1, cx, "│░◈░│", crest_fg, card_bg, shake=True)
                    put_str(cr + 2, cx, "╰───╯", bdr, card_bg, shake=True)
            else:
                rk, su = cards_to_draw[i]
                ink = (208, 28, 52) if su in ("♥", "♦") else (18, 24, 44)
                court_gold = (176, 122, 24)
                card_bg = (255, 248, 206) if is_held else (246, 244, 236)
                bdr = p["accent"] if is_cur else (p["gold"] if is_held else (162, 160, 168))
                if cmode == "9x7":
                    put_str(cr, cx, "╭───────╮", bdr, card_bg, shake=True)
                    pips = _card_pips_9x7(rk, su)
                    all_in = (f"{rk:<2s}    {su}", pips[0], pips[1], pips[2], f"{su}    {rk:>2s}")
                    is_court = rk in ("A", "J", "Q", "K")
                    for idx, ln in enumerate(all_in):
                        rr = cr + 1 + idx
                        put(rr, cx, "│", bdr, card_bg, shake=True)
                        if is_court and idx in (1, 2, 3):
                            for ci, ch in enumerate(ln):
                                cfg = ink if (ch in ("♠", "♥", "♦", "♣", "J", "Q", "K", "A")) else court_gold
                                put(rr, cx + 1 + ci, ch, cfg, card_bg, shake=True)
                        else:
                            put_str(rr, cx + 1, ln, ink, card_bg, shake=True)
                        put(rr, cx + 8, "│", bdr, card_bg, shake=True)
                    put_str(cr + 6, cx, "╰───────╯", bdr, card_bg, shake=True)
                elif cmode == "7x5":
                    put_str(cr, cx, "╭─────╮", bdr, card_bg, shake=True)
                    put(cr + 1, cx, "│", bdr, card_bg, shake=True)
                    put_str(cr + 1, cx + 1, f"{rk:<2s}  {su}", ink, card_bg, shake=True)
                    put(cr + 1, cx + 6, "│", bdr, card_bg, shake=True)
                    put(cr + 2, cx, "│", bdr, card_bg, shake=True)
                    put_str(cr + 2, cx + 1, f"  {su}  ", ink, card_bg, shake=True)
                    put(cr + 2, cx + 6, "│", bdr, card_bg, shake=True)
                    put(cr + 3, cx, "│", bdr, card_bg, shake=True)
                    put_str(cr + 3, cx + 1, f"{su}  {rk:>2s}", ink, card_bg, shake=True)
                    put(cr + 3, cx + 6, "│", bdr, card_bg, shake=True)
                    put_str(cr + 4, cx, "╰─────╯", bdr, card_bg, shake=True)
                else:
                    tok = f"{rk}{su}".center(3)[:3]
                    put_str(cr, cx, "╭───╮", bdr, card_bg, shake=True)
                    put(cr + 1, cx, "│", bdr, card_bg, shake=True)
                    put_str(cr + 1, cx + 1, tok, ink, card_bg, shake=True)
                    put(cr + 1, cx + 4, "│", bdr, card_bg, shake=True)
                    put_str(cr + 2, cx, "╰───╯", bdr, card_bg, shake=True)

            # Bottom Keycap + Cursor / Optimal Star Indicator
            foot_r = min(h - 4, base_card_r + ch_h)
            if in_double:
                kcap = "DLR" if i == 0 else f"[{i}]"
            else:
                kcap = f"[{i + 1}] HOLD" if is_held else f"[{i + 1}]"
            put_str(foot_r, cx, kcap.center(cw)[:cw], p["accent"] if is_cur else (p["gold"] if is_held else p["muted"]))
            if foot_r + 1 < h - 3:
                if is_cur:
                    put_str(foot_r + 1, cx, ("▲" * cw)[:cw], p["accent"])
                elif (not in_double) and self.phase == "HOLD" and self.opt_mask[i]:
                    put_str(foot_r + 1, cx, "★ OPT".center(cw)[:cw], p["gold"])

        # Classic IGT-style LED Console Bar (CREDITS / BET / WIN) below cards on tall screens
        adv_r = h - 3
        led_r = foot_r + 3
        if h >= 34 and led_r + 2 < adv_r:
            led_w = min(stage_w - 6, 68)
            lx = (stage_w - led_w) // 2
            lbg = p["bezel_bg"]
            put_str(led_r, lx, "╭" + "─" * (led_w - 2) + "╮", p["border"], lbg)
            led_txt = f"WIN: {self.pending_win:6d} CR  │  BET: {self.bet:3d} CR ({self.coins}c)  │  CREDITS: {self.bankroll:6d} CR"
            put(led_r + 1, lx, "│", p["border"], lbg)
            put_str(led_r + 1, lx + 1, led_txt.center(led_w - 2)[: led_w - 2], p["gold"] if self.pending_win > 0 else p["accent"], lbg)
            put(led_r + 1, lx + led_w - 1, "│", p["border"], lbg)
            put_str(led_r + 2, lx, "╰" + "─" * (led_w - 2) + "╯", p["border"], lbg)

        # Advisor Line & Action Banner inside CRT bezel
        if in_double:
            adv_s = f"DOUBLE-UP POT: {self.pending_win} CR  ·  STREAK x{self.dbl_streak}"
            adv_col = p["gold"]
        elif self.phase == "HOLD":
            opt_c = " ".join(f"{self.hand[i][0]}{self.hand[i][1]}" for i in range(5) if self.opt_mask[i]) or "DRAW 5"
            adv_s = f"★ 9/6 OPTIMAL ADVISOR: {self.opt_reason} ({opt_c}) · [c/x] APPLY"
            adv_col = p["good"]
        else:
            adv_s = f"RESULT: {self.made_name}" + (f"  ·  PENDING WIN +{self.pending_win} CR" if self.pending_win > 0 else "")
            adv_col = p["gold"] if self.pending_win > 0 else p["muted"]
        put_str(adv_r, max(3, (stage_w - len(adv_s)) // 2), adv_s[: stage_w - 6], adv_col, max_x=stage_w - 2)

        b_col = p[self.banner_kind]
        b_bg = _lerp_rgb(p["crt_dark"], b_col, 0.22 if self.flash_t > 0 else 0.10)
        b_txt = f" {self.banner} "[: max(10, stage_w - 6)]
        put_str(h - 2, max(3, (stage_w - len(b_txt)) // 2), b_txt, b_col, b_bg, max_x=stage_w - 2)

        # === RIGHT CABINET COMMAND HUD & PERSISTENT EVENT LOG ===
        rx = stage_w + 2
        rw = panel_w - 4
        rmax = w - 2

        put_str(2, rx, ("NEON JoB CABINET" if rw >= 16 else "VIDEO POKER").center(rw)[:rw], p["gold"], _lerp_rgb(p["panel"], p["bg2"], 0.55), max_x=rmax)
        put_str(3, rx, "─" * rw, p["border"], max_x=rmax)

        put_str(4, rx, f"CREDITS  : {self.bankroll:6d} CR", p["gold"], max_x=rmax)
        if self.delta_t > 0 and self.delta_val != 0:
            ds = f"{self.delta_val:+d}"
            if rw >= 26:
                put_str(4, rmax - len(ds), ds, p["good"] if self.delta_val > 0 else p["bad"], max_x=rmax)
        put_str(5, rx, f"PENDING  : {self.pending_win:6d} CR", p["good"] if self.pending_win > 0 else p["muted"], max_x=rmax)
        put_str(6, rx, f"PEAK     : {self.best:6d} CR", p["text"], max_x=rmax)
        put_str(7, rx, f"BET      : {self.coins}c ({self.bet:3d} CR)", p["accent"], max_x=rmax)
        put_str(8, rx, f"HANDS    : {self.hands_played:<4d} WIN {self.hands_won}", p["muted"], max_x=rmax)

        cur_r = 9
        if h >= 22:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "CABINET STATUS", p["accent2"], max_x=rmax)
            cur_r += 1
            ph_lbl = {"HOLD": "HOLD CARDS [1-5]", "RESULT": "WIN! DOUBLE/COLLECT" if self.pending_win else "DEAL NEXT", "DOUBLE": "PICK CARD [1-4]", "DOUBLE_RES": "DOUBLE RESULT"}[self.phase]
            put_str(cur_r, rx, f"STAGE: {ph_lbl}"[:rw], p["gold"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"ROYAL MAX: {4000 * COIN_VAL:5d} CR" if self.coins == 5 else f"ROYAL ({self.coins}c): {250 * self.coins * COIN_VAL} CR", p["gold"] if self.coins == 5 else p["muted"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"9/6 OPT: {self.opt_reason}"[:rw], p["good"], max_x=rmax)
            cur_r += 1

        if cur_r + 2 < h - 2:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "EVENT LOG", p["accent"], max_x=rmax)
            cur_r += 1
            avail_logs = max(1, (h - 2) - cur_r)
            for li, (ltxt, lkind) in enumerate(self.log_lines[-min(avail_logs, 12):]):
                if cur_r + li < h - 2:
                    put_str(cur_r + li, rx, ("▸ " + ltxt)[:rw], p.get(lkind, p["text"]), max_x=rmax)

        # Row 0 HUD & Row h-1 Controls
        left_h = f" ◆ VINTAGE NEON 9/6 JACKS OR BETTER · {self.coins} COINS ({self.bet} CR) · {self.theme.get('name', 'CABINET')} "
        right_h = f" CREDITS {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
        put_str(0, 0, left_h, p["gold"], max_x=max(10, w - len(right_h) - 1))
        put_str(0, max(1, w - len(right_h)), right_h, p["accent"], max_x=w)

        ctrl = f" {self.CONTROLS} "[:w]
        put_str(h - 1, max(0, (w - len(ctrl)) // 2), ctrl, p["muted"], max_x=w)

        # === [?] HELP & SYMBOL LEGEND OVERLAY ===
        if self.show_help:
            mw = min(w - 6, 74)
            mh = min(h - 4, 21)
            mx0 = (w - mw) // 2
            my0 = (h - mh) // 2
            mbg = _scale_rgb(p["panel"], 0.92)
            fill_rect(my0, mx0, mh, mw, mbg, p["text"], " ")
            put_str(my0, mx0, "╔" + "═" * (mw - 2) + "╗", p["gold"], mbg)
            put_str(my0 + mh - 1, mx0, "╚" + "═" * (mw - 2) + "╝", p["gold"], mbg)
            for rr in range(my0 + 1, my0 + mh - 1):
                put(rr, mx0, "║", p["gold"], mbg)
                put(rr, mx0 + mw - 1, "║", p["gold"], mbg)
            help_lines = [
                ("VINTAGE NEON 9/6 JACKS OR BETTER — RULES & LEGEND", p["gold"]),
                ("─" * (mw - 4), p["border"]),
                ("GOAL: Hold your best cards, draw once to make Jacks or Better+!", p["text"]),
                ("HOLD PHASE CONTROLS:", p["accent"]),
                ("  [1 / 2 / 3 / 4 / 5]  Instant HOLD toggle for cards 1..5!", p["gold"]),
                ("  [← / →] + [↑ / ↓]    Move cursor & toggle HOLD", p["text"]),
                ("  [c / x]              Auto-select 9/6 Optimal Hold (99.54% EV)", p["good"]),
                ("  [Space / Enter]      DRAW replacement cards", p["text"]),
                ("RESULT & DOUBLE-UP HI-LO STAGE:", p["accent2"]),
                ("  [c / x / ↑]          Risk win in Double-Up 2x (beat Dealer!)", p["warn"]),
                ("  [1-4] in Double-Up   Pick hidden card 1..4 to beat Dealer", p["text"]),
                ("  [Space / Enter]      COLLECT pending win & Deal next hand", p["text"]),
                ("  [← / →] on Result    Adjust coins 1..5 (5c = 800x Royal!)", p["text"]),
                ("  [r]                  Instant Reset   [t] Theme   [?] Close", p["text"]),
                ("SYMBOLS:", p["gold"]),
                ("  ★ HELD ★  Locked card   ·  ★ OPT  9/6 math-optimal hold", p["text"]),
                ("  9/6 FULL-PAY: Full House 9x · Flush 6x · 5-Coin Royal 800x!", p["good"]),
                ("Press [?] or [Space] or [Esc] to close", p["muted"]),
            ]
            for idx, (hl, hcol) in enumerate(help_lines):
                rr = my0 + 1 + idx
                if rr < my0 + mh - 1:
                    put_str(rr, mx0 + 2, hl[: mw - 4], hcol, mbg, max_x=mx0 + mw - 2)

        if not use_color:
            return ["".join(row) for row in ch_grid]

        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()
        rows = []
        for r in range(h):
            cr, fr, br = ch_grid[r], fg_grid[r], bg_grid[r]
            out = []
            append = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg, bg = fr[c], br[c]
                if fg != cur_fg or bg != cur_bg:
                    if c > run_start:
                        append("".join(cr[run_start:c]))
                    key = (fg, bg)
                    esc = cache.get(key)
                    if esc is None:
                        if fg is None:
                            esc = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        else:
                            esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        cache[key] = esc
                    append(esc)
                    cur_fg, cur_bg = fg, bg
                    run_start = c
            if w > run_start:
                append("".join(cr[run_start:w]))
            append("\x1b[0m")
            rows.append("".join(out))
        return rows
