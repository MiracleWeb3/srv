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
SUITS = ["♠", "♥", "♦", "♣"]
BET_TIERS = [50, 100, 250, 500]
SIDE_TIERS = [0, 25, 50]

DEFAULT_THEME = {
    "key": "monte-carlo",
    "name": "MONTE CARLO LOUNGE",
    "bg": (8, 19, 15),
    "bg2": (13, 33, 25),
    "panel": (16, 26, 22),
    "border": (118, 92, 54),
    "text": (244, 239, 226),
    "muted": (140, 166, 150),
    "accent": (240, 198, 96),
    "accent2": (106, 214, 238),
    "good": (98, 232, 154),
    "warn": (246, 194, 78),
    "bad": (238, 82, 98),
    "gold": (254, 218, 108),
}

CHIP_STYLES = [
    (500, (158, 76, 216), (250, 216, 112), "500"),
    (100, (34, 38, 48), (246, 206, 98), "100"),
    (50, (48, 126, 218), (240, 244, 250), " 50"),
    (25, (42, 168, 104), (242, 246, 236), " 25"),
    (5, (206, 52, 68), (248, 242, 234), "  5"),
]


def _card_num(rank):
    if rank == "A":
        return 11
    if rank in ("K", "Q", "J", "10"):
        return 10
    return int(rank)


def _hand_eval(cards):
    """Returns (total, is_soft)."""
    tot = 0
    aces = 0
    for r, _ in cards:
        if r == "A":
            tot += 11
            aces += 1
        elif r in ("K", "Q", "J", "10"):
            tot += 10
        else:
            tot += int(r)
    while tot > 21 and aces > 0:
        tot -= 10
        aces -= 1
    return tot, aces > 0


def _hand_val(cards):
    return _hand_eval(cards)[0]


def _hilo_delta(rank):
    if rank in ("2", "3", "4", "5", "6"):
        return 1
    if rank in ("10", "J", "Q", "K", "A"):
        return -1
    return 0


def _basic_strategy(cards, dealer_up_rank, can_dbl, can_split, can_surr):
    """Exact 6-Deck S17 Vegas Basic Strategy Coach."""
    d = _card_num(dealer_up_rank)
    tot, soft = _hand_eval(cards)
    is_pair = len(cards) == 2 and _card_num(cards[0][0]) == _card_num(cards[1][0])

    if can_surr and not soft and not (is_pair and cards[0][0] == "8"):
        if tot == 16 and d in (9, 10, 11):
            return "SURR"
        if tot == 15 and d == 10:
            return "SURR"

    if can_split and is_pair:
        pv = _card_num(cards[0][0])
        if pv in (11, 8):
            return "SPLIT"
        if pv == 9 and d not in (7, 10, 11):
            return "SPLIT"
        if pv == 7 and d <= 7:
            return "SPLIT"
        if pv == 6 and d <= 6:
            return "SPLIT"
        if pv == 4 and d in (5, 6):
            return "SPLIT"
        if pv in (2, 3) and d <= 7:
            return "SPLIT"

    if soft:
        if tot >= 19:
            return "STAND"
        if tot == 18:
            if d in (3, 4, 5, 6) and can_dbl:
                return "DBL"
            if d in (2, 7, 8):
                return "STAND"
            return "HIT"
        if tot == 17:
            return "DBL" if (d in (3, 4, 5, 6) and can_dbl) else "HIT"
        if tot in (15, 16):
            return "DBL" if (d in (4, 5, 6) and can_dbl) else "HIT"
        if tot in (13, 14):
            return "DBL" if (d in (5, 6) and can_dbl) else "HIT"
        return "HIT"

    if tot >= 17:
        return "STAND"
    if 13 <= tot <= 16:
        return "STAND" if d <= 6 else "HIT"
    if tot == 12:
        return "STAND" if 4 <= d <= 6 else "HIT"
    if tot == 11:
        return "DBL" if can_dbl else "HIT"
    if tot == 10:
        return "DBL" if (can_dbl and d <= 9) else "HIT"
    if tot == 9:
        return "DBL" if (can_dbl and 3 <= d <= 6) else "HIT"
    return "HIT"


def _eval_perfect_pair(cards):
    if len(cards) < 2:
        return None, 0
    (r1, s1), (r2, s2) = cards[0], cards[1]
    if r1 != r2:
        return None, 0
    if s1 == s2:
        return "PERFECT PAIR 25:1", 25
    red1 = s1 in ("♥", "♦")
    red2 = s2 in ("♥", "♦")
    if red1 == red2:
        return "COLORED PAIR 12:1", 12
    return "MIXED PAIR 6:1", 6


def _card_pips_9x7(rk, su):
    """Returns 3 interior 7-char rows of authentic suit pips or royal court crests."""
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


def _decompose_chips(amount, max_stacks=2):
    """Break chip amount into up to max_stacks visual chip stacks (color, stripe, label, count)."""
    rem = max(0, int(amount))
    stacks = []
    for val, col, stripe, lbl in CHIP_STYLES:
        if rem >= val:
            raw_cnt = rem // val
            rem -= raw_cnt * val
            vis_cnt = min(5, max(2, raw_cnt))
            stacks.append((col, stripe, lbl, vis_cnt))
            if len(stacks) >= max_stacks:
                break
    if not stacks:
        stacks.append(((64, 78, 72), (140, 165, 152), "  0", 1))
    return stacks


