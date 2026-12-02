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

RANKS = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"]
SUITS = ["♠", "♥", "♦", "♣"]
BETS = [
    ("PLAYER", "1:1", "PLAYER 1:1", "accent2"),
    ("BANKER", ".95:1", "BANKER .95:1", "bad"),
    ("TIE", "8:1", "TIE 8:1", "good"),
    ("SUPER6", "12:1", "SUPER 6 12:1", "gold"),
]
WAGERS = [50, 100, 250, 500]

DEFAULT_THEME = {
    "key": "macau-vip",
    "name": "MACAU VIP SALON",
    "bg": (10, 14, 24),
    "bg2": (18, 22, 38),
    "panel": (18, 18, 30),
    "border": (132, 102, 54),
    "text": (246, 240, 228),
    "muted": (148, 162, 184),
    "accent": (244, 200, 92),
    "accent2": (102, 204, 252),
    "good": (98, 236, 158),
    "warn": (248, 198, 82),
    "bad": (244, 86, 106),
    "gold": (254, 220, 104),
}

CHIP_STYLES = [
    (500, (158, 76, 216), (250, 216, 112), "500"),
    (100, (34, 38, 48), (246, 206, 98), "100"),
    (50, (48, 126, 218), (240, 244, 250), " 50"),
    (25, (42, 168, 104), (242, 246, 236), " 25"),
]


def _card_val(card):
    r = card[0]
    if r == "A":
        return 1
    if r in ("10", "J", "Q", "K"):
        return 0
    return int(r)


def _bac_tot(cards):
    return sum(_card_val(c) for c in cards) % 10


def _peek_hint(card):
    """Authentic Macau edge-squeeze hint without spoiling exact rank."""
    r = card[0]
    if r in ("J", "Q", "K"):
        return "COURT"
    if r == "A":
        return "1 PIP"
    if r in ("2", "3"):
        return "2-3 C"
    if r in ("4", "5"):
        return "2 LEG"
    if r in ("6", "7", "8"):
        return "3 LEG"
    return "4 LEG"


def _compute_big_eye_boy(big_road):
    """Authentic Macau Big Eye Boy derived symmetry road: 'R'=pattern, 'B'=chop."""
    entries = []
    for c_idx in range(len(big_road)):
        col_len = len(big_road[c_idx])
        for r_idx in range(col_len):
            if c_idx == 0 or (c_idx == 1 and r_idx == 0):
                continue
            if r_idx == 0:
                d1 = len(big_road[c_idx - 1])
                d2 = len(big_road[c_idx - 2])
                entries.append("R" if d1 == d2 else "B")
            else:
                prev_len = len(big_road[c_idx - 1])
                has_cur = r_idx < prev_len
                has_above = (r_idx - 1) < prev_len
                entries.append("R" if (has_cur or not has_above) else "B")
    cols = []
    for e in entries:
        if not cols or cols[-1][0] != e:
            cols.append([e])
        else:
            cols[-1].append(e)
    return cols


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


def _decompose_chips(amount):
    rem = max(0, int(amount))
    stacks = []
    for val, col, stripe, lbl in CHIP_STYLES:
        if rem >= val:
            raw = rem // val
            rem -= raw * val
            stacks.append((col, stripe, lbl, min(4, max(2, raw))))
            if len(stacks) >= 2:
                break
    if not stacks:
        stacks.append(((64, 78, 82), (145, 165, 178), "  0", 1))
    return stacks


