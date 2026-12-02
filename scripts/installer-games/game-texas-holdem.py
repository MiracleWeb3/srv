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
CAT_NAMES = [
    "HIGH CARD",
    "ONE PAIR",
    "TWO PAIR",
    "THREE OF A KIND",
    "STRAIGHT",
    "FLUSH",
    "FULL HOUSE",
    "FOUR OF A KIND",
    "STRAIGHT FLUSH",
    "ROYAL FLUSH",
]
RAISE_MODES = ["MIN 2BB", "1/2 POT", "FULL POT", "ALL-IN"]

DEFAULT_THEME = {
    "key": "vegas-final",
    "name": "VEGAS FINAL TABLE",
    "bg": (7, 16, 13),
    "bg2": (12, 30, 22),
    "panel": (15, 22, 20),
    "border": (110, 92, 56),
    "text": (244, 240, 228),
    "muted": (142, 168, 152),
    "accent": (242, 198, 92),
    "accent2": (106, 218, 242),
    "good": (98, 236, 154),
    "warn": (248, 194, 78),
    "bad": (240, 82, 98),
    "gold": (254, 220, 108),
}

CHIP_STYLES = [
    (500, (158, 76, 216), (250, 216, 112), "500"),
    (100, (34, 38, 48), (246, 206, 98), "100"),
    (25, (42, 168, 104), (242, 246, 236), " 25"),
    (10, (48, 126, 218), (240, 244, 250), " 10"),
    (5, (206, 52, 68), (248, 242, 234), "  5"),
]


def _eval_5(cards):
    vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
    suits = [s for _, s in cards]
    is_flush = len(set(suits)) == 1
    uniq = sorted(set(vals), reverse=True)
    is_straight = False
    st_high = 0
    if len(uniq) == 5:
        if uniq[0] - uniq[4] == 4:
            is_straight = True
            st_high = uniq[0]
        elif uniq == [14, 5, 4, 3, 2]:
            is_straight = True
            st_high = 5

    if is_straight and is_flush:
        return (9 if st_high == 14 else 8, (st_high,))

    counts = {}
    for v in vals:
        counts[v] = counts.get(v, 0) + 1
    groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)

    if groups[0][0] == 4:
        return (7, (groups[0][1], groups[1][1]))
    if groups[0][0] == 3 and groups[1][0] == 2:
        return (6, (groups[0][1], groups[1][1]))
    if is_flush:
        return (5, tuple(vals))
    if is_straight:
        return (4, (st_high,))
    if groups[0][0] == 3:
        kickers = tuple(v for _, v in groups[1:])
        return (3, (groups[0][1],) + kickers)
    if groups[0][0] == 2 and groups[1][0] == 2:
        return (2, (groups[0][1], groups[1][1], groups[2][1]))
    if groups[0][0] == 2:
        kickers = tuple(v for _, v in groups[1:])
        return (1, (groups[0][1],) + kickers)
    return (0, tuple(vals))


def _eval_hand(cards):
    if len(cards) < 5:
        vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
        counts = {}
        for v in vals:
            counts[v] = counts.get(v, 0) + 1
        groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)
        if groups and groups[0][0] == 4:
            return (7, tuple(v for _, v in groups))
        if len(groups) >= 2 and groups[0][0] == 3 and groups[1][0] == 2:
            return (6, (groups[0][1], groups[1][1]))
        if groups and groups[0][0] == 3:
            return (3, tuple(v for _, v in groups))
        if len(groups) >= 2 and groups[0][0] == 2 and groups[1][0] == 2:
            return (2, tuple(v for _, v in groups))
        if groups and groups[0][0] == 2:
            return (1, tuple(v for _, v in groups))
        return (0, tuple(vals))
    best = (-1, ())
    for comb in itertools.combinations(cards, 5):
        sc = _eval_5(comb)
        if sc > best:
            best = sc
    return best


def _best_five_set(cards):
    if len(cards) < 5:
        return set()
    best = (-1, ())
    best_comb = ()
    for comb in itertools.combinations(cards, 5):
        sc = _eval_5(comb)
        if sc > best:
            best = sc
            best_comb = comb
    return set(best_comb)


def _preflop_strength(hole):
    v1, v2 = sorted((RANK_VAL[hole[0][0]], RANK_VAL[hole[1][0]]), reverse=True)
    suited = hole[0][1] == hole[1][1]
    if v1 == v2:
        return min(0.95, 0.52 + (v1 - 2) * 0.036)
    score = (v1 + v2) / 28.0
    if suited:
        score += 0.08
    gap = v1 - v2
    if gap == 1:
        score += 0.05
    elif gap == 2:
        score += 0.025
    elif gap >= 5:
        score -= 0.07
    if v1 == 14:
        score += 0.11
    elif v1 == 13:
        score += 0.05
    return max(0.12, min(0.86, score))


def _estimate_equity(hole, board, trials=48):
    """Fast Monte-Carlo equity estimate against random opponent hand."""
    if not hole:
        return 50
    if not board:
        return int(round(_preflop_strength(hole) * 100))
    known = set(hole) | set(board)
    rem = [(r, s) for r in RANKS for s in SUITS if (r, s) not in known]
    need = 5 - len(board)
    wins = 0.0
    for _ in range(trials):
        draw = random.sample(rem, 2 + need)
        opp = draw[:2]
        full_b = board + draw[2:]
        ps = _eval_hand(hole + full_b)
        os_ = _eval_hand(opp + full_b)
        if ps > os_:
            wins += 1.0
        elif ps == os_:
            wins += 0.5
    return int(round(100.0 * wins / trials))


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


def _decompose_chips(amount, max_stacks=3):
    rem = max(0, int(amount))
    stacks = []
    for val, col, stripe, lbl in CHIP_STYLES:
        if rem >= val:
            raw = rem // val
            rem -= raw * val
            stacks.append((col, stripe, lbl, min(5, max(2, raw))))
            if len(stacks) >= max_stacks:
                break
    if not stacks:
        stacks.append(((64, 78, 72), (140, 165, 152), "  0", 1))
    return stacks