class Game:
    V2_KEYS = True
    TITLE = "MONTE CARLO BLACKJACK 21"
    CONTROLS = "[Space/↑] Hit/Deal · [↓] Stand · [→] Dbl · [←] Split · [c/x] Surr · [1-4] Ставка · [5] PP · [r] Рестарт · [?] Легенда"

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
        self.bet_idx = 1
        self.bet = BET_TIERS[self.bet_idx]
        self.side_idx = 1
        self.side_bet = SIDE_TIERS[self.side_idx]
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.flash_kind = "good"

        self.shoe = []
        self.running_count = 0
        self.heat = 10.0
        self.hands = []
        self.active_idx = 0
        self.dealer = []
        self.phase = "PLAY"  # PLAY | DONE | BACKED_OFF
        self.result_txt = ""
        self.result_kind = "accent2"
        self.pp_txt = ""
        self.pp_kind = "gold"
        self.wins = 0
        self.losses = 0
        self.pushes = 0
        self.hand_num = 0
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

        # Monte Carlo Midnight Lounge derives baize & mahogany rail directly from active theme
        felt_tint = (10, 48, 34)
        wood_tint = (68, 32, 18)
        felt_dark = _lerp_rgb(bg, felt_tint, 0.22)
        felt_mid = _lerp_rgb(bg2, felt_tint, 0.28)
        felt_lit = _lerp_rgb(_lerp_rgb(bg2, panel, 0.55), (20, 74, 52), 0.30)
        felt_spot = _lerp_rgb(felt_lit, gold, 0.08)
        wood_bg = _lerp_rgb(bg, wood_tint, 0.45)
        wood_hi = _lerp_rgb(border, (158, 96, 48), 0.45)
        brass = _lerp_rgb(gold, accent, 0.45)
        return {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "felt_dark": felt_dark, "felt_mid": felt_mid, "felt_lit": felt_lit,
            "felt_spot": felt_spot, "wood_bg": wood_bg, "wood_hi": wood_hi, "brass": brass,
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
        w, h = self.w, self.h
        wide = w >= 110
        if wide:
            panel_w = max(32, min(64, int(w * 0.28)))
            stage_w = w - panel_w
        else:
            panel_w = 24 if w >= 76 else 20
            stage_w = w - panel_w
        return wide, stage_w, panel_w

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

        # Curved Monte Carlo mahogany rail & baize table arc in left stage (rows 1..h-2, cols 0..stage_w-1)
        cx = stage_w * 0.50
        cy = 1.0 + (h - 2) * 0.04
        rx_out = max(12.0, stage_w * 0.492)
        ry_out = max(8.0, (h - 2) * 0.945)
        rx_in = max(10.0, rx_out - (2.8 if wide else 1.6))
        ry_in = max(6.0, ry_out - (1.8 if h >= 26 else 1.1))

        for r in range(1, h - 1):
            dy_out = max(0.0, (r - cy) / ry_out) if r >= cy else (cy - r) / (ry_out * 2.4)
            dy_in = max(0.0, (r - cy) / ry_in) if r >= cy else (cy - r) / (ry_in * 2.4)
            for c in range(stage_w):
                dx_out = (c - cx) / rx_out
                d_out = dx_out * dx_out + dy_out * dy_out
                dx_in = (c - cx) / rx_in
                d_in = dx_in * dx_in + dy_in * dy_in

                if r == 1 and 2 <= c < stage_w - 2:
                    # Top mahogany dealer rail
                    bg_bg[r][c] = p["wood_bg"]
                    bg_ch[r][c] = "═"
                    bg_fg[r][c] = p["brass"]
                elif d_in <= 1.0:
                    # Quantized 3-band emerald baize table surface (fast RLE!)
                    if d_in < 0.34:
                        bg_bg[r][c] = p["felt_spot"]
                    elif d_in < 0.72:
                        bg_bg[r][c] = p["felt_lit"]
                    else:
                        bg_bg[r][c] = p["felt_mid"]
                elif d_out <= 1.0:
                    # Smooth mahogany curved rail cushion + crisp 1-cell brass inner lip
                    bg_bg[r][c] = p["wood_bg"]
                    if d_in <= 1.042:
                        bg_ch[r][c] = "═" if abs(dx_in) < 0.55 else ("╱" if (c > cx) else "╲")
                        bg_fg[r][c] = p["brass"]
                    elif d_out >= 0.955:
                        bg_ch[r][c] = "─" if abs(dx_out) < 0.55 else ("╱" if (c > cx) else "╲")
                        bg_fg[r][c] = p["wood_hi"]
                else:
                    # Midnight lounge floor outside rail
                    bg_bg[r][c] = p["bg"]

        # Subtle engraved brass betting arc cleanly under dealer cards
        if h >= 26 and stage_w >= 68:
            arc_cy = 1.0 + (h - 2) * 0.08
            arc_rx = stage_w * 0.38
            arc_ry = (h - 2) * 0.28
            for c in range(max(5, int(cx - arc_rx)), min(stage_w - 5, int(cx + arc_rx) + 1)):
                nx = (c - cx) / max(1.0, arc_rx)
                rem = 1.0 - nx * nx
                if rem > 0.08:
                    ar = int(round(arc_cy + arc_ry * math.sqrt(rem)))
                    if 4 <= ar < h - 5:
                        bg_ch[ar][c] = "·"
                        bg_fg[ar][c] = _lerp_rgb(p["felt_lit"], p["brass"], 0.52)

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
        bg_ch[1][px0] = "╔"
        bg_ch[1][w - 1] = "╗"
        bg_ch[h - 2][px0] = "╚"
        bg_ch[h - 2][w - 1] = "╝"
        for c in range(px0 + 1, w - 1):
            bg_ch[1][c] = "═"
            bg_fg[1][c] = bdr
            bg_ch[h - 2][c] = "═"
            bg_fg[h - 2][c] = bdr

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _heat_stage(self):
        if self.heat >= 95.0:
            return 3, "BACKED OFF!", "X_X", 135, "bad", "Security is escorting you out!"
        if self.heat >= 65.0:
            return 2, "FLAT-BET CAP", ">_<", 130, "warn", "Max bet capped at 100 CR!"
        if self.heat >= 35.0:
            return 1, "EYES ON YOU", "-_-", 115, "gold", "Pit boss notes your bet spread."
        return 0, "CALM LOUNGE", "o_o", 65, "good", "Table is relaxed. Spread freely."

    def _build_shoe(self):
        self.shoe = [(r, s) for _ in range(6) for r in RANKS for s in SUITS]
        random.shuffle(self.shoe)
        self.running_count = 0

    def _draw(self, count_visible=True):
        _, _, _, cut_cards, _, _ = self._heat_stage()
        if len(self.shoe) < cut_cards:
            self._build_shoe()
            self._log("CUT CARD! Fresh 6-deck shoe shuffled", "accent2")
        c = self.shoe.pop()
        if count_visible:
            self.running_count += _hilo_delta(c[0])
        return c

    def _true_count(self):
        decks_left = max(0.5, round((len(self.shoe) / 52.0) * 2.0) / 2.0)
        return self.running_count / decks_left

    def _cur_hand(self):
        return self.hands[min(self.active_idx, len(self.hands) - 1)]

    def _can_double(self, hand):
        return len(hand["cards"]) == 2 and self.bankroll >= hand["bet"]

    def _can_split(self, hand):
        return (
            len(self.hands) == 1
            and len(hand["cards"]) == 2
            and _card_num(hand["cards"][0][0]) == _card_num(hand["cards"][1][0])
            and self.bankroll >= hand["bet"]
        )

    def _can_surrender(self, hand):
        return len(self.hands) == 1 and len(hand["cards"]) == 2

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.58)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·"]),
                ttl, ttl, rgb0, rgb1,
            ])

    def _reset_session(self, announce=True):
        self.bankroll = 1000
        self.bet_idx = 1
        self.bet = BET_TIERS[self.bet_idx]
        self.side_idx = 1
        self.side_bet = SIDE_TIERS[self.side_idx]
        self.heat = 10.0
        self.wins = 0
        self.losses = 0
        self.pushes = 0
        self.hand_num = 0
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.particles = []
        self.log_lines = []
        self._build_shoe()
        self._log("Welcome to Monte Carlo 6D S17 · BJ 3:2", "gold")
        if announce:
            self._log("Session reset · Bankroll 1000 CR", "accent2")
        self._deal(from_user=False)
        self.score = float(self.bankroll + sum(h["bet"] for h in self.hands))
        self.best = max(self.best, int(self.score))

    def _reset_backed_off(self):
        bribe = 150 if self.bankroll >= 250 else 0
        if bribe > 0:
            self.bankroll -= bribe
            self._note_delta(-bribe)
            self._log(f"Bribed Pit Boss -{bribe} CR · New salon", "warn")
        else:
            self._log("Moved to fresh Monte Carlo table", "accent2")
        self.heat = 10.0
        self._build_shoe()
        self.border_flash = 0.25
        self.border_flash_col = 51
        self.sfx.play("deflect")
        self._deal(from_user=True)

    def _deal(self, from_user=True):
        st_idx, _, _, _, _, _ = self._heat_stage()
        if st_idx >= 3:
            self.phase = "BACKED_OFF"
            self.result_txt = "PIT BOSS BACKED YOU OFF! [Space/c] BRIBE & NEW TABLE"
            self.result_kind = "bad"
            self._log("BACKED OFF! Heat hit 95% — switch tables", "bad")
            return

        if self.bankroll < BET_TIERS[0]:
            self.bankroll = 1000
            self._note_delta(1000)
            self._log("HOUSE CREDIT REBUY +1000 CR", "gold")
            if from_user:
                self.sfx.play("coin")

        tc = self._true_count()
        target_bet = BET_TIERS[self.bet_idx]
        if st_idx >= 2 and target_bet > 100:
            target_bet = 100
            self._log("Flat-Bet Warning: wager capped at 100 CR", "warn")
        self.bet = min(self.bankroll, target_bet)
        self.bankroll -= self.bet
        self.hand_num += 1

        if tc >= 1.5 and self.bet >= 200:
            self.heat = min(100.0, self.heat + 14.0)
        elif tc >= 1.0 and self.bet >= 150:
            self.heat = min(100.0, self.heat + 7.0)
        else:
            self.heat = max(5.0, self.heat - 4.0)

        self.side_bet = SIDE_TIERS[self.side_idx]
        paid_side = 0
        if self.side_bet > 0 and self.bankroll >= self.side_bet:
            self.bankroll -= self.side_bet
            paid_side = self.side_bet

        p_cards = [self._draw(True), self._draw(True)]
        self.dealer = [self._draw(True), self._draw(False)]
        self.hands = [{
            "cards": p_cards,
            "bet": self.bet,
            "stood": False,
            "busted": False,
            "surrendered": False,
            "doubled": False,
            "split_hand": False,
            "res": "",
        }]
        self.active_idx = 0
        self.phase = "PLAY"
        self.pp_txt = ""
        self.pp_kind = "muted"

        p_str = f"{p_cards[0][0]}{p_cards[0][1]} {p_cards[1][0]}{p_cards[1][1]}"
        d_str = f"{self.dealer[0][0]}{self.dealer[0][1]}"
        self._log(f"#{self.hand_num} Bet {self.bet}CR · You {p_str} vs {d_str}", "accent2")

        if paid_side > 0:
            pp_lbl, pp_mult = _eval_perfect_pair(p_cards)
            if pp_mult > 0:
                pp_win = paid_side * (pp_mult + 1)
                self.bankroll += pp_win
                net_pp = pp_win - paid_side
                self._note_delta(net_pp)
                self.pp_txt = f"★ {pp_lbl}! +{net_pp} CR ★"
                self.pp_kind = "gold"
                self._log(f"{pp_lbl}! +{net_pp} CR", "gold")
                self.border_flash = 0.30
                self.border_flash_col = 226
                self.flash_t = 0.45
                self.flash_kind = "gold"
                self._sparks(self.w * 0.35, self.h * 0.65, 18, self._pal["gold"], self._pal["good"])
                if from_user:
                    self.sfx.play("win")
            else:
                self.pp_txt = f"PP SIDE {paid_side} CR · NO PAIR"
                self.pp_kind = "muted"

        self._refresh_prompt()
        if _hand_val(p_cards) == 21:
            self._finish_dealer(from_user=from_user)

    def _refresh_prompt(self):
        if self.phase != "PLAY":
            return
        hand = self._cur_hand()
        parts = ["[Space/↑] HIT", "[↓] STAND"]
        if self._can_double(hand):
            parts.append("[→] DBL")
        if self._can_split(hand):
            parts.append("[←] SPLIT")
        if self._can_surrender(hand):
            parts.append("[c/x] SURR")
        self.result_txt = "  ·  ".join(parts)
        self.result_kind = "accent2"

    def _advance_hand(self, from_user=True):
        if self.active_idx + 1 < len(self.hands):
            self.active_idx += 1
            nxt = self._cur_hand()
            self._log(f"Advancing to Split Hand #{self.active_idx + 1}", "accent")
            self._refresh_prompt()
            if _hand_val(nxt["cards"]) == 21:
                nxt["stood"] = True
                self._finish_dealer(from_user=from_user)
        else:
            self._finish_dealer(from_user=from_user)

    def _hit(self, from_user=True):
        hand = self._cur_hand()
        c = self._draw(True)
        hand["cards"].append(c)
        val = _hand_val(hand["cards"])
        self._log(f"HIT -> {c[0]}{c[1]} (total {val})", "text")
        if from_user:
            self.sfx.play("select")
        if val > 21:
            hand["busted"] = True
            hand["res"] = "BUST"
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.flash_t = 0.35
            self.flash_kind = "bad"
            self._log(f"BUST ({val})! -{hand['bet']} CR", "bad")
            self._sparks(self.w * 0.35, self.h * 0.68, 14, self._pal["warn"], self._pal["bad"])
            if from_user:
                self.sfx.play("crash")
            self._advance_hand(from_user=from_user)
        elif val == 21:
            hand["stood"] = True
            self._log("Hit 21! Auto-stand.", "good")
            self._advance_hand(from_user=from_user)
        else:
            self._refresh_prompt()

    def _stand(self, from_user=True):
        hand = self._cur_hand()
        hand["stood"] = True
        self._log(f"STAND on {_hand_val(hand['cards'])}", "muted")
        if from_user:
            self.sfx.play("select")
        self._advance_hand(from_user=from_user)

    def _double(self, from_user=True):
        hand = self._cur_hand()
        if not self._can_double(hand):
            self._log("Double unavailable (need 2 cards & funds)", "warn")
            if from_user:
                self.sfx.play("deflect")
            return
        self.bankroll -= hand["bet"]
        hand["bet"] *= 2
        hand["doubled"] = True
        if self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + 8.0)
        c = self._draw(True)
        hand["cards"].append(c)
        val = _hand_val(hand["cards"])
        self._log(f"DOUBLE ({hand['bet']}CR) -> {c[0]}{c[1]} ({val})", "gold")
        if from_user:
            self.sfx.play("boost")
        if val > 21:
            hand["busted"] = True
            hand["res"] = "BUST"
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.flash_t = 0.35
            self.flash_kind = "bad"
            if from_user:
                self.sfx.play("crash")
        else:
            hand["stood"] = True
        self._advance_hand(from_user=from_user)

    def _split(self, from_user=True):
        hand = self._cur_hand()
        if not self._can_split(hand):
            self._log("Split needs equal-value pair & funds", "warn")
            if from_user:
                self.sfx.play("deflect")
            return
        self.bankroll -= hand["bet"]
        c1, c2 = hand["cards"][0], hand["cards"][1]
        d1, d2 = self._draw(True), self._draw(True)
        h1 = {"cards": [c1, d1], "bet": hand["bet"], "stood": False, "busted": False, "surrendered": False, "doubled": False, "split_hand": True, "res": ""}
        h2 = {"cards": [c2, d2], "bet": hand["bet"], "stood": False, "busted": False, "surrendered": False, "doubled": False, "split_hand": True, "res": ""}
        self.hands = [h1, h2]
        self.active_idx = 0
        if self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + 7.0)
        self._log(f"SPLIT! H1:{_hand_val(h1['cards'])} · H2:{_hand_val(h2['cards'])}", "accent")
        if from_user:
            self.sfx.play("boost")
        self._refresh_prompt()
        if _hand_val(h1["cards"]) == 21:
            h1["stood"] = True
            self._advance_hand(from_user=from_user)

    def _surrender(self, from_user=True):
        hand = self._cur_hand()
        if not self._can_surrender(hand):
            self._log("Surrender only on opening 2-card hand", "warn")
            if from_user:
                self.sfx.play("deflect")
            return
        hand["surrendered"] = True
        hand["res"] = "SURR"
        refund = hand["bet"] // 2
        lost = hand["bet"] - refund
        self.bankroll += refund
        self._note_delta(-lost)
        self.heat = max(5.0, self.heat - 6.0)
        self.losses += 1
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        self.phase = "DONE"
        self.result_txt = f"SURRENDERED · RETURNED {refund} CR (-{lost}) · [Space/Enter] DEAL"
        self.result_kind = "warn"
        self._log(f"SURRENDER -{lost} CR (Heat cooled)", "warn")
        self.score = float(self.bankroll)
        if from_user:
            self.sfx.play("select")

    def _finish_dealer(self, from_user=True):
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        any_live = any(not h_obj["busted"] and not h_obj["surrendered"] for h_obj in self.hands)
        if any_live:
            while _hand_val(self.dealer) < 17:
                self.dealer.append(self._draw(True))
        dv = _hand_val(self.dealer)
        self.phase = "DONE"

        net = 0
        won_any = False
        bj_hit = False
        for hand in self.hands:
            pv = _hand_val(hand["cards"])
            if hand["busted"]:
                net -= hand["bet"]
                self.losses += 1
                hand["res"] = "BUST"
                continue
            is_bj = pv == 21 and len(hand["cards"]) == 2 and not hand["split_hand"]
            if is_bj and not (dv == 21 and len(self.dealer) == 2):
                win = int(round(hand["bet"] * 2.5))
                self.bankroll += win
                net += win - hand["bet"]
                self.wins += 1
                won_any = True
                bj_hit = True
                hand["res"] = "BJ 3:2!"
            elif dv > 21 or pv > dv:
                self.bankroll += hand["bet"] * 2
                net += hand["bet"]
                self.wins += 1
                won_any = True
                hand["res"] = "WIN"
            elif pv == dv:
                self.bankroll += hand["bet"]
                self.pushes += 1
                hand["res"] = "PUSH"
            else:
                net -= hand["bet"]
                self.losses += 1
                hand["res"] = "LOSE"

        self._note_delta(net)
        if won_any and self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + (8.0 if bj_hit else 4.0))
        elif net < 0:
            self.heat = max(5.0, self.heat - 3.0)

        if bj_hit:
            self.border_flash = 0.34
            self.border_flash_col = 226
            self.flash_t = 0.55
            self.flash_kind = "gold"
            self.result_txt = f"★ BLACKJACK 3:2! +{net} CR · [Space/Enter] DEAL ★"
            self.result_kind = "gold"
            self._log(f"BLACKJACK 3:2! +{net} CR (DLR {dv})", "gold")
            self._sparks(self.w * 0.36, self.h * 0.52, 22, self._pal["gold"], self._pal["good"])
            if from_user:
                self.sfx.play("win")
        elif net > 0:
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.flash_t = 0.38
            self.flash_kind = "good"
            d_note = "DEALER BUST!" if dv > 21 else f"DLR {dv}"
            self.result_txt = f"WIN +{net} CR ({d_note}) · [Space/Enter] DEAL · [1-4/←→] BET"
            self.result_kind = "good"
            self._log(f"WIN +{net} CR ({d_note})", "good")
            self._sparks(self.w * 0.36, self.h * 0.52, 14, self._pal["good"], self._pal["accent2"])
            if from_user:
                self.sfx.play("coin")
        elif net == 0:
            self.result_txt = f"PUSH (DLR {dv}) · [Space/Enter] DEAL · [5] PP SIDE"
            self.result_kind = "accent2"
            self._log(f"PUSH vs Dealer {dv} (stake returned)", "accent2")
            if from_user:
                self.sfx.play("select")
        else:
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.flash_t = 0.38
            self.flash_kind = "bad"
            self.result_txt = f"DEALER {dv} WINS ({net} CR) · [Space/Enter] DEAL"
            self.result_kind = "bad"
            self._log(f"DEALER {dv} wins ({net} CR)", "bad")
            if from_user:
                self.sfx.play("crash")

        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)

    def _set_bet_tier(self, idx):
        self.bet_idx = max(0, min(len(BET_TIERS) - 1, idx))
        self.bet = BET_TIERS[self.bet_idx]
        lbl = "Next bet" if self.phase == "PLAY" else "Wager"
        self._log(f"{lbl} set to {self.bet} CR", "accent")
        self.sfx.play("select")

    def _toggle_side(self):
        self.side_idx = (self.side_idx + 1) % len(SIDE_TIERS)
        self.side_bet = SIDE_TIERS[self.side_idx]
        s_txt = f"{self.side_bet} CR" if self.side_bet else "OFF"
        self.pp_txt = f"PERFECT PAIRS SIDE BET: {s_txt}"
        self.pp_kind = "gold" if self.side_bet else "muted"
        self._log(f"Perfect Pairs side bet: {s_txt}", "gold" if self.side_bet else "muted")
        self.sfx.play("select")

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
        if action in ("1", "2", "3", "4"):
            self._set_bet_tier(int(action) - 1)
            return
        if action == "5":
            self._toggle_side()
            return

        if self.phase == "BACKED_OFF":
            if action in ("space", "enter", "action", "slow"):
                self._reset_backed_off()
            return

        if self.phase == "DONE":
            if action == "left":
                self._set_bet_tier(self.bet_idx - 1)
            elif action == "right":
                self._set_bet_tier(self.bet_idx + 1)
            elif action in ("up", "down", "jump", "slow"):
                self._toggle_side()
            elif action in ("space", "enter", "action"):
                self._deal(from_user=True)
                self.sfx.play("select")
            return

        # Active PLAY phase
        if action in ("space", "enter", "action", "up", "jump"):
            self._hit(from_user=True)
        elif action == "down":
            self._stand(from_user=True)
        elif action == "right":
            self._double(from_user=True)
        elif action == "left":
            self._split(from_user=True)
        elif action == "slow":
            self._surrender(from_user=True)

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
            cr = ch_grid[r]
            fr = fg_grid[r]
            br = bg_grid[r]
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
            r1 = min(h, r0 + rh)
            c1 = min(w, c0 + cw)
            for rr in range(max(0, r0), r1):
                cr = ch_grid[rr]
                fr = fg_grid[rr]
                br = bg_grid[rr]
                for cc in range(max(0, c0), c1):
                    cr[cc] = ch
                    fr[cc] = fg
                    br[cc] = bg

        def draw_shadow(top_r, cx, cw, ch_h):
            if not use_color:
                return
            for rr in range(top_r + 1, min(h - 1, top_r + ch_h + 1)):
                sc = cx + cw
                if 0 <= sc < stage_w:
                    bg_grid[rr][sc] = _scale_rgb(bg_grid[rr][sc], 0.48)
            sr = top_r + ch_h
            if 0 <= sr < h - 1:
                for cc in range(max(0, cx + 1), min(stage_w, cx + cw + 1)):
                    bg_grid[sr][cc] = _scale_rgb(bg_grid[sr][cc], 0.48)

        def draw_card_9x7(top_r, cx, card, face_down=False, highlight=False, win_glow=False):
            cw, ch_h = 9, 7
            if cx < 1 or cx + cw >= stage_w or top_r < 2 or top_r + ch_h > h - 2:
                return
            draw_shadow(top_r, cx, cw, ch_h)
            if face_down:
                card_bg = (24, 38, 76)
                bdr = p["gold"] if highlight else (106, 154, 228)
                pat_fg = (96, 148, 224)
                crest_fg = (232, 198, 108)
                put_str(top_r, cx, "╭───────╮", bdr, card_bg, shake=True)
                lines = (
                    ("◈─◇─◇─◈", pat_fg),
                    ("│╱╲◈╱╲│", pat_fg),
                    ("◇◈✦★✦◈◇", crest_fg),
                    ("│╲╱◈╲╱│", pat_fg),
                    ("◈─◇─◇─◈", pat_fg),
                )
                for idx, (ln, lfg) in enumerate(lines):
                    put(top_r + 1 + idx, cx, "│", bdr, card_bg, shake=True)
                    put_str(top_r + 1 + idx, cx + 1, ln, lfg, card_bg, shake=True)
                    put(top_r + 1 + idx, cx + 8, "│", bdr, card_bg, shake=True)
                put_str(top_r + 6, cx, "╰───────╯", bdr, card_bg, shake=True)
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                ink = (206, 28, 52) if is_red else (20, 26, 42)
                court_gold = (176, 122, 24)
                card_bg = (255, 248, 206) if win_glow else ((252, 248, 232) if highlight else (246, 242, 232))
                bdr = p["gold"] if (win_glow or highlight) else (164, 158, 144)
                put_str(top_r, cx, "╭───────╮", bdr, card_bg, shake=True)
                top_line = f"{rk:<2s}    {su}"
                bot_line = f"{su}    {rk:>2s}"
                pips = _card_pips_9x7(rk, su)
                all_in = (top_line, pips[0], pips[1], pips[2], bot_line)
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

        def draw_card_7x5(top_r, cx, card, face_down=False, highlight=False, win_glow=False):
            cw, ch_h = 7, 5
            if cx < 1 or cx + cw >= stage_w or top_r < 2 or top_r + ch_h > h - 1:
                return
            draw_shadow(top_r, cx, cw, ch_h)
            if face_down:
                card_bg = (24, 38, 76)
                bdr = (106, 154, 228)
                put_str(top_r, cx, "╭─────╮", bdr, card_bg, shake=True)
                put_str(top_r + 1, cx, "│╱╲◈╱╲│", (96, 148, 224), card_bg, shake=True)
                put_str(top_r + 2, cx, "│◇✦★✦◇│", (232, 198, 108), card_bg, shake=True)
                put_str(top_r + 3, cx, "│╲╱◈╲╱│", (96, 148, 224), card_bg, shake=True)
                put_str(top_r + 4, cx, "╰─────╯", bdr, card_bg, shake=True)
            else:
                rk, su = card
                ink = (206, 28, 52) if su in ("♥", "♦") else (20, 26, 42)
                card_bg = (255, 248, 206) if win_glow else (246, 242, 232)
                bdr = p["gold"] if (win_glow or highlight) else (164, 158, 144)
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

        def draw_card_5x3(top_r, cx, card, face_down=False, highlight=False, win_glow=False):
            if cx < 1 or cx + 5 >= stage_w or top_r < 2 or top_r + 3 > h - 1:
                return
            if face_down:
                put_str(top_r, cx, "╭───╮", (106, 154, 228), (24, 38, 76), shake=True)
                put_str(top_r + 1, cx, "│░◈░│", (232, 198, 108), (24, 38, 76), shake=True)
                put_str(top_r + 2, cx, "╰───╯", (106, 154, 228), (24, 38, 76), shake=True)
            else:
                rk, su = card
                ink = (206, 28, 52) if su in ("♥", "♦") else (20, 26, 42)
                card_bg = (255, 248, 206) if win_glow else (246, 242, 232)
                bdr = p["gold"] if (win_glow or highlight) else (164, 158, 144)
                tok = f"{rk}{su}".center(3)[:3]
                put_str(top_r, cx, "╭───╮", bdr, card_bg, shake=True)
                put(top_r + 1, cx, "│", bdr, card_bg, shake=True)
                put_str(top_r + 1, cx + 1, tok, ink, card_bg, shake=True)
                put(top_r + 1, cx + 4, "│", bdr, card_bg, shake=True)
                put_str(top_r + 2, cx, "╰───╯", bdr, card_bg, shake=True)

        def draw_chip_stack(base_r, cx, amount, label=None):
            stacks = _decompose_chips(amount, max_stacks=2)
            for si, (col, stripe, lbl, cnt) in enumerate(stacks):
                sx = cx + si * 8
                if sx + 7 >= stage_w:
                    break
                top = base_r - cnt
                if top < 2:
                    cnt = max(1, base_r - 2)
                    top = base_r - cnt
                put_str(top, sx, "╭═◈═╮", stripe, col)
                put_str(top + 1, sx, f"│{lbl}│", stripe, col)
                for k in range(cnt):
                    rr = top + 2 + k
                    if rr < h - 2:
                        put_str(rr, sx, "╰═╤═╯", stripe, _scale_rgb(col, 0.82))
            if label and base_r + 2 < h - 2:
                put_str(base_r + 2, cx, label, p["gold"], max_x=stage_w - 2)

        # Draw ambient felt sparks BEFORE cards & UI so text stays razor-sharp
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            ix, iy = int(round(px)), int(round(py))
            if 2 <= ix < stage_w - 2 and 2 <= iy < h - 2:
                put(iy, ix, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        hide_hole = self.phase == "PLAY"
        cur_hand = self._cur_hand()
        opt_move = (
            _basic_strategy(
                cur_hand["cards"], self.dealer[0][0],
                self._can_double(cur_hand), self._can_split(cur_hand), self._can_surrender(cur_hand)
            )
            if self.phase == "PLAY" else "--"
        )
        st_idx, st_name, boss_face, cut_cards, st_kind, boss_quote = self._heat_stage()
        st_col = p[st_kind]

        # Decide card size gracefully by viewport height & width
        if h >= 30 and stage_w >= 68:
            card_mode = "9x7"
            cw, ch_h = 9, 7
        elif h >= 21 and stage_w >= 54:
            card_mode = "7x5"
            cw, ch_h = 7, 5
        else:
            card_mode = "5x3"
            cw, ch_h = 5, 3

        def draw_card(top_r, cx, card, face_down=False, highlight=False, win_glow=False):
            if card_mode == "9x7":
                draw_card_9x7(top_r, cx, card, face_down, highlight, win_glow)
            elif card_mode == "7x5":
                draw_card_7x5(top_r, cx, card, face_down, highlight, win_glow)
            else:
                draw_card_5x3(top_r, cx, card, face_down, highlight, win_glow)

        # Vertical anchors filling the entire stage cleanly from 80x20 to 240x56
        inner_h = h - 4
        d_hdr_r = 3 if h >= 24 else 2
        d_card_r = d_hdr_r + 1
        mid_r = d_card_r + ch_h + max(1, (inner_h - ch_h * 2 - 7) // 3)
        p_card_r = max(mid_r + (4 if h >= 28 else 2), h - (5 if h >= 28 else 4) - ch_h)
        p_hdr_r = p_card_r - 1
        banner_r = h - 2

        # Decorative Monte Carlo Shoe box (top-right inside table)
        if wide and stage_w >= 82 and h >= 24:
            sx = stage_w - 20
            shoe_pct = len(self.shoe) / 312.0
            fill_n = int(round(12 * shoe_pct))
            put_str(3, sx, "╭── 6D SHOE ──╮", p["brass"], p["wood_bg"])
            put_str(4, sx, "│" + "█" * fill_n + "░" * (12 - fill_n) + " │", p["accent2"], p["wood_bg"])
            put_str(5, sx, f"│ {len(self.shoe):3d}/312 L   │", p["text"], p["wood_bg"])
            put_str(6, sx, "╰─────────────╯", p["brass"], p["wood_bg"])

        # Dealer Section (centered on stage)
        d_val_s = f"{_hand_val([self.dealer[0]])} + ?" if hide_hole else f"{_hand_val(self.dealer)}"
        d_title = f"◆ MONTE CARLO DEALER  [{d_val_s}] ◆"
        d_step = (cw + 2) if (len(self.dealer) * (cw + 2) + 8 < stage_w) else max(4, (stage_w - 10 - cw) // max(1, len(self.dealer) - 1))
        d_tot_w = (len(self.dealer) - 1) * d_step + cw
        dx0 = max(4, (stage_w - d_tot_w) // 2)
        put_str(d_hdr_r, max(3, (stage_w - len(d_title)) // 2), d_title, p["gold"] if not hide_hole else p["text"], max_x=stage_w - 2)
        for idx, card in enumerate(self.dealer):
            draw_card(d_card_r, dx0 + idx * d_step, card, face_down=(hide_hole and idx == 1))

        # Center Table Motto, Brass Plaque & 3D Stacked Casino Chips!
        motto = "═══  BLACKJACK PAYS 3 TO 2  ·  DEALER STANDS ON ALL 17  ═══"
        if len(motto) > stage_w - 8:
            motto = "─── BJ PAYS 3:2 · S17 ───"
        put_str(mid_r, max(3, (stage_w - len(motto)) // 2), motto, p["brass"], max_x=stage_w - 2)

        tot_bet = sum(h_o["bet"] for h_o in self.hands)
        if h >= 26 and stage_w >= 68:
            # Left betting circle: Perfect Pairs side bet chips; Center: Main Wager 3D Chip Stack; Right: Coach Plaque
            if self.pp_txt and mid_r + 1 < p_hdr_r:
                put_str(mid_r + 1, max(3, (stage_w - len(self.pp_txt)) // 2), self.pp_txt, p[self.pp_kind], max_x=stage_w - 2)
            chip_top_min = mid_r + 2
            chip_base = min(p_hdr_r - 3, chip_top_min + 2)
            main_cx = max(6, stage_w // 2 - 4)
            draw_chip_stack(chip_base, main_cx, tot_bet, f"BET {tot_bet}")
            if self.side_bet > 0:
                draw_chip_stack(chip_base, max(8, main_cx - 19), self.side_bet, f"PP {self.side_bet}")
            # Basic Strategy Coach Pill
            coach_x = min(stage_w - 24, main_cx + 15)
            if coach_x + 18 < stage_w:
                put_str(chip_top_min, coach_x, "╭─ S17 COACH ──╮", p["brass"], p["felt_dark"])
                put_str(chip_top_min + 1, coach_x, f"│ OPT: {opt_move:<7s} │", p["gold"], p["felt_dark"])
                put_str(chip_top_min + 2, coach_x, "╰──────────────╯", p["brass"], p["felt_dark"])
        else:
            info_s = f"BET {tot_bet} CR · PP {self.side_bet} CR · COACH: {opt_move}"
            if mid_r + 1 < p_hdr_r:
                put_str(mid_r + 1, max(3, (stage_w - len(info_s)) // 2), info_s, p["gold"], max_x=stage_w - 2)

        # Player Hand(s) — supports full Split side-by-side!
        if len(self.hands) == 1:
            h0 = self.hands[0]
            pv, soft = _hand_eval(h0["cards"])
            soft_tag = "SOFT " if (soft and pv < 21) else ""
            res_tag = f"  [{h0['res']}]" if h0["res"] else ""
            p_tag = f"★ YOUR HAND  [{soft_tag}{pv}]  ·  STAKE {h0['bet']} CR{res_tag} ★"
            p_col = p["gold"] if h0["res"] == "BJ 3:2!" else (p["good"] if h0["res"] == "WIN" else (p["bad"] if h0["res"] in ("BUST", "LOSE") else p["good"]))
            put_str(p_hdr_r, max(3, (stage_w - len(p_tag)) // 2), p_tag, p_col, max_x=stage_w - 2)
            p_step = (cw + 2) if (len(h0["cards"]) * (cw + 2) + 8 < stage_w) else max(4, (stage_w - 10 - cw) // max(1, len(h0["cards"]) - 1))
            p_tot_w = (len(h0["cards"]) - 1) * p_step + cw
            px_start = max(4, (stage_w - p_tot_w) // 2)
            win_g = h0["res"] in ("WIN", "BJ 3:2!")
            for idx, card in enumerate(h0["cards"]):
                draw_card(p_card_r, px_start + idx * p_step, card, highlight=(self.phase == "PLAY"), win_glow=win_g)
        else:
            half_w = (stage_w - 6) // 2
            for hi, h_obj in enumerate(self.hands):
                zone_x = 3 + hi * (half_w + 2)
                is_act = self.phase == "PLAY" and hi == self.active_idx
                pv, soft = _hand_eval(h_obj["cards"])
                mark = "▶ " if is_act else "  "
                htxt = f"{mark}HAND {hi + 1} ({pv}) · {h_obj['bet']}CR" + (f" [{h_obj['res']}]" if h_obj["res"] else "")
                put_str(p_hdr_r, zone_x, htxt, p["gold"] if is_act else p["good"], max_x=zone_x + half_w)
                step_s = (cw + 1) if (len(h_obj["cards"]) * (cw + 1) <= half_w) else max(4, (half_w - cw) // max(1, len(h_obj["cards"]) - 1))
                for idx, card in enumerate(h_obj["cards"]):
                    if zone_x + idx * step_s + cw < zone_x + half_w + 2:
                        draw_card(p_card_r, zone_x + idx * step_s, card, highlight=is_act, win_glow=(h_obj["res"] == "WIN"))

        # Stage Action / Result Banner Pill (row h-2 inside stage)
        b_col = p[self.result_kind]
        b_bg = _lerp_rgb(p["felt_dark"], b_col, 0.22 if self.flash_t > 0 else 0.10)
        b_txt = f"  {self.result_txt}  "
        if len(b_txt) > stage_w - 4:
            b_txt = b_txt[: stage_w - 4]
        bx = max(2, (stage_w - len(b_txt)) // 2)
        put_str(banner_r, bx, b_txt, b_col, b_bg, max_x=stage_w - 1)

        # === RIGHT COMMAND HUD & PERSISTENT EVENT LOG ===
        rx = stage_w + 2
        rw = panel_w - 4
        rmax = w - 2

        title_h = "MONTE CARLO LOUNGE" if rw >= 18 else "MONTE CARLO"
        put_str(2, rx, title_h.center(rw)[:rw], p["gold"], _lerp_rgb(p["panel"], p["bg2"], 0.55), max_x=rmax)
        put_str(3, rx, "─" * rw, p["border"], max_x=rmax)

        # Bankroll + Live Delta Flash
        put_str(4, rx, f"BANKROLL : {self.bankroll:6d} CR", p["gold"], max_x=rmax)
        if self.delta_t > 0 and self.delta_val != 0:
            ds = f"{self.delta_val:+d} CR"
            dcol = p["good"] if self.delta_val > 0 else p["bad"]
            if rw >= 24:
                put_str(4, min(rmax - len(ds), rx + 21), ds, dcol, max_x=rmax)
            else:
                put_str(5, rx, f"DELTA    : {ds}", dcol, max_x=rmax)
        put_str(5, rx, f"PEAK     : {self.best:6d} CR", p["text"], max_x=rmax)
        put_str(6, rx, f"WAGER    : {BET_TIERS[self.bet_idx]:4d} CR [1-4]", p["accent"], max_x=rmax)
        pp_s = f"{self.side_bet} CR" if self.side_bet else "OFF"
        put_str(7, rx, f"PAIR+    : {pp_s:<6s}  [5]", p["gold"] if self.side_bet else p["muted"], max_x=rmax)
        put_str(8, rx, f"RECORD   : W{self.wins} L{self.losses} P{self.pushes}", p["muted"], max_x=rmax)

        cur_r = 9
        if h >= 22:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            tc = self._true_count()
            tc_col = p["good"] if tc >= 1.5 else (p["bad"] if tc <= -1.5 else p["accent2"])
            put_str(cur_r, rx, "HI-LO CARD COUNTER", p["accent2"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"RUN {self.running_count:+3d} · TRUE {tc:+4.1f}", tc_col, max_x=rmax)
            cur_r += 1
            edge_s = "+PLAYER EDGE!" if tc >= 1.5 else ("HOUSE EDGE" if tc <= -1.0 else "NEUTRAL SHOE")
            put_str(cur_r, rx, f"SHOE {len(self.shoe):3d}/312 · {edge_s}", tc_col, max_x=rmax)
            cur_r += 1

        if h >= 26:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"PIT BOSS HEAT [{boss_face}]", st_col, max_x=rmax)
            cur_r += 1
            bar_w = max(8, min(rw - 6, 20))
            fill_h = int(round((self.heat / 100.0) * bar_w))
            put_str(cur_r, rx, "█" * fill_h + "░" * (bar_w - fill_h) + f" {int(self.heat):3d}%", st_col, max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"STG {st_idx}: {st_name}", st_col, max_x=rmax)
            cur_r += 1
            if rw >= 24:
                put_str(cur_r, rx, boss_quote[:rw], p["muted"], max_x=rmax)
                cur_r += 1

        if h >= 32:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "PERFECT PAIRS PAYOUT", p["gold"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "Mixed 6:1 · Color 12:1 · Perf 25:1"[:rw], p["muted"], max_x=rmax)
            cur_r += 1

        # Persistent Color-Coded Event Log (fills remaining height cleanly!)
        if cur_r + 2 < h - 2:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "EVENT LOG", p["accent"], max_x=rmax)
            cur_r += 1
            avail_logs = max(1, (h - 2) - cur_r)
            vis_logs = self.log_lines[-min(avail_logs, 10):]
            for li, (ltxt, lkind) in enumerate(vis_logs):
                if cur_r + li < h - 2:
                    put_str(cur_r + li, rx, ("▸ " + ltxt)[:rw], p.get(lkind, p["text"]), max_x=rmax)

        # Top HUD Bar (row 0)
        left_h = f" ◆ MONTE CARLO BLACKJACK 21 · 6D S17 · 3:2 · {self.theme.get('name', 'LOUNGE')} "
        right_h = f" HAND #{self.hand_num} · BANK {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
        put_str(0, 0, left_h, p["gold"], max_x=max(10, w - len(right_h) - 1))
        put_str(0, max(1, w - len(right_h)), right_h, p["accent2"], max_x=w)

        # Bottom Controls Bar (row h-1)
        ctrl = f" {self.CONTROLS} "[:w]
        put_str(h - 1, max(0, (w - len(ctrl)) // 2), ctrl, p["muted"], max_x=w)

        # === [?] HELP & SYMBOL LEGEND MODAL OVERLAY ===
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
                ("MONTE CARLO BLACKJACK 21 — RULES & LEGEND", p["gold"]),
                ("─" * (mw - 4), p["border"]),
                ("GOAL: Beat Dealer <= 21. Natural BJ pays 3:2. Dealer S17.", p["text"]),
                ("PLAY CONTROLS:", p["accent"]),
                ("  [Space / Enter / ↑]  HIT (draw card) / DEAL next hand", p["text"]),
                ("  [↓]                  STAND (lock hand, dealer draws)", p["text"]),
                ("  [→]                  DOUBLE DOWN (2x stake, 1 card)", p["text"]),
                ("  [←]                  SPLIT matching-value pair", p["text"]),
                ("  [c / x]              LATE SURRENDER (refund 50% stake)", p["text"]),
                ("  [1-4]                Select Wager (50 / 100 / 250 / 500 CR)", p["text"]),
                ("  [5]                  Cycle Perfect Pairs Side Bet (0/25/50)", p["text"]),
                ("  [r]                  Instant Clean Reset   [t] Theme", p["text"]),
                ("SYMBOLS & METRICS:", p["accent2"]),
                ("  ♠ ♥ ♦ ♣   Playing card suits   ·  ╭═◈═╮ 3D Chip stacks", p["text"]),
                ("  RC / TC   Hi-Lo Running & True Count (+TC favors player!)", p["good"]),
                ("  HEAT %    Pit Boss suspicion: high bet at +TC raises Heat", p["warn"]),
                ("  PP SIDE   Mixed 6:1 · Colored 12:1 · Perfect Suited 25:1", p["gold"]),
                ("Press [?] or [Space] or [Esc] to close this legend", p["muted"]),
            ]
            for idx, (hl, hcol) in enumerate(help_lines):
                rr = my0 + 1 + idx
                if rr < my0 + mh - 1:
                    put_str(rr, mx0 + 2, hl[: mw - 4], hcol, mbg, max_x=mx0 + mw - 2)

        # Fast RLE TrueColor ANSI encoding
        if not use_color:
            return ["".join(row) for row in ch_grid]

        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()
        rows = []
        for r in range(h):
            cr = ch_grid[r]
            fr = fg_grid[r]
            br = bg_grid[r]
            out = []
            append = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = fr[c]
                bg = br[c]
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
                    cur_fg = fg
                    cur_bg = bg
                    run_start = c
            if w > run_start:
                append("".join(cr[run_start:w]))
            append("\x1b[0m")
            rows.append("".join(out))
        return rows