class Game:
    V2_KEYS = True
    TITLE = "MACAU VIP BACCARAT"
    CONTROLS = "[1-4/←→] Ставка · [↑↓] Размер · [Space/Enter] Deal/Squeeze · [c/x] Скорость · [r] Рестарт · [?] Легенда"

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
        self.bet_idx = 1    # BANKER default
        self.wager_idx = 1  # 100 CR
        self.active_bet = 100
        self.active_side = "BANKER"
        self.turbo_squeeze = False
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.flash_kind = "good"

        self.shoe = []
        self.player = []
        self.banker = []
        self.phase = "BET"  # BET | SQUEEZE | DONE
        self.squeeze_t = 0.0
        self.squeeze_dur = 1.10
        self.rule_note = "8-DECK SHOE · MACAU 3RD-CARD TABLEAU"
        self.banner = ""
        self.banner_kind = "accent2"
        self.hand_num = 0

        self.bead = []
        self.big_road = []
        self.big_eye = []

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

        # Split Macau Velvet: Sapphire Player Zone vs Imperial Crimson Banker Zone blended with active theme!
        p_velvet_dark = _lerp_rgb(bg, (12, 34, 68), 0.34)
        p_velvet_lit = _lerp_rgb(bg2, (18, 52, 98), 0.38)
        b_velvet_dark = _lerp_rgb(bg, (64, 16, 26), 0.34)
        b_velvet_lit = _lerp_rgb(bg2, (92, 22, 36), 0.38)
        road_bg = _scale_rgb(panel, 0.88)
        rail_bg = _lerp_rgb(bg, (52, 28, 16), 0.42)
        brass = _lerp_rgb(gold, accent, 0.45)
        return {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "p_dark": p_velvet_dark, "p_lit": p_velvet_lit,
            "b_dark": b_velvet_dark, "b_lit": b_velvet_lit,
            "road_bg": road_bg, "rail_bg": rail_bg, "brass": brass,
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
        panel_w = max(32, min(62, int(w * 0.27))) if wide else (24 if w >= 76 else 20)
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

        # Split Macau VIP Velvet Table inside gilded salon frame (rows 1..h-2, cols 0..stage_w-1)
        x0, x1 = 1, stage_w - 2
        y0, y1 = 1, h - 2
        mid_x = (x0 + x1) // 2
        road_split_r = h - 11 if (wide and h >= 30) else (y1 - 1)
        card_split_r = min(road_split_r - 7, 15 if h >= 34 else 13) if (wide and h >= 28) else (road_split_r - 3)

        # Fill top velvet duel zones (Player Left Sapphire | Banker Right Crimson)
        for r in range(y0 + 1, card_split_r):
            dy = abs((r - (y0 + card_split_r) * 0.5) / max(1.0, (card_split_r - y0) * 0.5))
            for c in range(x0 + 1, x1):
                if c == mid_x:
                    bg_bg[r][c] = p["rail_bg"]
                    bg_ch[r][c] = "║" if r % 3 != 0 else "◈"
                    bg_fg[r][c] = p["brass"]
                elif c < mid_x:
                    dx = abs((c - (x0 + mid_x) * 0.5) / max(1.0, (mid_x - x0) * 0.5))
                    bg_bg[r][c] = p["p_lit"] if (dx * dx + dy * dy < 0.65) else p["p_dark"]
                else:
                    dx = abs((c - (mid_x + x1) * 0.5) / max(1.0, (x1 - mid_x) * 0.5))
                    bg_bg[r][c] = p["b_lit"] if (dx * dx + dy * dy < 0.65) else p["b_dark"]

        # Middle unified velvet betting salon (no vertical divider crossing the 4 betting boxes!)
        bet_velvet = _lerp_rgb(p["p_dark"], p["b_dark"], 0.50)
        for r in range(card_split_r, road_split_r):
            for c in range(x0 + 1, x1):
                bg_bg[r][c] = bet_velvet
        if card_split_r > y0 + 2 and card_split_r < road_split_r:
            for c in range(x0 + 1, x1):
                bg_ch[card_split_r][c] = "─"
                bg_fg[card_split_r][c] = p["brass"]
            bg_ch[card_split_r][mid_x] = "┴"

        # Lower Macau Electronic Tote Board zone on wide tall screens
        if wide and h >= 30:
            for r in range(road_split_r, y1):
                for c in range(x0 + 1, x1):
                    bg_bg[r][c] = p["road_bg"]
            for c in range(x0 + 1, x1):
                bg_ch[road_split_r][c] = "═"
                bg_fg[road_split_r][c] = p["brass"]

        # Outer Gilt Macau Salon Frame
        bg_ch[y0][x0], bg_fg[y0][x0] = "╔", p["brass"]
        bg_ch[y0][x1], bg_fg[y0][x1] = "╗", p["brass"]
        bg_ch[y1][x0], bg_fg[y1][x0] = "╚", p["brass"]
        bg_ch[y1][x1], bg_fg[y1][x1] = "╝", p["brass"]
        for c in range(x0 + 1, x1):
            bg_bg[y0][c] = p["rail_bg"]
            bg_ch[y0][c], bg_fg[y0][c] = "═", p["brass"]
            bg_bg[y1][c] = p["rail_bg"]
            bg_ch[y1][c], bg_fg[y1][c] = "═", p["brass"]
        bg_ch[y0][mid_x] = "╦"
        for r in range(y0 + 1, y1):
            bg_bg[r][x0] = p["rail_bg"]
            bg_ch[r][x0], bg_fg[r][x0] = "║", p["brass"]
            bg_bg[r][x1] = p["rail_bg"]
            bg_ch[r][x1], bg_fg[r][x1] = "║", p["brass"]
        if wide and h >= 30:
            bg_ch[road_split_r][x0] = "╠"
            bg_ch[road_split_r][x1] = "╣"
            if card_split_r > y0 + 2 and card_split_r < road_split_r:
                bg_ch[card_split_r][x0] = "╟"
                bg_ch[card_split_r][x1] = "╢"

        # Right Command HUD & Event Log panel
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

    def _build_shoe(self):
        self.shoe = [(r, s) for _ in range(8) for r in RANKS for s in SUITS]
        random.shuffle(self.shoe)

    def _draw(self):
        if len(self.shoe) < 28:
            self._build_shoe()
            self._log("CUT CARD! Fresh 8-deck shoe loaded", "accent2")
        return self.shoe.pop()

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl, ttl, rgb0, rgb1,
            ])

    def _record_road(self, winner, is_s6):
        self.bead.append((winner, is_s6))
        if len(self.bead) > 120:
            self.bead = self.bead[-120:]
        if winner == "T":
            if self.big_road and self.big_road[-1]:
                self.big_road[-1][-1][1] += 1
            return
        if not self.big_road or self.big_road[-1][0][0] != winner:
            self.big_road.append([[winner, 0]])
        else:
            self.big_road[-1].append([winner, 0])
        if len(self.big_road) > 48:
            self.big_road = self.big_road[-48:]
        self.big_eye = _compute_big_eye_boy(self.big_road)

    def _current_bet_amt(self):
        return min(self.bankroll, WAGERS[self.wager_idx])

    def _reset_session(self, announce=True):
        self.bankroll = 1000
        self.bet_idx = 1
        self.wager_idx = 1
        self.hand_num = 0
        self.player = []
        self.banker = []
        self.bead = []
        self.big_road = []
        self.big_eye = []
        self.phase = "BET"
        self.squeeze_t = 0.0
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.particles = []
        self.log_lines = []
        self.rule_note = "8-DECK SHOE · MACAU 3RD-CARD TABLEAU READY"
        self.banner = f"[1-4/←→] BET ZONE ({BETS[self.bet_idx][0]})  ·  [↑↓] WAGER ({self._current_bet_amt()} CR)  ·  [Space/Enter] DEAL & SQUEEZE"
        self.banner_kind = "gold"
        self._build_shoe()
        self._log("Macau VIP Punto Banco · 8-Deck Shoe", "gold")
        if announce:
            self._log("Salon reset · Bankroll 1000 CR", "accent2")
        self._log("Pick [1]P [2]B [3]Tie [4]S6 -> [Space] Deal", "accent")
        self.score = float(self.bankroll)
        self.best = max(self.best, 1000)

    def _deal(self):
        if self.bankroll < 50:
            self.bankroll = 1000
            self._note_delta(1000)
            self._log("VIP CREDIT LINE +1000 CR", "gold")
            self.sfx.play("coin")
        self.active_bet = self._current_bet_amt()
        self.active_side = BETS[self.bet_idx][0]
        self.bankroll -= self.active_bet
        self.hand_num += 1

        self.player = [self._draw(), self._draw()]
        self.banker = [self._draw(), self._draw()]
        pt = _bac_tot(self.player)
        bt = _bac_tot(self.banker)

        if pt in (8, 9) or bt in (8, 9):
            self.rule_note = f"NATURAL! PLAYER={pt} vs BANKER={bt} (BOTH STAND)"
        else:
            p3 = None
            if pt <= 5:
                p3 = self._draw()
                self.player.append(p3)
            if p3 is None:
                if bt <= 5:
                    self.banker.append(self._draw())
                    self.rule_note = f"PLAYER STOOD ({pt}) · BANKER DREW ON {bt}"
                else:
                    self.rule_note = f"BOTH STOOD: PLAYER={pt} · BANKER={bt}"
            else:
                v3 = _card_val(p3)
                b_draw = (
                    bt <= 2
                    or (bt == 3 and v3 != 8)
                    or (bt == 4 and 2 <= v3 <= 7)
                    or (bt == 5 and 4 <= v3 <= 7)
                    or (bt == 6 and v3 in (6, 7))
                )
                if b_draw:
                    self.banker.append(self._draw())
                    self.rule_note = f"P 3RD={p3[0]}({v3}) · BANKER DREW ON {bt}"
                else:
                    self.rule_note = f"P 3RD={p3[0]}({v3}) · BANKER STOOD ON {bt}"

        self.phase = "SQUEEZE"
        self.squeeze_t = 0.0
        self.squeeze_dur = 0.35 if self.turbo_squeeze else 1.15
        self.banner = "SQUEEZING CARDS... PEELING PIP EDGES · [Space/Enter] SNAP REVEAL"
        self.banner_kind = "gold"
        self._log(f"#{self.hand_num} Bet {self.active_bet} CR on {self.active_side}", "accent")
        self.sfx.play("select")

    def _settle(self):
        self.phase = "DONE"
        pt = _bac_tot(self.player)
        bt = _bac_tot(self.banker)
        winner = "P" if pt > bt else ("B" if bt > pt else "T")
        is_s6 = winner == "B" and bt == 6
        is_nat = len(self.player) == 2 and len(self.banker) == 2 and (pt in (8, 9) or bt in (8, 9))
        self._record_road(winner, is_s6)

        side = self.active_side
        bet = self.active_bet
        payout = 0
        if side == "PLAYER":
            if winner == "P":
                payout = bet * 2
            elif winner == "T":
                payout = bet
        elif side == "BANKER":
            if winner == "B":
                payout = int(round(bet * 1.95))
            elif winner == "T":
                payout = bet
        elif side == "TIE":
            if winner == "T":
                payout = bet * 9
        elif side == "SUPER6":
            if is_s6:
                payout = bet * 13

        self.bankroll += payout
        net = payout - bet
        self._note_delta(net)
        win_lbl = (
            "SUPER 6 BANKER!" if is_s6
            else (("NATURAL " + ("PLAYER" if winner == "P" else "BANKER")) if (is_nat and winner != "T")
                  else ("PLAYER WINS" if winner == "P" else ("BANKER WINS" if winner == "B" else "TIE")))
        )

        if net > 0:
            big = net >= bet * 4 or is_nat or is_s6
            self.border_flash = 0.34 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.flash_t = 0.52 if big else 0.36
            self.flash_kind = "gold" if big else "good"
            self.banner = f"★ {win_lbl} ({pt}-{bt})  +{net} CR!  ·  [Space/Enter] DEAL NEXT ★"
            self.banner_kind = "gold" if big else "good"
            self._log(f"{win_lbl} ({pt}-{bt}) +{net} CR!", "gold" if big else "good")
            self._sparks(self.w * 0.35, self.h * 0.32, 22 if big else 14, self._pal["gold"], self._pal["good"])
            self.sfx.play("win" if big else "coin")
        elif net == 0:
            self.banner = f"TIE PUSH ({pt}-{bt}) · STAKE RETURNED · [Space/Enter] DEAL NEXT"
            self.banner_kind = "accent2"
            self._log(f"TIE ({pt}-{bt}) · Stake pushed", "accent2")
            self.sfx.play("select")
        else:
            self.shake_t = 0.20
            self.shake_mag = 1.1
            self.border_flash = 0.22
            self.border_flash_col = 196
            self.flash_t = 0.38
            self.flash_kind = "bad"
            self.banner = f"{win_lbl} ({pt}-{bt}) · -{bet} CR · [Space/Enter] DEAL NEXT"
            self.banner_kind = "bad"
            self._log(f"{win_lbl} ({pt}-{bt}) -{bet} CR", "bad")
            self.sfx.play("crash")

        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)

    def _select_bet(self, idx):
        self.bet_idx = idx % len(BETS)
        self.sfx.play("select")
        if self.phase == "DONE":
            self.phase = "BET"
        self.banner = f"BET: {BETS[self.bet_idx][2]}  ({self._current_bet_amt()} CR)  ·  [↑↓] WAGER  ·  [Space/Enter] DEAL"
        self.banner_kind = BETS[self.bet_idx][3]
        self._log(f"Selected {BETS[self.bet_idx][2]}", BETS[self.bet_idx][3])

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

        if action == "slow":
            self.turbo_squeeze = not self.turbo_squeeze
            lbl = "TURBO (0.35s)" if self.turbo_squeeze else "DRAMATIC (1.15s)"
            self._log(f"Squeeze speed: {lbl}", "accent2")
            self.sfx.play("select")
            return

        if self.phase == "SQUEEZE":
            if action in ("space", "enter", "action"):
                self.squeeze_t = self.squeeze_dur
                self._settle()
            return

        if action in ("1", "2", "3", "4"):
            self._select_bet(int(action) - 1)
        elif action == "left":
            self._select_bet(self.bet_idx - 1)
        elif action == "right":
            self._select_bet(self.bet_idx + 1)
        elif action in ("up", "jump", "down"):
            d = 1 if action in ("up", "jump") else -1
            self.wager_idx = (self.wager_idx + d) % len(WAGERS)
            self.sfx.play("select")
            self.banner = f"WAGER: {self._current_bet_amt()} CR ON {BETS[self.bet_idx][0]}  ·  [Space/Enter] DEAL & SQUEEZE"
            self.banner_kind = "gold"
            self._log(f"Wager set to {self._current_bet_amt()} CR", "gold")
        elif action in ("space", "enter", "action"):
            self._deal()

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

        if self.phase == "SQUEEZE":
            self.squeeze_t += dt
            if self.squeeze_t >= self.squeeze_dur:
                self._settle()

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
                    bg_grid[rr][sc] = _scale_rgb(bg_grid[rr][sc], 0.48)
            sr = top_r + ch_h
            if 2 <= sr < h - 2:
                for cc in range(max(2, cx + 1), min(stage_w - 2, cx + cw + 1)):
                    bg_grid[sr][cc] = _scale_rgb(bg_grid[sr][cc], 0.48)

        # Sparks behind cards
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            ix, iy = int(round(px)), int(round(py))
            if 2 <= ix < stage_w - 2 and 2 <= iy < h - 2:
                put(iy, ix, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        mid_x = (1 + stage_w - 2) // 2
        half_w = mid_x - 2
        road_split_r = h - 11 if (wide and h >= 30) else (h - 3)

        # Card scaling: HUGE 9x7 on wide screens (3 cards fit cleanly per half-table!)
        if h >= 28 and half_w >= 33:
            cmode, cw, ch_h, cgap = "9x7", 9, 7, 2
        elif h >= 22 and half_w >= 25:
            cmode, cw, ch_h, cgap = "7x5", 7, 5, 1
        else:
            cmode, cw, ch_h, cgap = "5x3", 5, 3, 1

        def draw_squeeze_card(top_r, cx, card, c_prog, win_glow=False, staged_back=False):
            if cx < 2 or cx + cw >= stage_w - 1 or top_r < 2 or top_r + ch_h >= h - 1:
                return
            if cmode != "5x3":
                draw_shadow(top_r, cx, cw, ch_h)
            if staged_back or c_prog < 0.24:
                card_bg = (24, 34, 68)
                bdr = p["brass"] if staged_back else (106, 152, 224)
                pat_fg = (94, 144, 218)
                crest_fg = p["gold"]
                if cmode == "9x7":
                    put_str(top_r, cx, "╭───────╮", bdr, card_bg, shake=True)
                    for idx, (ln, lfg) in enumerate((
                        ("◈─◇─◇─◈", pat_fg), ("│╱╲◈╱╲│", pat_fg),
                        ("◇◈✦★✦◈◇", crest_fg), ("│╲╱◈╲╱│", pat_fg), ("◈─◇─◇─◈", pat_fg),
                    )):
                        put(top_r + 1 + idx, cx, "│", bdr, card_bg, shake=True)
                        put_str(top_r + 1 + idx, cx + 1, ln, lfg, card_bg, shake=True)
                        put(top_r + 1 + idx, cx + 8, "│", bdr, card_bg, shake=True)
                    put_str(top_r + 6, cx, "╰───────╯", bdr, card_bg, shake=True)
                elif cmode == "7x5":
                    put_str(top_r, cx, "╭─────╮", bdr, card_bg, shake=True)
                    put_str(top_r + 1, cx, "│╱╲◈╱╲│", pat_fg, card_bg, shake=True)
                    put_str(top_r + 2, cx, "│◇✦★✦◇│", crest_fg, card_bg, shake=True)
                    put_str(top_r + 3, cx, "│╲╱◈╲╱│", pat_fg, card_bg, shake=True)
                    put_str(top_r + 4, cx, "╰─────╯", bdr, card_bg, shake=True)
                else:
                    put_str(top_r, cx, "╭───╮", bdr, card_bg, shake=True)
                    put_str(top_r + 1, cx, "│░◈░│", crest_fg, card_bg, shake=True)
                    put_str(top_r + 2, cx, "╰───╯", bdr, card_bg, shake=True)
                return

            if c_prog < 0.78:
                # Authentic Macau Card Squeeze Peel (masked back top, peeled ivory edge bottom!)
                bdr = p["gold"]
                bg_top = (34, 42, 78)
                bg_peel = (238, 232, 212)
                is_red = card[1] in ("♥", "♦")
                peel_ink = (196, 36, 56) if is_red else (28, 36, 56)
                hint = _peek_hint(card)
                if cmode == "9x7":
                    put_str(top_r, cx, "╭───────╮", bdr, bg_top, shake=True)
                    put_str(top_r + 1, cx, "│▒▓▒▓▒▓▒│", (118, 148, 212), bg_top, shake=True)
                    put_str(top_r + 2, cx, "│▓▒SQUEZ│", p["gold"], bg_top, shake=True)
                    put_str(top_r + 3, cx, "├═╱╱╱╱╱═┤", bdr, bg_peel, shake=True)
                    put(top_r + 4, cx, "│", bdr, bg_peel, shake=True)
                    put_str(top_r + 4, cx + 1, hint.center(7)[:7], peel_ink, bg_peel, shake=True)
                    put(top_r + 4, cx + 8, "│", bdr, bg_peel, shake=True)
                    put(top_r + 5, cx, "│", bdr, bg_peel, shake=True)
                    put_str(top_r + 5, cx + 1, f" {card[1]}   {card[1]} ", peel_ink, bg_peel, shake=True)
                    put(top_r + 5, cx + 8, "│", bdr, bg_peel, shake=True)
                    put_str(top_r + 6, cx, "╰───────╯", bdr, bg_peel, shake=True)
                elif cmode == "7x5":
                    put_str(top_r, cx, "╭─────╮", bdr, bg_top, shake=True)
                    put_str(top_r + 1, cx, "│▒▓▒▓▒│", (118, 148, 212), bg_top, shake=True)
                    put_str(top_r + 2, cx, "├═╱╱╱═┤", bdr, bg_peel, shake=True)
                    put(top_r + 3, cx, "│", bdr, bg_peel, shake=True)
                    put_str(top_r + 3, cx + 1, hint.center(5)[:5], peel_ink, bg_peel, shake=True)
                    put(top_r + 3, cx + 6, "│", bdr, bg_peel, shake=True)
                    put_str(top_r + 4, cx, "╰─────╯", bdr, bg_peel, shake=True)
                else:
                    put_str(top_r, cx, "╭───╮", bdr, bg_top, shake=True)
                    put_str(top_r + 1, cx, f"│{hint[:3]:^3s}│", peel_ink, bg_peel, shake=True)
                    put_str(top_r + 2, cx, "╰───╯", bdr, bg_peel, shake=True)
                return

            rk, su = card
            ink = (206, 28, 52) if su in ("♥", "♦") else (18, 24, 42)
            court_gold = (176, 122, 24)
            card_bg = (255, 248, 202) if win_glow else (246, 242, 232)
            bdr = p["gold"] if win_glow else (164, 158, 144)
            if cmode == "9x7":
                put_str(top_r, cx, "╭───────╮", bdr, card_bg, shake=True)
                pips = _card_pips_9x7(rk, su)
                all_in = (f"{rk:<2s}    {su}", pips[0], pips[1], pips[2], f"{su}    {rk:>2s}")
                is_court = rk in ("A", "J", "Q", "K")
                for idx, ln in enumerate(all_in):
                    rr = top_r + 1 + idx
                    put(rr, cx, "│", bdr, card_bg, shake=True)
                    if is_court and idx in (1, 2, 3):
                        for ci, ch in enumerate(ln):
                            cfg = ink if (ch in ("♠", "♥", "♦", "♣", "J", "Q", "K", "A")) else court_gold
                            put(rr, cx + 1 + ci, ch, cfg, card_bg, shake=True)
                    else:
                        put_str(rr, cx + 1, ln, ink, card_bg, shake=True)
                    put(rr, cx + 8, "│", bdr, card_bg, shake=True)
                put_str(top_r + 6, cx, "╰───────╯", bdr, card_bg, shake=True)
            elif cmode == "7x5":
                put_str(top_r, cx, "╭─────╮", bdr, card_bg, shake=True)
                put(top_r + 1, cx, "│", bdr, card_bg, shake=True)
                put_str(top_r + 1, cx + 1, f"{rk:<2s}  {su}", ink, card_bg, shake=True)
                put(top_r + 1, cx + 6, "│", bdr, card_bg, shake=True)
                put(top_r + 2, cx, "│", bdr, card_bg, shake=True)
                put_str(top_r + 2, cx + 1, f"  {su}  ", ink, card_bg, shake=True)
                put(top_r + 2, cx + 6, "│", bdr, card_bg, shake=True)
                put(top_r + 3, cx, "│", bdr, card_bg, shake=True)
                put_str(top_r + 3, cx + 1, f"{su}  {rk:>2s}", ink, card_bg, shake=True)
                put(top_r + 3, cx + 6, "│", bdr, card_bg, shake=True)
                put_str(top_r + 4, cx, "╰─────╯", bdr, card_bg, shake=True)
            else:
                tok = f"{rk}{su}".center(3)[:3]
                put_str(top_r, cx, "╭───╮", bdr, card_bg, shake=True)
                put(top_r + 1, cx, "│", bdr, card_bg, shake=True)
                put_str(top_r + 1, cx + 1, tok, ink, card_bg, shake=True)
                put(top_r + 1, cx + 4, "│", bdr, card_bg, shake=True)
                put_str(top_r + 2, cx, "╰───╯", bdr, card_bg, shake=True)

        prog = 1.0 if self.phase != "SQUEEZE" else min(1.0, self.squeeze_t / max(0.01, self.squeeze_dur))
        p_vis = bool(self.player) and (prog >= 0.82)
        b_vis = bool(self.banker) and (prog >= 0.94)
        pt = _bac_tot(self.player) if self.player else 0
        bt = _bac_tot(self.banker) if self.banker else 0
        p_won = self.phase == "DONE" and pt > bt
        b_won = self.phase == "DONE" and bt > pt

        # === TOP SPLIT VELVET ZONES: PLAYER (LEFT) vs BANKER (RIGHT) ===
        hdr_r = 3 if h >= 26 else 2
        card_r = hdr_r + 2
        p_center = (2 + mid_x) // 2
        b_center = (mid_x + 1 + stage_w - 2) // 2

        p_pts = f"{pt}" if p_vis else ("?" if self.player else "--")
        b_pts = f"{bt}" if b_vis else ("?" if self.banker else "--")
        p_hdr = f"◆ PLAYER (PUNTO) · PTS: {p_pts} ◆" + (" ★WIN★" if p_won else "")
        b_hdr = f"◆ BANKER (BANCO) · PTS: {b_pts} ◆" + (" ★S6★" if (b_won and bt == 6) else (" ★WIN★" if b_won else ""))
        put_str(hdr_r, max(3, p_center - len(p_hdr) // 2), p_hdr, p["gold"] if p_won else p["accent2"], max_x=mid_x)
        put_str(hdr_r, max(mid_x + 2, b_center - len(b_hdr) // 2), b_hdr, p["gold"] if b_won else p["bad"], max_x=stage_w - 2)

        # Draw PLAYER cards (or 2 staged royal card backs in BET state before 1st hand!)
        if self.player:
            n_p = len(self.player)
            p_tot_w = n_p * cw + (n_p - 1) * cgap
            px0 = max(3, p_center - p_tot_w // 2)
            for idx, card in enumerate(self.player):
                c_prog = (prog - idx * 0.14) / 0.34
                draw_squeeze_card(card_r, px0 + idx * (cw + cgap), card, c_prog, win_glow=p_won)
        else:
            p_tot_w = 2 * cw + cgap
            px0 = max(3, p_center - p_tot_w // 2)
            for idx in range(2):
                draw_squeeze_card(card_r, px0 + idx * (cw + cgap), ("A", "♠"), 0.0, staged_back=True)

        # Draw BANKER cards (or 2 staged royal card backs in BET state)
        if self.banker:
            n_b = len(self.banker)
            b_tot_w = n_b * cw + (n_b - 1) * cgap
            bx0 = max(mid_x + 2, b_center - b_tot_w // 2)
            for idx, card in enumerate(self.banker):
                c_prog = (prog - 0.12 - idx * 0.14) / 0.34
                draw_squeeze_card(card_r, bx0 + idx * (cw + cgap), card, c_prog, win_glow=b_won)
        else:
            b_tot_w = 2 * cw + cgap
            bx0 = max(mid_x + 2, b_center - b_tot_w // 2)
            for idx in range(2):
                draw_squeeze_card(card_r, bx0 + idx * (cw + cgap), ("A", "♥"), 0.0, staged_back=True)

        # === MIDDLE VIP BETTING CIRCLES & 3D CHIPS ===
        card_split_r = min(road_split_r - 7, 15 if h >= 34 else 13) if (wide and h >= 28) else (road_split_r - 3)
        bet_area_mid = (card_split_r + 1 + road_split_r) // 2
        bet_box_r = max(card_split_r + 1, bet_area_mid - 3) if (wide and h >= 30) else (card_r + ch_h + 1)
        if bet_box_r + 4 < road_split_r:
            bw_spot = min(23, max(12, (stage_w - 14) // 4))
            bgap = 2 if stage_w >= 80 else 1
            tot_bw = 4 * bw_spot + 3 * bgap
            bx_start = max(3, (stage_w - tot_bw) // 2)
            for idx, (bname, bpay, _, bkind) in enumerate(BETS):
                sx = bx_start + idx * (bw_spot + bgap)
                sel = idx == self.bet_idx
                bcol = p["gold"] if sel else p[bkind]
                sbg = _lerp_rgb(p["rail_bg"], bcol, 0.25) if sel else p["road_bg"]
                iw = bw_spot - 2
                put_str(bet_box_r, sx, ("╔" + "═" * iw + "╗") if sel else ("╭" + "─" * iw + "╮"), bcol, sbg)
                mid1 = f"[{idx + 1}] {bname} {bpay}"[:iw]
                put_str(bet_box_r + 1, sx, ("║" if sel else "│") + mid1.center(iw) + ("║" if sel else "│"), p["gold"] if sel else p["text"], sbg)
                amt_s = f"◉ {self._current_bet_amt()} CR ◉" if sel else "· · ·"
                put_str(bet_box_r + 2, sx, ("║" if sel else "│") + amt_s.center(iw)[:iw] + ("║" if sel else "│"), p["good"] if sel else p["muted"], sbg)
                put_str(bet_box_r + 3, sx, ("╚" + "═" * iw + "╝") if sel else ("╰" + "─" * iw + "╯"), bcol, sbg)
            # Draw 3D Chip Stack right beneath the selected betting plaque if room!
            if bet_box_r + 7 < road_split_r:
                sel_sx = bx_start + self.bet_idx * (bw_spot + bgap) + (bw_spot - 5) // 2
                col_c, str_c, lbl_c, _ = _decompose_chips(self._current_bet_amt())[0]
                put_str(bet_box_r + 4, sel_sx, "╭═◈═╮", str_c, col_c)
                put_str(bet_box_r + 5, sel_sx, f"│{lbl_c}│", str_c, col_c)
                put_str(bet_box_r + 6, sel_sx, "╰═╤═╯", str_c, _scale_rgb(col_c, 0.82))
            note_r = road_split_r - 1
        else:
            bx_s = 3
            for idx, (bname, bpay, _, bkind) in enumerate(BETS):
                sel = idx == self.bet_idx
                tok = f"▶[{idx + 1}]{bname} {bpay}◀" if sel else f" [{idx + 1}]{bname} "
                put_str(bet_box_r, bx_s, tok, p["gold"] if sel else p[bkind], p["rail_bg"] if sel else None, max_x=stage_w - 2)
                bx_s += len(tok) + 1
            note_r = bet_box_r + 1

        if note_r < road_split_r:
            rn = f"  {self.rule_note}  "[: stage_w - 6]
            put_str(note_r, max(3, (stage_w - len(rn)) // 2), rn, p["accent"], max_x=stage_w - 2)

        # === LOWER STAGE: AUTHENTIC MACAU BIG ROAD + BEAD PLATE TOTE BOARD (wide & tall) ===
        if wide and h >= 30:
            rb_top = road_split_r + 1
            grid_h = min(6, (h - 3) - (rb_top + 1))
            split_c = 2 + (stage_w - 4) * 58 // 100
            put_str(rb_top, 4, "◆ BIG ROAD (STREAKS & TIE SLASHES) ◆", p["gold"], p["road_bg"], max_x=split_c - 1)
            put_str(rb_top, split_c + 2, "◆ BEAD PLATE (CHRONO) ◆", p["accent2"], p["road_bg"], max_x=stage_w - 2)
            for rr in range(rb_top, h - 3):
                put(rr, split_c, "│", p["border"], p["road_bg"])

            br_cols = max(6, (split_c - 5) // 2)
            vis_br = self.big_road[-br_cols:]
            for ci in range(br_cols):
                gx = 4 + ci * 2
                col_data = vis_br[ci] if ci < len(vis_br) else []
                for ri in range(grid_h):
                    rr = rb_top + 1 + ri
                    if ri < len(col_data):
                        win_c, ties = col_data[ri]
                        col_rgb = p["accent2"] if win_c == "P" else p["bad"]
                        put(rr, gx, "◎" if ties > 0 else "◉", col_rgb, p["road_bg"])
                        if ties > 0:
                            put(rr, gx + 1, "/", p["good"], p["road_bg"])
                    else:
                        put(rr, gx, "·", _lerp_rgb(p["road_bg"], p["muted"], 0.35), p["road_bg"])
                if len(col_data) > grid_h and grid_h > 0:
                    put(rb_top + grid_h, gx + 1, str(min(9, len(col_data))), p["gold"], p["road_bg"])

            bp_cols = max(6, (stage_w - 4 - (split_c + 2)) // 2)
            max_beads = bp_cols * max(1, grid_h)
            vis_beads = self.bead[-max_beads:]
            for ci in range(bp_cols):
                bx_i = split_c + 2 + ci * 2
                for ri in range(grid_h):
                    rr = rb_top + 1 + ri
                    idx_b = ci * grid_h + ri
                    if idx_b < len(vis_beads):
                        bw, bs6 = vis_beads[idx_b]
                        if bw == "P":
                            put(rr, bx_i, "P", p["accent2"], p["p_dark"])
                        elif bw == "B":
                            put(rr, bx_i, "6" if bs6 else "B", p["gold"] if bs6 else p["bad"], p["b_dark"])
                        else:
                            put(rr, bx_i, "T", p["good"], _lerp_rgb(p["road_bg"], p["good"], 0.22))
                    else:
                        put(rr, bx_i, "·", _lerp_rgb(p["road_bg"], p["muted"], 0.35), p["road_bg"])

        # Action / Result Banner along bottom inside salon (row h-2)
        b_col = p[self.banner_kind]
        b_bg = _lerp_rgb(p["rail_bg"], b_col, 0.22 if self.flash_t > 0 else 0.10)
        b_txt = f" {self.banner} "[: max(10, stage_w - 6)]
        put_str(h - 2, max(3, (stage_w - len(b_txt)) // 2), b_txt, b_col, b_bg, max_x=stage_w - 2)

        # === RIGHT COMMAND HUD & PERSISTENT EVENT LOG ===
        rx = stage_w + 2
        rw = panel_w - 4
        rmax = w - 2

        put_str(2, rx, ("MACAU VIP SALON" if rw >= 15 else "MACAU VIP").center(rw)[:rw], p["gold"], _lerp_rgb(p["panel"], p["bg2"], 0.55), max_x=rmax)
        put_str(3, rx, "─" * rw, p["border"], max_x=rmax)

        put_str(4, rx, f"BANKROLL : {self.bankroll:6d} CR", p["gold"], max_x=rmax)
        if self.delta_t > 0 and self.delta_val != 0:
            ds = f"{self.delta_val:+d}"
            if rw >= 26:
                put_str(4, rmax - len(ds), ds, p["good"] if self.delta_val > 0 else p["bad"], max_x=rmax)
        put_str(5, rx, f"PEAK     : {self.best:6d} CR", p["text"], max_x=rmax)
        put_str(6, rx, f"WAGER    : {self._current_bet_amt():4d} CR [↑↓]", p["accent"], max_x=rmax)
        put_str(7, rx, f"SIDE     : {BETS[self.bet_idx][2]}"[:rw], p[BETS[self.bet_idx][3]], max_x=rmax)
        put_str(8, rx, f"8D SHOE  : {len(self.shoe):3d}/416", p["muted"], max_x=rmax)

        cur_r = 9
        p_cnt = sum(1 for bw, _ in self.bead if bw == "P")
        b_cnt = sum(1 for bw, _ in self.bead if bw == "B")
        t_cnt = sum(1 for bw, _ in self.bead if bw == "T")
        if h >= 20:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"TALLY: P {p_cnt} · B {b_cnt} · T {t_cnt}", p["text"], max_x=rmax)
            cur_r += 1
            spd = "TURBO" if self.turbo_squeeze else "DRAMATIC"
            put_str(cur_r, rx, f"SQUEEZE: {spd} [c/x]"[:rw], p["accent2"], max_x=rmax)
            cur_r += 1

        # Compact Big Road (for 80x20) OR Big Eye Boy derived road (for wide screens)
        if h >= 24:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            if wide:
                put_str(cur_r, rx, "BIG EYE BOY (DERIVED)", p["gold"], max_x=rmax)
                cur_r += 1
                be_cols = max(5, rw // 2)
                be_rows = 4 if h >= 32 else 3
                vis_be = self.big_eye[-be_cols:]
                for ri in range(be_rows):
                    if cur_r + ri >= h - 3:
                        break
                    for ci in range(be_cols):
                        gx = rx + ci * 2
                        if ci < len(vis_be) and ri < len(vis_be[ci]):
                            ev = vis_be[ci][ri]
                            put(cur_r + ri, gx, "◆" if ev == "R" else "◇", p["bad"] if ev == "R" else p["accent2"])
                        else:
                            put(cur_r + ri, gx, "·", _lerp_rgb(p["panel"], p["muted"], 0.35))
                cur_r += be_rows
            else:
                put_str(cur_r, rx, "BIG ROAD", p["gold"], max_x=rmax)
                cur_r += 1
                br_c = max(5, rw // 2)
                for ri in range(3):
                    if cur_r + ri >= h - 3:
                        break
                    for ci, col_d in enumerate(self.big_road[-br_c:]):
                        if ri < len(col_d):
                            wc, _ = col_d[ri]
                            put(cur_r + ri, rx + ci * 2, "◉", p["accent2"] if wc == "P" else p["bad"])
                cur_r += 3

        if cur_r + 2 < h - 2:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "EVENT LOG", p["accent"], max_x=rmax)
            cur_r += 1
            avail_logs = max(1, (h - 2) - cur_r)
            for li, (ltxt, lkind) in enumerate(self.log_lines[-min(avail_logs, 10):]):
                if cur_r + li < h - 2:
                    put_str(cur_r + li, rx, ("▸ " + ltxt)[:rw], p.get(lkind, p["text"]), max_x=rmax)

        # Row 0 HUD & Row h-1 Controls
        left_h = f" ◆ MACAU VIP PUNTO BANCO · 8D SHOE ({len(self.shoe)}) · P {p_cnt} / B {b_cnt} / T {t_cnt} · {self.theme.get('name', 'MACAU')} "
        right_h = f" BANK {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
        put_str(0, 0, left_h, p["gold"], max_x=max(10, w - len(right_h) - 1))
        put_str(0, max(1, w - len(right_h)), right_h, p["accent2"], max_x=w)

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
                ("MACAU VIP BACCARAT (PUNTO BANCO) — RULES & LEGEND", p["gold"]),
                ("─" * (mw - 4), p["border"]),
                ("GOAL: Bet on PLAYER, BANKER, TIE, or SUPER 6. Closest to 9 wins!", p["text"]),
                ("VALUES: Ace=1 · 2-9=Face · 10/J/Q/K=0 · Totals wrap modulo 10.", p["accent2"]),
                ("CONTROLS:", p["accent"]),
                ("  [1 / 2 / 3 / 4]     Select Bet: 1=Player 2=Banker 3=Tie 4=Super6", p["text"]),
                ("  [← / →]             Cycle Bet Zone", p["text"]),
                ("  [↑ / ↓]             Adjust Wager (50 / 100 / 250 / 500 CR)", p["text"]),
                ("  [Space / Enter]     DEAL & SQUEEZE  (or SNAP REVEAL mid-squeeze)", p["text"]),
                ("  [c / x]             Toggle Squeeze Speed (Dramatic vs Turbo)", p["text"]),
                ("  [r]                 Instant Reset   [t] Theme   [?] Close", p["text"]),
                ("PAYOUTS & MACAU ROADS:", p["gold"]),
                ("  PLAYER 1:1 · BANKER 0.95:1 (1.06% HE) · TIE 8:1 · SUPER 6 12:1", p["text"]),
                ("  ◉ Blue/Red  Big Road streak · / Green slash = Tie · 6 = Super 6", p["good"]),
                ("  ◆ / ◇       Big Eye Boy derived symmetry (Red=Pattern Blue=Chop)", p["warn"]),
                ("  SQUEEZE     Peels bottom edge: 2 LEG (4-5), 3 LEG (6-8), 4 LEG!", p["accent2"]),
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