class Game:
    V2_KEYS = True
    TITLE = "VEGAS FINAL TABLE NLH"
    CONTROLS = "[Space/Enter] Call/Check · [↑] Bet/Raise · [←→] Размер · [↓/c] Fold · [1-5] Быстро · [r] Рестарт · [?] Легенда"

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
        self.ai_stack = 1000
        self.sb = 10
        self.bb = 20
        self.raise_idx = 1  # default 1/2 POT
        self.shark_busts = 0
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.flash_kind = "good"

        self.deck = []
        self.player = []
        self.ai = []
        self.board = []
        self.pot = 0
        self.p_street = 0
        self.a_street = 0
        self.player_btn = False
        self.street = "PREFLOP"
        self.turn = "player"
        self.ai_act_txt = "WAITING"
        self.ai_mood = "COOL"     # COOL | THINK | BLUFF | VALUE | SMIRK | TILT | FOLD
        self.ai_tell = "Adjusts dark shades, studies your stack."
        self.banner = ""
        self.banner_kind = "accent2"
        self.acted_this_street = 0
        self.win_cards = set()
        self.cached_eq = 50

        self.hands_played = 0
        self.p_folds = 0
        self.p_raises = 0
        self.p_calls = 0

        self.ai_think_t = 0.0
        self.runout_t = 0.0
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

        felt_tint = (10, 56, 36)
        wood_tint = (58, 30, 18)
        felt_dark = _lerp_rgb(bg, felt_tint, 0.25)
        felt_mid = _lerp_rgb(bg2, felt_tint, 0.30)
        felt_lit = _lerp_rgb(_lerp_rgb(bg2, panel, 0.50), (18, 80, 50), 0.32)
        felt_spot = _lerp_rgb(felt_lit, gold, 0.07)
        rail_bg = _lerp_rgb(bg, wood_tint, 0.45)
        rail_hi = _lerp_rgb(border, (162, 108, 52), 0.45)
        brass = _lerp_rgb(gold, accent, 0.45)
        return {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "felt_dark": felt_dark, "felt_mid": felt_mid, "felt_lit": felt_lit,
            "felt_spot": felt_spot, "rail_bg": rail_bg, "rail_hi": rail_hi, "brass": brass,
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
        panel_w = max(32, min(64, int(w * 0.28))) if wide else (24 if w >= 76 else 20)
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

        # High-Roller Vegas Stadium Oval Table (true WSOP capsule: flat wide top/bottom + curved ends!)
        cx = stage_w * 0.50
        cy = 1.0 + (h - 2) * 0.475
        flat_half = max(4.0, stage_w * 0.28)
        end_rx_out = max(8.0, stage_w * 0.485 - flat_half)
        ry_out = max(7.0, (h - 2) * 0.445)
        end_rx_in = max(6.0, end_rx_out - (2.6 if wide else 1.5))
        ry_in = max(5.5, ry_out - (1.6 if h >= 26 else 1.0))

        for r in range(1, h - 1):
            dy_out = (r - cy) / ry_out
            dy_in = (r - cy) / ry_in
            dy_out2 = dy_out * dy_out
            dy_in2 = dy_in * dy_in
            for c in range(stage_w):
                ax = abs(c - cx)
                ex_out = max(0.0, ax - flat_half) / end_rx_out
                ex_in = max(0.0, ax - flat_half) / end_rx_in
                d_out = ex_out * ex_out + dy_out2
                d_in = ex_in * ex_in + dy_in2

                if d_in <= 1.0:
                    # 3 quantized emerald felt spotlight bands (blazing fast RLE)
                    e_spot = ((c - cx) / max(1.0, stage_w * 0.42)) ** 2 + dy_in2
                    if e_spot < 0.34:
                        bg_bg[r][c] = p["felt_spot"]
                    elif e_spot < 0.72:
                        bg_bg[r][c] = p["felt_lit"]
                    else:
                        bg_bg[r][c] = p["felt_mid"]
                elif d_out <= 1.0:
                    bg_bg[r][c] = p["rail_bg"]
                    if d_in <= 1.06:
                        if ax <= flat_half + 1.0:
                            bg_ch[r][c] = "═"
                        else:
                            top_half = r < cy
                            bg_ch[r][c] = ("╲" if (c > cx) else "╱") if top_half else ("╱" if (c > cx) else "╲")
                        bg_fg[r][c] = p["brass"]
                    elif d_out >= 0.94:
                        bg_ch[r][c] = "─" if ax <= flat_half + 1.0 else "·"
                        bg_fg[r][c] = p["rail_hi"]
                else:
                    bg_bg[r][c] = p["bg"]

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

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.58)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl, ttl, rgb0, rgb1,
            ])

    def _reset_session(self, announce=True):
        self.bankroll = 1000
        self.ai_stack = 1000
        self.shark_busts = 0
        self.hands_played = 0
        self.p_folds = 0
        self.p_raises = 0
        self.p_calls = 0
        self.raise_idx = 1
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.particles = []
        self.log_lines = []
        self.player_btn = False  # toggles to True on first _new_hand so player acts first!
        self._log("Vegas High-Roller HU NLH · Blinds 10/20", "gold")
        if announce:
            self._log("Table reset · Both stacks 1000 CR", "accent2")
        self._new_hand()
        self.score = float(self.bankroll + self.p_street)
        self.best = max(self.best, 1000)

    def _new_hand(self):
        if self.bankroll < self.bb:
            self.bankroll = 1000
            self._note_delta(1000)
            self._log("PLAYER REBUY +1000 CR", "gold")
        if self.ai_stack < self.bb:
            self.ai_stack = 1000
            self.shark_busts += 1
            self._log(f"SHARK BUSTED (#{self.shark_busts})! Rebuys 1000", "good")

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.player = [self.deck.pop(), self.deck.pop()]
        self.ai = [self.deck.pop(), self.deck.pop()]
        self.board = []
        self.win_cards = set()
        self.pot = 0
        self.p_street = 0
        self.a_street = 0
        self.player_btn = not self.player_btn
        self.street = "PREFLOP"
        self.acted_this_street = 0
        self.hands_played += 1

        if self.player_btn:
            psb = min(self.sb, self.bankroll)
            abb = min(self.bb, self.ai_stack)
            self.bankroll -= psb
            self.ai_stack -= abb
            self.p_street = psb
            self.a_street = abb
            self.pot = psb + abb
            self.turn = "player"
            self.ai_act_txt = f"BB {abb}"
            self.ai_mood = "COOL"
            self.ai_tell = "Riffles black chips calmly."
            self._log(f"H#{self.hands_played} · YOU [D] SB {psb} vs SHARK BB {abb}", "accent2")
        else:
            asb = min(self.sb, self.ai_stack)
            pbb = min(self.bb, self.bankroll)
            self.ai_stack -= asb
            self.bankroll -= pbb
            self.a_street = asb
            self.p_street = pbb
            self.pot = asb + pbb
            self.turn = "ai"
            self.ai_think_t = 0.40
            self.ai_act_txt = f"SB {asb}"
            self.ai_mood = "THINK"
            self.ai_tell = "Peels hole cards slowly..."
            self._log(f"H#{self.hands_played} · SHARK [D] SB {asb} vs YOU BB {pbb}", "accent2")

        self.cached_eq = _estimate_equity(self.player, self.board)
        self._refresh_prompt()

    def _to_call(self):
        return max(0, self.a_street - self.p_street)

    def _compute_raise_total(self, mode_idx):
        tc = self._to_call()
        if mode_idx == 3:  # ALL-IN
            extra = self.bankroll
        elif mode_idx == 0:  # MIN 2BB
            extra = min(self.bankroll, tc + self.bb * 2)
        elif mode_idx == 1:  # 1/2 POT
            extra = min(self.bankroll, tc + max(self.bb * 2, self.pot // 2))
        else:  # FULL POT
            extra = min(self.bankroll, tc + max(self.bb * 2, self.pot))
        return min(extra, tc + self.ai_stack)

    def _refresh_prompt(self):
        if self.street in ("DONE", "RUNOUT"):
            return
        if self.turn == "ai":
            self.banner = "VIKTOR 'THE SHARK' IS READING YOUR RANGE..."
            self.banner_kind = "warn"
            return
        tc = self._to_call()
        rmode = RAISE_MODES[self.raise_idx]
        ramt = self._compute_raise_total(self.raise_idx)
        r_lbl = f"ALL-IN {ramt}" if (self.raise_idx == 3 or ramt >= self.bankroll) else f"{rmode} ({ramt})"
        if tc > 0:
            self.banner = f"[Space] CALL {tc}  ·  [↑] RAISE {r_lbl}  ·  [←→] SIZE  ·  [↓/c] FOLD"
        else:
            self.banner = f"[Space] CHECK  ·  [↑] BET {r_lbl}  ·  [←→] SIZE  ·  [↓/c] FOLD"
        self.banner_kind = "accent2"

    def _advance_street(self):
        self.p_street = 0
        self.a_street = 0
        self.acted_this_street = 0
        if self.bankroll == 0 or self.ai_stack == 0:
            if len(self.board) < 5:
                self.street = "RUNOUT"
                self.turn = "runout"
                self.runout_t = 0.42
                self.ai_mood = "TILT"
                self.ai_tell = "All-in locked! Eyes glued to the burn card!"
                self.banner = "★ ALL-IN SHOWDOWN! RUNNING OUT BOARD · [Space] SNAP ★"
                self.banner_kind = "gold"
                self._log("ALL-IN! Running out remaining streets", "gold")
                return
            self._showdown()
            return

        if self.street == "PREFLOP":
            self.board.extend([self.deck.pop(), self.deck.pop(), self.deck.pop()])
            self.street = "FLOP"
            b_s = " ".join(f"{r}{s}" for r, s in self.board)
            self._log(f"FLOP: {b_s}", "accent")
        elif self.street == "FLOP":
            c = self.deck.pop()
            self.board.append(c)
            self.street = "TURN"
            self._log(f"TURN: {c[0]}{c[1]}", "accent")
        elif self.street == "TURN":
            c = self.deck.pop()
            self.board.append(c)
            self.street = "RIVER"
            self._log(f"RIVER: {c[0]}{c[1]}", "accent")
        else:
            self._showdown()
            return

        self.cached_eq = _estimate_equity(self.player, self.board)
        if self.player_btn:
            self.turn = "ai"
            self.ai_think_t = 0.44
            self.ai_act_txt = "THINKING"
            self.ai_mood = "THINK"
            self.ai_tell = "Scans the board texture, taps brass lighter..."
        else:
            self.turn = "player"
            self.ai_act_txt = "WAITING"
            self.ai_mood = "COOL"
            self.ai_tell = "Leans back quietly — action is on you."
        self._refresh_prompt()

    def _showdown(self):
        self.street = "DONE"
        self.turn = "done"
        ps = _eval_hand(self.player + self.board)
        as_ = _eval_hand(self.ai + self.board)
        p_name = CAT_NAMES[ps[0]]
        a_name = CAT_NAMES[as_[0]]

        if ps > as_:
            self.bankroll += self.pot
            self._note_delta(self.pot)
            self.win_cards = _best_five_set(self.player + self.board)
            big = ps[0] >= 4 or self.pot >= 400
            self.border_flash = 0.34 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.flash_t = 0.50 if big else 0.35
            self.flash_kind = "gold" if big else "good"
            self.banner = f"★ YOU WIN +{self.pot} CR ({p_name} > {a_name}) · [Space/Enter] NEXT ★"
            self.banner_kind = "gold" if big else "good"
            self.ai_act_txt = a_name
            self.ai_mood = "TILT"
            self.ai_tell = "Mucks cards hard: 'Nice hand. Run it back.'"
            self._log(f"WIN +{self.pot} CR ({p_name} > {a_name})", "gold" if big else "good")
            self._sparks(self.w * 0.36, self.h * 0.52, 22 if big else 14, self._pal["gold"], self._pal["good"])
            self.sfx.play("win" if big else "coin")
        elif as_ > ps:
            self.ai_stack += self.pot
            self.win_cards = _best_five_set(self.ai + self.board)
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.flash_t = 0.40
            self.flash_kind = "bad"
            self.banner = f"SHARK WINS POT {self.pot} CR ({a_name} > {p_name}) · [Space/Enter] NEXT"
            self.banner_kind = "bad"
            self.ai_act_txt = a_name
            self.ai_mood = "SMIRK"
            self.ai_tell = "Sweeps the chip pyramid with a cold shark grin."
            self._log(f"LOST pot {self.pot} ({a_name} > {p_name})", "bad")
            self._sparks(self.w * 0.36, self.h * 0.25, 14, self._pal["warn"], self._pal["bad"])
            self.sfx.play("crash")
        else:
            half = self.pot // 2
            got = half + (self.pot % 2)
            self.bankroll += got
            self.ai_stack += half
            self._note_delta(got)
            self.win_cards = _best_five_set(self.player + self.board)
            self.banner = f"SPLIT POT ({p_name}) · +{got} CR · [Space/Enter] NEXT"
            self.banner_kind = "accent2"
            self.ai_act_txt = a_name
            self.ai_mood = "COOL"
            self.ai_tell = "Nods once: 'Chopped pot. Fair enough.'"
            self._log(f"SPLIT POT +{got} CR ({p_name})", "accent2")
            self.sfx.play("select")

        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)

    def _end_by_fold(self, folder):
        self.street = "DONE"
        self.turn = "done"
        if folder == "ai":
            self.bankroll += self.pot
            self._note_delta(self.pot)
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.flash_t = 0.35
            self.flash_kind = "good"
            self.ai_act_txt = "FOLDED"
            self.ai_mood = "FOLD"
            self.ai_tell = "Slides cards face-down: 'Too rich for my blood.'"
            self.banner = f"SHARK FOLDS! YOU TAKE +{self.pot} CR · [Space/Enter] NEXT HAND"
            self.banner_kind = "good"
            self._log(f"SHARK FOLDS · You collect +{self.pot} CR", "good")
            self._sparks(self.w * 0.36, self.h * 0.50, 14, self._pal["good"], self._pal["accent2"])
            self.sfx.play("coin")
        else:
            self.ai_stack += self.pot
            self.ai_act_txt = "COLLECTS"
            self.ai_mood = "SMIRK"
            self.ai_tell = "Tosses cards in muck with a knowing chuckle."
            self.banner = "YOU FOLDED · SHARK COLLECTS POT · [Space/Enter] NEXT HAND"
            self.banner_kind = "warn"
            self._log(f"YOU FOLDED · Pot {self.pot} CR to Shark", "warn")
            self.sfx.play("deflect")
        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)

    def _player_act(self, move, mode_override=None):
        if self.street in ("DONE", "RUNOUT") or self.turn != "player":
            return
        tc = self._to_call()
        if move == "fold":
            self.p_folds += 1
            self._end_by_fold("player")
            return

        if move == "call":
            pay = min(tc, self.bankroll)
            self.bankroll -= pay
            self.p_street += pay
            self.pot += pay
            if tc > 0:
                self.p_calls += 1
                self._note_delta(-pay)
                self._log(f"YOU CALL {pay} CR (pot {self.pot})", "text")
            else:
                self._log("YOU CHECK", "muted")
            self.acted_this_street += 1
            self.sfx.play("select")
            if self.acted_this_street >= 2 or (tc > 0 and (self.bankroll == 0 or self.ai_stack == 0)):
                self._advance_street()
            else:
                self.turn = "ai"
                self.ai_think_t = 0.42
                self.ai_mood = "THINK"
                self._refresh_prompt()
            return

        if move in ("raise", "allin"):
            midx = 3 if move == "allin" else (self.raise_idx if mode_override is None else mode_override)
            pay = self._compute_raise_total(midx)
            if pay <= tc:
                self._player_act("call")
                return
            self.bankroll -= pay
            self.p_street += pay
            self.pot += pay
            self._note_delta(-pay)
            self.p_raises += 1
            self.acted_this_street = 1
            is_allin = (self.bankroll == 0 or midx == 3)
            self._log(f"YOU ALL-IN {pay} CR!" if is_allin else f"YOU RAISE +{pay - tc} CR (pot {self.pot})", "gold" if is_allin else "accent")
            self.sfx.play("boost" if is_allin else "jump")
            self.turn = "ai"
            self.ai_think_t = 0.48
            self.ai_mood = "THINK"
            self.ai_tell = "Stiffens slightly at your aggression..." if is_allin else "Measures the pot odds carefully..."
            self._refresh_prompt()

    def _ai_strength(self):
        if not self.board:
            return _preflop_strength(self.ai)
        sc = _eval_hand(self.ai + self.board)
        cat = sc[0]
        base = {
            0: 0.24 + (sc[1][0] - 2) * 0.014 if sc[1] else 0.25,
            1: 0.46 + (sc[1][0] - 2) * 0.018,
            2: 0.72, 3: 0.80, 4: 0.86, 5: 0.89, 6: 0.94, 7: 0.98, 8: 0.99, 9: 1.00,
        }[cat]
        if len(self.board) < 5 and cat < 4:
            all_c = self.ai + self.board
            suit_cnt = {}
            for _, s in all_c:
                suit_cnt[s] = suit_cnt.get(s, 0) + 1
            if max(suit_cnt.values()) == 4:
                base += 0.14
        return min(0.99, base)

    def _ai_step(self):
        if self.street in ("DONE", "RUNOUT") or self.turn != "ai":
            return
        tc = max(0, self.p_street - self.a_street)
        strength = self._ai_strength()
        fold_rate = self.p_folds / max(3, self.hands_played)
        bluff_prob = 0.28 if fold_rate > 0.48 else 0.14
        is_bluff = random.random() < bluff_prob
        pot_odds = tc / max(1, self.pot + tc)

        if tc > 0:
            if strength < pot_odds + 0.14 and not (is_bluff and tc <= self.pot * 0.6):
                self._end_by_fold("ai")
                return
            if (strength > 0.78 or (is_bluff and strength > 0.42)) and self.ai_stack > tc + self.bb and self.acted_this_street < 2 and self.bankroll > 0:
                raise_amt = min(self.ai_stack, tc + max(self.bb * 2, int(self.pot * 0.6)), tc + self.bankroll)
                if raise_amt > tc:
                    self.ai_stack -= raise_amt
                    self.a_street += raise_amt
                    self.pot += raise_amt
                    self.acted_this_street = 1
                    self.ai_act_txt = f"RAISE +{raise_amt - tc}"
                    self.ai_mood = "BLUFF" if (is_bluff and strength < 0.62) else "VALUE"
                    self.ai_tell = "Shoves chips fast — slight pulse at temple!" if self.ai_mood == "BLUFF" else "Calmly slides a tall stack forward."
                    self._log(f"SHARK RAISES +{raise_amt - tc} CR!", "warn")
                    self.sfx.play("jump")
                    self.turn = "player"
                    self._refresh_prompt()
                    return
            pay = min(tc, self.ai_stack)
            self.ai_stack -= pay
            self.a_street += pay
            self.pot += pay
            self.ai_act_txt = f"CALL {pay}"
            self.ai_mood = "COOL"
            self.ai_tell = "Matches your chips with a stone poker face."
            self._log(f"SHARK CALLS {pay} CR", "muted")
            self.sfx.play("select")
            self.acted_this_street += 1
            self._advance_street()
        else:
            if (strength > 0.62 or is_bluff) and self.ai_stack >= self.bb and self.bankroll > 0:
                bet = min(self.ai_stack, self.bankroll, max(self.bb, int(self.pot * random.choice([0.5, 0.75]))))
                self.ai_stack -= bet
                self.a_street += bet
                self.pot += bet
                self.acted_this_street = 1
                self.ai_act_txt = f"BET {bet}"
                self.ai_mood = "BLUFF" if (is_bluff and strength <= 0.62) else "VALUE"
                self.ai_tell = "Drops a sharp bet — blinks twice quickly." if self.ai_mood == "BLUFF" else "Leans in, steady eyes locked on the pot."
                self._log(f"SHARK BETS {bet} CR", "warn")
                self.sfx.play("jump")
                self.turn = "player"
                self._refresh_prompt()
            else:
                self.ai_act_txt = "CHECK"
                self.ai_mood = "COOL"
                self.ai_tell = "Taps emerald felt twice — check."
                self._log("SHARK CHECKS", "muted")
                self.sfx.play("select")
                self.acted_this_street += 1
                if self.acted_this_street >= 2:
                    self._advance_street()
                else:
                    self.turn = "player"
                    self._refresh_prompt()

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

        if self.street == "RUNOUT":
            if action in ("space", "enter", "action"):
                while len(self.board) < 5:
                    self.board.append(self.deck.pop())
                self._showdown()
            return

        if self.street == "DONE":
            if action in ("space", "enter", "action"):
                self._new_hand()
                self.sfx.play("select")
            return

        if self.turn != "player":
            return

        if action == "left":
            self.raise_idx = (self.raise_idx - 1) % len(RAISE_MODES)
            self._refresh_prompt()
            self.sfx.play("select")
        elif action == "right":
            self.raise_idx = (self.raise_idx + 1) % len(RAISE_MODES)
            self._refresh_prompt()
            self.sfx.play("select")
        elif action in ("space", "enter", "action", "1"):
            self._player_act("call")
        elif action in ("up", "jump"):
            self._player_act("raise")
        elif action == "2":
            self.raise_idx = 1
            self._player_act("raise", mode_override=1)
        elif action == "3":
            self.raise_idx = 2
            self._player_act("raise", mode_override=2)
        elif action == "4":
            self.raise_idx = 3
            self._player_act("allin")
        elif action in ("down", "slow", "5"):
            self._player_act("fold")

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

        if self.street == "RUNOUT":
            self.runout_t -= dt
            if self.runout_t <= 0:
                if len(self.board) == 0:
                    self.board.extend([self.deck.pop(), self.deck.pop(), self.deck.pop()])
                    self.runout_t = 0.45
                elif len(self.board) < 5:
                    self.board.append(self.deck.pop())
                    self.runout_t = 0.45
                else:
                    self._showdown()
                    return
                self.cached_eq = _estimate_equity(self.player, self.board)
                self.sfx.play("select")
            return

        if self.turn == "ai" and self.street not in ("DONE", "RUNOUT"):
            self.ai_think_t -= dt
            if self.ai_think_t <= 0:
                self._ai_step()

    def _shark_avatar_lines(self):
        glint = "✦" if int(self.t * 2.5) % 4 == 0 else "■"
        m = self.ai_mood
        if m == "SMIRK":
            return ("  ╭─────╮  ", f" ╱ ▓{glint}─{glint}▓ ╲ ", " │  ╰═╯  │ ", " ╲ ╭───╮ ╱ ")
        if m == "BLUFF":
            return ("  ╭─────╮  ", " ╱ ▓■─■▓ ╲'", " │  ───  │ ", " ╲ ╭───╮ ╱ ")
        if m == "VALUE":
            return ("  ╭─────╮  ", f" ╱ ▀{glint}─{glint}▀ ╲ ", " │  ─═─  │ ", " ╲ ╭───╮ ╱ ")
        if m == "TILT":
            return ("  ╭─────╮  ", " ╱ ╲■─■╱ ╲ ", " │  ╭─╮  │ ", " ╲ ╭───╮ ╱ ")
        if m == "FOLD":
            return ("  ╭─────╮  ", " ╱ ── ── ╲ ", " │   ─   │ ", " ╲ ╭───╮ ╱ ")
        return ("  ╭─────╮  ", f" ╱ ▓{glint}─{glint}▓ ╲ ", " │  ───  │ ", " ╲ ╭───╮ ╱ ")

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
            for rr in range(top_r + 1, min(h - 1, top_r + ch_h + 1)):
                sc = cx + cw
                if 0 <= sc < stage_w:
                    bg_grid[rr][sc] = _scale_rgb(bg_grid[rr][sc], 0.48)
            sr = top_r + ch_h
            if 0 <= sr < h - 1:
                for cc in range(max(0, cx + 1), min(stage_w, cx + cw + 1)):
                    bg_grid[sr][cc] = _scale_rgb(bg_grid[sr][cc], 0.48)

        # Card scaling: HUGE 9x7 on large/medium screens, 7x5 on compact, 5x3 on tiny 80x20
        if h >= 32 and stage_w >= 64:
            cmode, cw, ch_h = "9x7", 9, 7
        elif h >= 22 and stage_w >= 50:
            cmode, cw, ch_h = "7x5", 7, 5
        else:
            cmode, cw, ch_h = "5x3", 5, 3

        def draw_card(top_r, cx, card, face_down=False, glow=False):
            if cx < 1 or cx + cw >= stage_w or top_r < 2 or top_r + ch_h > h - 2:
                return
            if cmode != "5x3":
                draw_shadow(top_r, cx, cw, ch_h)
            if face_down:
                card_bg = (22, 34, 68)
                bdr = (104, 152, 224)
                pat_fg = (92, 144, 218)
                crest_fg = (232, 198, 108)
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

            rk, su = card
            ink = (206, 28, 52) if su in ("♥", "♦") else (18, 24, 42)
            court_gold = (176, 122, 24)
            card_bg = (255, 248, 202) if glow else (246, 242, 232)
            bdr = p["gold"] if glow else (164, 158, 144)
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

        def draw_slot(top_r, cx, label):
            if cx < 1 or cx + cw >= stage_w or top_r < 2 or top_r + ch_h > h - 2:
                return
            slot_bg = p["felt_dark"]
            slot_fg = _lerp_rgb(p["felt_lit"], p["brass"], 0.45)
            iw = cw - 2
            put_str(top_r, cx, "╭" + "─" * iw + "╮", slot_fg, slot_bg)
            for rr in range(1, ch_h - 1):
                mid = label.center(iw)[:iw] if rr == ch_h // 2 else ("·" * iw if rr % 2 == 1 else " " * iw)
                put_str(top_r + rr, cx, "│" + mid + "│", slot_fg, slot_bg)
            put_str(top_r + ch_h - 1, cx, "╰" + "─" * iw + "╯", slot_fg, slot_bg)

        def draw_pot_pyramid(base_r, cx_mid):
            stacks = _decompose_chips(self.pot, max_stacks=3)
            tot_w = len(stacks) * 6 + (len(stacks) - 1)
            sx0 = max(4, cx_mid - tot_w // 2)
            for si, (col, stripe, lbl, cnt) in enumerate(stacks):
                sx = sx0 + si * 7
                if sx + 5 >= stage_w:
                    break
                c_vis = min(3 if h < 34 else 4, cnt)
                top = max(3, base_r - c_vis)
                put_str(top, sx, "╭═◈═╮", stripe, col)
                put_str(top + 1, sx, f"│{lbl}│", stripe, col)
                for k in range(c_vis - 1):
                    rr = top + 2 + k
                    if rr < h - 2:
                        put_str(rr, sx, "╰═╤═╯", stripe, _scale_rgb(col, 0.82))

        # Sparks behind cards
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            ix, iy = int(round(px)), int(round(py))
            if 2 <= ix < stage_w - 2 and 2 <= iy < h - 2:
                put(iy, ix, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        tc = self._to_call()
        odds_pct = int(round((tc / max(1, self.pot + tc)) * 100)) if tc > 0 else 0
        reveal_ai = (self.street in ("DONE", "RUNOUT")) and self.ai_act_txt not in ("FOLDED", "COLLECTS")
        p_eval = _eval_hand(self.player + self.board)
        p_rank_str = CAT_NAMES[p_eval[0]]
        fold_pct = int(round(100 * self.p_folds / max(1, self.hands_played)))
        shark_mode = "BLUFF+" if fold_pct >= 45 else ("VALUE+" if self.p_calls > self.p_folds + 2 else "BALANCED")

        # Dynamic vertical anchors cleanly inside the WSOP stadium rail (20..56+)
        ai_r = 4 if h >= 28 else (3 if h >= 22 else 2)
        if h >= 34:
            pot_r = ai_r + ch_h + 2
            board_r = max(pot_r + 3, (h - ch_h) // 2 + 1)
            you_r = max(board_r + ch_h + 2, h - 6 - ch_h)
        elif h >= 24:
            board_r = max(ai_r + ch_h + 2, (h - ch_h) // 2)
            pot_r = board_r - 2
            you_r = min(h - 4 - ch_h, board_r + ch_h + 2)
        else:
            board_r = ai_r + ch_h + 1
            pot_r = board_r - 1
            you_r = min(h - 3 - ch_h, board_r + ch_h + 1)

        gap = 2 if stage_w >= 64 else 1

        # === TOP ZONE: AI SHARK AVATAR + HOLE CARDS ===
        ai_cards_w = 2 * cw + gap
        ax0 = max(18, (stage_w - ai_cards_w) // 2)
        # Shark portrait left of AI cards when wide enough
        if stage_w >= 68 and h >= 22:
            av_x = max(5, ax0 - 20)
            av_lines = self._shark_avatar_lines()
            av_col = p["bad"] if self.ai_mood in ("SMIRK", "TILT") else (p["warn"] if self.ai_mood == "BLUFF" else p["accent"])
            put_str(ai_r, av_x, "╭─ VIKTOR ──╮", av_col, p["felt_dark"])
            for idx, al in enumerate(av_lines):
                if ai_r + 1 + idx < board_r - 1:
                    put_str(ai_r + 1 + idx, av_x, "│" + al + "│", av_col, p["felt_dark"])
            if ai_r + 5 < board_r:
                put_str(ai_r + 5, av_x, "╰───────────╯", av_col, p["felt_dark"])
            if ai_r + 6 < board_r:
                put_str(ai_r + 6, av_x, f"STACK {self.ai_stack}CR", p["gold"], max_x=ax0 - 1)
        else:
            put_str(ai_r, 4, f"SHARK {self.ai_stack}CR", p["bad"], max_x=ax0 - 1)
            put_str(ai_r + 1, 4, self.ai_act_txt, p["warn"], max_x=ax0 - 1)

        # AI Hole Cards
        for i, card in enumerate(self.ai):
            draw_card(ai_r, ax0 + i * (cw + gap), card, face_down=not reveal_ai, glow=(reveal_ai and card in self.win_cards))

        # AI Status / Dealer Puck / Street Bet right of AI cards
        info_rx = ax0 + ai_cards_w + 3
        if info_rx + 14 < stage_w - 3:
            btn_s = "◉ [DEALER]" if not self.player_btn else "  [BLIND]"
            put_str(ai_r, info_rx, btn_s, p["gold"] if not self.player_btn else p["muted"], max_x=stage_w - 3)
            put_str(ai_r + 1, info_rx, f"ACT: {self.ai_act_txt}", p["warn"], max_x=stage_w - 3)
            if self.a_street > 0:
                put_str(ai_r + 2, info_rx, f"IN POT: {self.a_street} CR", p["accent"], max_x=stage_w - 3)
            if h >= 26:
                put_str(ai_r + 4, info_rx, f"TELL ({self.ai_mood}):", p["muted"], max_x=stage_w - 7)
                put_str(ai_r + 5, info_rx, self.ai_tell[: max(8, stage_w - info_rx - 8)], p["text"], max_x=stage_w - 7)

        # === CENTER ZONE: STREET RIBBON + POT CHIP PYRAMID + 5 COMMUNITY CARDS ===
        if h >= 32:
            draw_pot_pyramid(board_r - 2, stage_w // 2)
        st_ribbon = "  ·  ".join(f"◆ {s} ◆" if s == self.street else s for s in ("PREFLOP", "FLOP", "TURN", "RIVER"))
        pot_badge = f"  ◉ POT: {self.pot} CR ◉  "
        rib_r = board_r - 1
        if stage_w >= len(st_ribbon) + len(pot_badge) + 8:
            put_str(rib_r, 5, st_ribbon, p["accent2"], max_x=stage_w - len(pot_badge) - 4)
            put_str(rib_r, stage_w - len(pot_badge) - 5, pot_badge, p["gold"], p["rail_bg"])
        else:
            put_str(rib_r, max(3, (stage_w - len(pot_badge)) // 2), pot_badge, p["gold"], p["rail_bg"], max_x=stage_w - 2)

        b_cards_w = 5 * cw + 4 * gap
        bx0 = max(4, (stage_w - b_cards_w) // 2)
        slot_lbls = ("FLOP", "FLOP", "FLOP", "TURN", "RIVER")
        for i in range(5):
            cx = bx0 + i * (cw + gap)
            if i < len(self.board):
                draw_card(board_r, cx, self.board[i], face_down=False, glow=(self.board[i] in self.win_cards))
            else:
                draw_slot(board_r, cx, slot_lbls[i])

        # Live Hand-Strength & Equity Gauge Bar right below community cards
        eq_r = board_r + ch_h + (1 if h >= 30 else 0)
        if eq_r < you_r:
            eq_col = p["good"] if self.cached_eq >= odds_pct else p["warn"]
            ev_s = " +EV CALL" if (tc > 0 and self.cached_eq >= odds_pct) else (" -EV CALL" if tc > 0 else " FREE CHECK")
            bar_n = 16 if stage_w >= 84 else 10
            bf = int(round(bar_n * self.cached_eq / 100.0))
            eq_bar = f"HAND: {p_rank_str}  │  EQ {self.cached_eq:2d}% [{'█' * bf}{'░' * (bar_n - bf)}]" + (f" vs ODDS {odds_pct}%{ev_s}" if tc > 0 else ev_s)
            put_str(eq_r, max(4, (stage_w - len(eq_bar)) // 2), eq_bar, eq_col, max_x=stage_w - 3)

        # === BOTTOM ZONE: PLAYER HOLE CARDS + STACK + RAISE SIZING PILLS ===
        for i, card in enumerate(self.player):
            draw_card(you_r, ax0 + i * (cw + gap), card, face_down=False, glow=(card in self.win_cards))

        if ax0 >= 20:
            p_lx = max(5, ax0 - 20)
            p_btn = "◉ [DEALER]" if self.player_btn else "  [BIG BLIND]"
            put_str(you_r, p_lx, "★ YOU (HERO)", p["good"], max_x=ax0 - 1)
            put_str(you_r + 1, p_lx, p_btn, p["gold"] if self.player_btn else p["muted"], max_x=ax0 - 1)
            put_str(you_r + 2, p_lx, f"STACK: {self.bankroll} CR", p["gold"], max_x=ax0 - 1)
            if you_r + 3 < h - 2:
                put_str(you_r + 3, p_lx, p_rank_str[: ax0 - p_lx - 1], p["accent2"], max_x=ax0 - 1)

        if info_rx + 14 < stage_w - 3:
            if self.p_street > 0:
                put_str(you_r, info_rx, f"IN POT: {self.p_street} CR", p["accent2"], max_x=stage_w - 3)
            put_str(you_r + 1, info_rx, "RAISE SIZE [←→]:", p["muted"], max_x=stage_w - 3)
            for mi, mname in enumerate(RAISE_MODES):
                if you_r + 2 + mi < h - 2:
                    sel = mi == self.raise_idx
                    put_str(
                        you_r + 2 + mi, info_rx,
                        f"{'▶ ' if sel else '  '}{mname}",
                        p["gold"] if sel else p["muted"],
                        p["felt_dark"] if sel else None,
                        max_x=stage_w - 3,
                    )

        # Stage Action / Result Banner (row h-2)
        b_col = p[self.banner_kind]
        b_bg = _lerp_rgb(p["felt_dark"], b_col, 0.22 if self.flash_t > 0 else 0.10)
        b_txt = f"  {self.banner}  "[: max(10, stage_w - 4)]
        put_str(h - 2, max(2, (stage_w - len(b_txt)) // 2), b_txt, b_col, b_bg, max_x=stage_w - 1)

        # === RIGHT COMMAND HUD & PERSISTENT EVENT LOG ===
        rx = stage_w + 2
        rw = panel_w - 4
        rmax = w - 2

        put_str(2, rx, ("VEGAS FINAL TABLE" if rw >= 17 else "VEGAS NLH").center(rw)[:rw], p["gold"], _lerp_rgb(p["panel"], p["bg2"], 0.55), max_x=rmax)
        put_str(3, rx, "─" * rw, p["border"], max_x=rmax)

        put_str(4, rx, f"YOUR STACK : {self.bankroll:6d} CR", p["gold"], max_x=rmax)
        if self.delta_t > 0 and self.delta_val != 0:
            ds = f"{self.delta_val:+d}"
            dcol = p["good"] if self.delta_val > 0 else p["bad"]
            if rw >= 28:
                put_str(4, rmax - len(ds), ds, dcol, max_x=rmax)
        put_str(5, rx, f"SHARK      : {self.ai_stack:6d} CR", p["bad"], max_x=rmax)
        put_str(6, rx, f"PEAK       : {self.best:6d} CR", p["text"], max_x=rmax)
        put_str(7, rx, f"POT        : {self.pot:6d} CR", p["accent"], max_x=rmax)
        put_str(8, rx, f"TO CALL    : {tc:6d} CR", p["accent2"] if tc > 0 else p["muted"], max_x=rmax)

        cur_r = 9
        if h >= 22:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            eq_col = p["good"] if self.cached_eq >= odds_pct else p["bad"]
            put_str(cur_r, rx, "EQUITY & POT ODDS", p["accent2"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"WIN EQ {self.cached_eq:3d}% · ODDS {odds_pct:2d}%", eq_col, max_x=rmax)
            cur_r += 1
            bw = max(8, min(rw - 2, 22))
            bf = int(round(bw * self.cached_eq / 100.0))
            put_str(cur_r, rx, "█" * bf + "░" * (bw - bf), eq_col, max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"HAND: {p_rank_str[:max(6, rw - 6)]}", p["gold"], max_x=rmax)
            cur_r += 1

        if h >= 28:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"SHARK AI : {shark_mode}", p["warn"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, f"HANDS #{self.hands_played:<3d} · BUSTS {self.shark_busts}", p["muted"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "QUICK KEYS: 1=Call 2=½P 3=Pot", p["muted"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "            4=AllIn 5=Fold", p["muted"], max_x=rmax)
            cur_r += 1

        if cur_r + 2 < h - 2:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "ACTION LOG", p["accent"], max_x=rmax)
            cur_r += 1
            avail_logs = max(1, (h - 2) - cur_r)
            for li, (ltxt, lkind) in enumerate(self.log_lines[-min(avail_logs, 10):]):
                if cur_r + li < h - 2:
                    put_str(cur_r + li, rx, ("▸ " + ltxt)[:rw], p.get(lkind, p["text"]), max_x=rmax)

        # Row 0 HUD & Row h-1 Controls
        left_h = f" ◆ HIGH-ROLLER VEGAS NLH · BLINDS {self.sb}/{self.bb} · {self.street} · {self.theme.get('name', 'VEGAS')} "
        right_h = f" HAND #{self.hands_played} · BANK {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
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
                ("VEGAS FINAL TABLE TEXAS HOLD'EM — RULES & LEGEND", p["gold"]),
                ("─" * (mw - 4), p["border"]),
                ("GOAL: Make the best 5-card poker hand (2 hole + 5 board) or bluff!", p["text"]),
                ("CONTROLS:", p["accent"]),
                ("  [Space / Enter]   CHECK or CALL  (also Next Hand / Snap Runout)", p["text"]),
                ("  [↑]               BET / RAISE using selected sizing", p["text"]),
                ("  [← / →]           Cycle Raise Size: MIN 2BB / ½ POT / POT / ALL-IN", p["text"]),
                ("  [↓ / c / x]       FOLD hand", p["text"]),
                ("  [1-5]             Instant: 1=Call 2=½Pot 3=Pot 4=AllIn 5=Fold", p["text"]),
                ("  [r]               Instant Reset   [t] Live Theme   [?] Legend", p["text"]),
                ("POKER HAND RANKINGS (LOW -> HIGH):", p["accent2"]),
                ("  High Card < Pair < Two Pair < Trips < Straight < Flush", p["text"]),
                ("  < Full House < Four of a Kind < Straight Flush < Royal Flush", p["gold"]),
                ("TELEMETRY & TELLS:", p["good"]),
                ("  WIN EQ vs ODDS    Call is +EV when Win Equity >= Pot Odds %!", p["text"]),
                ("  SHARK AI          Adapts to your fold rate (BLUFF+ / VALUE+)", p["warn"]),
                ("  ◉ [DEALER]        Button puck · Winning 5 cards glow gold!", p["gold"]),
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
