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
ANTE_TIERS = [50, 100, 250, 500]
PP_TIERS = [0, 25, 50, 100]

# Authentic Three Card Poker ranking: STRAIGHT (3) BEATS FLUSH (2)!
HAND_NAMES = [
    "HIGH CARD",
    "PAIR",
    "FLUSH",
    "STRAIGHT",
    "3 OF A KIND",
    "STR FLUSH",
]
PAIR_PLUS_MULT = {1: 1, 2: 3, 3: 6, 4: 30, 5: 40}
ANTE_BONUS_MULT = {3: 1, 4: 4, 5: 5}

DEFAULT_THEME = {
    "key": "grand-riviera",
    "name": "GRAND RIVIERA SALON",
    "bg": (7, 18, 20),
    "bg2": (12, 34, 36),
    "panel": (15, 24, 28),
    "border": (118, 98, 58),
    "text": (244, 242, 232),
    "muted": (142, 174, 176),
    "accent": (106, 232, 212),
    "accent2": (244, 198, 92),
    "good": (102, 238, 160),
    "warn": (248, 196, 80),
    "bad": (242, 84, 102),
    "gold": (254, 222, 108),
}

CHIP_STYLES = [
    (500, (158, 76, 216), (250, 216, 112), "500"),
    (100, (34, 38, 48), (246, 206, 98), "100"),
    (50, (48, 126, 218), (240, 244, 250), " 50"),
    (25, (42, 168, 104), (242, 246, 236), " 25"),
]


def _eval_3(cards):
    vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
    suits = [s for _, s in cards]
    is_flush = len(set(suits)) == 1
    is_trips = vals[0] == vals[1] == vals[2]
    is_straight = False
    st_high = vals[0]
    if len(set(vals)) == 3:
        if vals[0] - vals[2] == 2:
            is_straight = True
            st_high = vals[0]
        elif vals == [14, 3, 2]:
            is_straight = True
            st_high = 3

    if is_straight and is_flush:
        return (5, (st_high,))
    if is_trips:
        return (4, (vals[0],))
    if is_straight:
        return (3, (st_high,))
    if is_flush:
        return (2, tuple(vals))
    if vals[0] == vals[1]:
        return (1, (vals[0], vals[2]))
    if vals[1] == vals[2]:
        return (1, (vals[1], vals[0]))
    return (0, tuple(vals))


def _dealer_qualifies(score_3):
    cat, tb = score_3
    return cat >= 1 or tb[0] >= 12


def _should_play_opt(score_3):
    """Mathematically proven optimal Three Card Poker threshold: Q-6-4 or better."""
    cat, tb = score_3
    if cat >= 1:
        return True
    return tb >= (12, 6, 4)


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


def _chip_visual(amount):
    for val, col, stripe, lbl in CHIP_STYLES:
        if amount >= val:
            return col, stripe, lbl
    return (58, 76, 80), (140, 175, 178), "OFF"


class Game:
    V2_KEYS = True
    TITLE = "GRAND RIVIERA 3-CARD POKER"
    CONTROLS = "[Space/Enter] Play/Deal · [↓/c] Fold · [↑/5] Pair+ · [1-4/←→] Ante · [r] Рестарт · [?] Легенда"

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
        self.ante_idx = 1    # 100 CR
        self.pp_idx = 2      # 50 CR
        self.ante = ANTE_TIERS[self.ante_idx]
        self.active_ante = 100
        self.active_pp = 50
        self.play_bet = 0
        self.last_ante_won = False
        self.last_play_won = False
        self.last_pp_won = False
        self.folded_hand = False

        self.deck = []
        self.player = []
        self.dealer = []
        self.phase = "DECIDE"  # DECIDE | DONE
        self.breakdown = ""
        self.banner = ""
        self.banner_kind = "accent"
        self.hand_num = 0
        self.wins = 0
        self.losses = 0

        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.flash_kind = "good"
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

        # Grand Riviera Teal-Emerald Baize + Champagne Walnut Rail derived from active theme
        felt_tint = (12, 60, 62)
        wood_tint = (62, 34, 20)
        felt_dark = _lerp_rgb(bg, felt_tint, 0.24)
        felt_mid = _lerp_rgb(bg2, felt_tint, 0.30)
        felt_lit = _lerp_rgb(_lerp_rgb(bg2, panel, 0.50), (20, 86, 86), 0.32)
        felt_spot = _lerp_rgb(felt_lit, gold, 0.07)
        wood_bg = _lerp_rgb(bg, wood_tint, 0.44)
        wood_hi = _lerp_rgb(border, (166, 114, 58), 0.45)
        brass = _lerp_rgb(gold, accent2, 0.45)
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
        w = self.w
        wide = w >= 110
        panel_w = max(32, min(62, int(w * 0.28))) if wide else (24 if w >= 76 else 20)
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

        # Grand Riviera Curved Baize Table Arc (wide top dealer rail + sweeping lower walnut rail)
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
                    bg_bg[r][c] = p["wood_bg"]
                    bg_ch[r][c] = "═"
                    bg_fg[r][c] = p["brass"]
                elif d_in <= 1.0:
                    if d_in < 0.34:
                        bg_bg[r][c] = p["felt_spot"]
                    elif d_in < 0.72:
                        bg_bg[r][c] = p["felt_lit"]
                    else:
                        bg_bg[r][c] = p["felt_mid"]
                elif d_out <= 1.0:
                    bg_bg[r][c] = p["wood_bg"]
                    if d_in <= 1.042:
                        bg_ch[r][c] = "═" if abs(dx_in) < 0.55 else ("╱" if (c > cx) else "╲")
                        bg_fg[r][c] = p["brass"]
                    elif d_out >= 0.955:
                        bg_ch[r][c] = "─" if abs(dx_out) < 0.55 else ("╱" if (c > cx) else "╲")
                        bg_fg[r][c] = p["wood_hi"]
                else:
                    bg_bg[r][c] = p["bg"]

        # Right Command HUD & Paytable + Event Log panel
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
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl, ttl, rgb0, rgb1,
            ])

    def _reset_session(self, announce=True):
        self.bankroll = 1000
        self.ante_idx = 1
        self.pp_idx = 2
        self.ante = ANTE_TIERS[self.ante_idx]
        self.hand_num = 0
        self.wins = 0
        self.losses = 0
        self.delta_val = 0
        self.delta_t = 0.0
        self.flash_t = 0.0
        self.particles = []
        self.log_lines = []
        self._log("Grand Riviera 3-Card Poker · Q-High Qualifies", "gold")
        if announce:
            self._log("Salon reset · Bankroll 1000 CR", "accent")
        self._deal(from_user=False)
        self.score = float(self.bankroll + self.active_ante + self.active_pp)
        self.best = max(self.best, 1000)

    def _deal(self, from_user=True):
        self.ante = ANTE_TIERS[self.ante_idx]
        pp_want = PP_TIERS[self.pp_idx]
        need = self.ante * 2 + pp_want
        if self.bankroll < need:
            self.bankroll = 1000
            self._note_delta(1000)
            self._log("RIVIERA CREDIT REBUY +1000 CR", "gold")
            if from_user:
                self.sfx.play("coin")

        self.active_ante = min(self.ante, self.bankroll)
        self.bankroll -= self.active_ante
        self.active_pp = min(pp_want, max(0, self.bankroll - self.active_ante))
        self.bankroll -= self.active_pp
        self.play_bet = 0
        self.last_ante_won = False
        self.last_play_won = False
        self.last_pp_won = False
        self.folded_hand = False
        self.hand_num += 1

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.player = [self.deck.pop() for _ in range(3)]
        self.dealer = [self.deck.pop() for _ in range(3)]
        self.phase = "DECIDE"

        ps = _eval_3(self.player)
        opt = "★ OPTIMAL: PLAY (Q-6-4+)" if _should_play_opt(ps) else "↓ OPTIMAL: FOLD (< Q-6-4)"
        self.breakdown = f"{opt}  ·  STRAIGHT BEATS FLUSH!"
        pp_lbl = f"{PP_TIERS[self.pp_idx]} CR" if PP_TIERS[self.pp_idx] > 0 else "OFF"
        self.banner = f"[Space/Enter] PLAY (+{self.active_ante} CR)  ·  [↓/c] FOLD  ·  [↑/5] PAIR+ ({pp_lbl})"
        self.banner_kind = "accent"
        p_str = " ".join(f"{r}{s}" for r, s in self.player)
        self._log(f"#{self.hand_num} Ante {self.active_ante} P+{self.active_pp} · {p_str} ({HAND_NAMES[ps[0]]})", "accent")
        self.score = float(self.bankroll)

    def _play(self):
        if self.phase != "DECIDE":
            return
        self.play_bet = min(self.active_ante, self.bankroll)
        self.bankroll -= self.play_bet
        self.phase = "DONE"
        self.folded_hand = False

        ps = _eval_3(self.player)
        ds = _eval_3(self.dealer)
        d_qual = _dealer_qualifies(ds)

        total_in = self.active_ante + self.play_bet + self.active_pp
        ret = 0
        parts = []

        if not d_qual:
            ret += self.active_ante * 2 + self.play_bet
            self.last_ante_won = True
            parts.append(f"DEALER NO-QUAL · ANTE +{self.active_ante} · PLAY PUSH")
        elif ps > ds:
            ret += self.active_ante * 2 + self.play_bet * 2
            self.last_ante_won = True
            self.last_play_won = True
            parts.append(f"BEAT DEALER +{self.active_ante + self.play_bet}")
        elif ps == ds:
            ret += self.active_ante + self.play_bet
            parts.append("PUSH")
        else:
            parts.append(f"DEALER {HAND_NAMES[ds[0]]} WINS")

        ab_m = ANTE_BONUS_MULT.get(ps[0], 0)
        if ab_m > 0:
            ab = self.active_ante * ab_m
            ret += ab
            self.last_ante_won = True
            parts.append(f"ANTE BONUS +{ab}")

        pp_m = PAIR_PLUS_MULT.get(ps[0], 0) if self.active_pp > 0 else 0
        if pp_m > 0:
            pp_win = self.active_pp * (pp_m + 1)
            ret += pp_win
            self.last_pp_won = True
            parts.append(f"PAIR+ +{self.active_pp * pp_m}")

        self.bankroll += ret
        net = ret - total_in
        self._note_delta(net)
        self.breakdown = "  ·  ".join(parts)

        if net > 0:
            self.wins += 1
            big = ps[0] >= 3
            self.border_flash = 0.34 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.flash_t = 0.52 if big else 0.36
            self.flash_kind = "gold" if big else "good"
            self.banner = f"★ {HAND_NAMES[ps[0]]}! +{net} CR  ·  [Space/Enter] DEAL NEXT ★"
            self.banner_kind = "gold" if big else "good"
            self._log(f"WIN +{net} CR ({HAND_NAMES[ps[0]]} vs {HAND_NAMES[ds[0]]})", "gold" if big else "good")
            self._sparks(self.w * 0.36, self.h * 0.52, 22 if big else 14, self._pal["gold"], self._pal["good"])
            self.sfx.play("win" if big else "coin")
        elif net == 0:
            self.banner = f"EVEN BREAK ({HAND_NAMES[ps[0]]}) · [Space/Enter] DEAL NEXT"
            self.banner_kind = "accent"
            self._log(f"PUSH 0 CR ({HAND_NAMES[ps[0]]})", "accent")
            self.sfx.play("select")
        else:
            self.losses += 1
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.flash_t = 0.38
            self.flash_kind = "bad"
            self.banner = f"DEALER WINS ({HAND_NAMES[ds[0]]}) · {net} CR · [Space/Enter] DEAL NEXT"
            self.banner_kind = "bad"
            self._log(f"LOST {net} CR (DLR {HAND_NAMES[ds[0]]})", "bad")
            self.sfx.play("crash")

        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)

    def _fold(self):
        if self.phase != "DECIDE":
            return
        self.phase = "DONE"
        self.folded_hand = True
        self.losses += 1
        lost = self.active_ante + self.active_pp
        self._note_delta(-lost)
        ds = _eval_3(self.dealer)
        d_q = "QUALIFIED" if _dealer_qualifies(ds) else "DID NOT QUALIFY"
        self.breakdown = f"FOLDED · DEALER HAD {HAND_NAMES[ds[0]]} ({d_q})"
        self.banner = f"FOLDED (-{lost} CR) · [Space/Enter] DEAL NEXT · [1-4/←→] ANTE"
        self.banner_kind = "warn"
        self._log(f"FOLDED -{lost} CR (DLR had {HAND_NAMES[ds[0]]})", "warn")
        self.sfx.play("deflect")
        self.score = float(self.bankroll)

    def _set_ante_tier(self, idx):
        self.ante_idx = max(0, min(len(ANTE_TIERS) - 1, idx))
        self.ante = ANTE_TIERS[self.ante_idx]
        lbl = "Next Ante" if self.phase == "DECIDE" else "Ante"
        self._log(f"{lbl} set to {self.ante} CR", "gold")
        self.sfx.play("select")

    def _cycle_pp(self):
        self.pp_idx = (self.pp_idx + 1) % len(PP_TIERS)
        pp_v = PP_TIERS[self.pp_idx]
        s_txt = f"{pp_v} CR" if pp_v > 0 else "OFF"
        lbl = "Next Pair+" if self.phase == "DECIDE" else "Pair+"
        self._log(f"{lbl} set to {s_txt}", "gold" if pp_v > 0 else "muted")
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
            self._set_ante_tier(int(action) - 1)
            return
        if action in ("up", "jump", "5"):
            self._cycle_pp()
            return

        if self.phase == "DONE":
            if action == "left":
                self._set_ante_tier(self.ante_idx - 1)
            elif action == "right":
                self._set_ante_tier(self.ante_idx + 1)
            elif action == "slow":
                self._cycle_pp()
            elif action in ("space", "enter", "action"):
                self._deal(from_user=True)
                self.sfx.play("select")
            return

        # DECIDE phase
        if action in ("space", "enter", "action", "right"):
            self._play()
        elif action in ("down", "slow"):
            self._fold()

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
            for rr in range(top_r + 1, min(h - 1, top_r + ch_h + 1)):
                sc = cx + cw
                if 0 <= sc < stage_w:
                    bg_grid[rr][sc] = _scale_rgb(bg_grid[rr][sc], 0.48)
            sr = top_r + ch_h
            if 0 <= sr < h - 1:
                for cc in range(max(0, cx + 1), min(stage_w, cx + cw + 1)):
                    bg_grid[sr][cc] = _scale_rgb(bg_grid[sr][cc], 0.48)

        # Sparks behind cards
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            ix, iy = int(round(px)), int(round(py))
            if 2 <= ix < stage_w - 2 and 2 <= iy < h - 2:
                put(iy, ix, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        hide_d = self.phase == "DECIDE"
        ds = _eval_3(self.dealer)
        ps = _eval_3(self.player)
        d_qual = _dealer_qualifies(ds)

        if h >= 30 and stage_w >= 64:
            cmode, cw, ch_h, cgap = "9x7", 9, 7, 3
        elif h >= 21 and stage_w >= 50:
            cmode, cw, ch_h, cgap = "7x5", 7, 5, 2
        else:
            cmode, cw, ch_h, cgap = "5x3", 5, 3, 1

        def draw_card(top_r, cx, card, face_down=False, glow=False, dim=False):
            if cx < 2 or cx + cw >= stage_w - 1 or top_r < 2 or top_r + ch_h > h - 2:
                return
            if cmode != "5x3":
                draw_shadow(top_r, cx, cw, ch_h)
            if face_down:
                card_bg = (22, 36, 72)
                bdr = (106, 154, 224)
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

            rk, su = card
            ink = (206, 28, 52) if su in ("♥", "♦") else (18, 24, 42)
            court_gold = (176, 122, 24)
            card_bg = (212, 210, 202) if dim else ((255, 248, 202) if glow else (246, 242, 232))
            bdr = (130, 128, 122) if dim else (p["gold"] if glow else (164, 158, 144))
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

        # Vertical anchors filling the curved Riviera baize cleanly (20..56+)
        d_hdr_r = 3 if h >= 24 else 2
        d_card_r = d_hdr_r + 1
        p_card_r = max(d_card_r + ch_h + (8 if h >= 32 else 4), h - (6 if h >= 30 else 4) - ch_h)
        p_hdr_r = p_card_r - 1
        mid_zone_top = d_card_r + ch_h + 1
        mid_zone_bot = p_hdr_r - 1

        cards_w = 3 * cw + 2 * cgap
        cx0 = max(4, (stage_w - cards_w) // 2)

        # === TOP: DEALER 3-CARD HAND & Q-HIGH QUALIFIER BADGE ===
        if hide_d:
            d_hdr = "◆ GRAND RIVIERA DEALER  ·  [QUALIFIES WITH QUEEN-HIGH OR BETTER] ◆"
            d_col = p["text"]
        else:
            q_badge = "QUALIFIES ★" if d_qual else "NO QUALIFIER! (ANTE 1:1)"
            d_hdr = f"◆ DEALER: {HAND_NAMES[ds[0]]}  ·  [{q_badge}] ◆"
            d_col = p["bad"] if (d_qual and not self.folded_hand) else p["good"]
        put_str(d_hdr_r, max(3, (stage_w - len(d_hdr)) // 2), d_hdr[: stage_w - 6], d_col, max_x=stage_w - 2)

        for i, card in enumerate(self.dealer):
            draw_card(d_card_r, cx0 + i * (cw + cgap), card, face_down=hide_d, glow=(not hide_d and not self.folded_hand and ds[0] >= 3), dim=self.folded_hand)

        # === CENTER: SCULPTED ANTE / PLAY / PAIR-PLUS CHIP CIRCLES ===
        spot_mid = (mid_zone_top + mid_zone_bot) // 2
        if mid_zone_bot - mid_zone_top >= 6 and stage_w >= 64:
            # Gilded table motto above chip circles
            motto = "═══  STRAIGHT BEATS FLUSH  ·  DEALER PLAYS QUEEN-HIGH+  ═══"
            put_str(max(mid_zone_top, spot_mid - 3), max(4, (stage_w - len(motto)) // 2), motto[: stage_w - 8], p["brass"], max_x=stage_w - 3)

            box_w = min(20, max(14, (stage_w - 16) // 3))
            bgap = 4 if stage_w >= 84 else 2
            tot_bw = 3 * box_w + 2 * bgap
            bx0 = max(4, (stage_w - tot_bw) // 2)
            spot_r = max(mid_zone_top + 1, spot_mid - 1)
            spots = [
                ("PAIR PLUS", self.active_pp, f"{self.active_pp} CR" if self.active_pp > 0 else "OFF", self.last_pp_won, self.active_pp > 0),
                ("ANTE", self.active_ante, f"{self.active_ante} CR", self.last_ante_won, True),
                ("PLAY", self.play_bet, f"{self.play_bet} CR" if self.play_bet > 0 else ("MATCH?" if self.phase == "DECIDE" else "FOLD"), self.last_play_won, self.play_bet > 0),
            ]
            for si, (slbl, samt, sval, swon, sact) in enumerate(spots):
                sx = bx0 + si * (box_w + bgap)
                iw = box_w - 2
                bdr = p["gold"] if swon else (p["accent"] if sact else p["muted"])
                sbg = _lerp_rgb(p["felt_dark"], p["gold"], 0.25) if swon else p["felt_dark"]
                put_str(spot_r, sx, ("╔" + "═" * iw + "╗") if swon else ("╭" + "─" * iw + "╮"), bdr, sbg)
                put_str(spot_r + 1, sx, ("║" if swon else "│") + f"◈ {slbl} ◈".center(iw)[:iw] + ("║" if swon else "│"), p["gold"] if swon else p["accent"], sbg)
                # Chip graphic inside circle!
                ccol, cstr, clbl = _chip_visual(samt)
                chip_x = sx + (box_w - 5) // 2
                put_str(spot_r + 2, sx, ("║" if swon else "│") + " " * iw + ("║" if swon else "│"), bdr, sbg)
                if sact and samt > 0:
                    put_str(spot_r + 2, chip_x, f"◈{clbl}◈", cstr, ccol)
                else:
                    put_str(spot_r + 2, sx + 1, ("( ○ )" if slbl == "PLAY" and self.phase == "DECIDE" else "· · ·").center(iw)[:iw], p["muted"], sbg)
                foot_lbl = "★ WIN ★" if swon else (f"+{self.active_ante} CR?" if slbl == "PLAY" and self.phase == "DECIDE" else sval)
                put_str(spot_r + 3, sx, ("║" if swon else "│") + foot_lbl.center(iw)[:iw] + ("║" if swon else "│"), p["gold"] if swon else (p["text"] if sact else p["muted"]), sbg)
                put_str(spot_r + 4, sx, ("╚" + "═" * iw + "╝") if swon else ("╰" + "─" * iw + "╯"), bdr, sbg)
        else:
            # Compact chip strip for 80x20
            pl_s = f"{self.play_bet}" if self.play_bet > 0 else ("?" if self.phase == "DECIDE" else "FOLD")
            pp_s = f"{self.active_pp}" if self.active_pp > 0 else "OFF"
            c_txt = f"◈ PAIR+: {pp_s}  │  ANTE: {self.active_ante}  │  PLAY: {pl_s} ◈"
            put_str(spot_mid, max(3, (stage_w - len(c_txt)) // 2), c_txt, p["gold"], p["felt_dark"], max_x=stage_w - 2)

        # === BOTTOM: PLAYER 3-CARD HAND & LIVE RANK ===
        opt_ok = _should_play_opt(ps)
        p_hdr = f"★ YOUR HAND: {HAND_NAMES[ps[0]]}  ·  {'★ PLAY (Q-6-4+)' if opt_ok else '↓ FOLD (<Q-6-4)'} ★"
        put_str(p_hdr_r, max(3, (stage_w - len(p_hdr)) // 2), p_hdr[: stage_w - 6], p["gold"] if ps[0] >= 1 else p["good"], max_x=stage_w - 2)

        for i, card in enumerate(self.player):
            draw_card(p_card_r, cx0 + i * (cw + cgap), card, face_down=False, glow=(ps[0] >= 1))

        # Breakdown + Action Banner at bottom of stage
        bd_r = h - 3
        if bd_r > p_card_r + ch_h - 1:
            put_str(bd_r, max(3, (stage_w - len(self.breakdown)) // 2), self.breakdown[: stage_w - 6], p["accent"], max_x=stage_w - 2)

        b_col = p[self.banner_kind]
        b_bg = _lerp_rgb(p["felt_dark"], b_col, 0.22 if self.flash_t > 0 else 0.10)
        b_txt = f"  {self.banner}  "[: max(10, stage_w - 4)]
        put_str(h - 2, max(2, (stage_w - len(b_txt)) // 2), b_txt, b_col, b_bg, max_x=stage_w - 1)

        # === RIGHT COMMAND HUD: STATS + LIVE PAYTABLES + PERSISTENT EVENT LOG ===
        rx = stage_w + 2
        rw = panel_w - 4
        rmax = w - 2

        put_str(2, rx, ("GRAND RIVIERA 3CP" if rw >= 17 else "RIVIERA 3CP").center(rw)[:rw], p["gold"], _lerp_rgb(p["panel"], p["bg2"], 0.55), max_x=rmax)
        put_str(3, rx, "─" * rw, p["border"], max_x=rmax)

        put_str(4, rx, f"BANKROLL : {self.bankroll:6d} CR", p["gold"], max_x=rmax)
        if self.delta_t > 0 and self.delta_val != 0:
            ds = f"{self.delta_val:+d}"
            if rw >= 26:
                put_str(4, rmax - len(ds), ds, p["good"] if self.delta_val > 0 else p["bad"], max_x=rmax)
        put_str(5, rx, f"PEAK     : {self.best:6d} CR", p["text"], max_x=rmax)
        put_str(6, rx, f"ANTE     : {ANTE_TIERS[self.ante_idx]:4d} CR [1-4]", p["accent"], max_x=rmax)
        pp_next = PP_TIERS[self.pp_idx]
        put_str(7, rx, f"PAIR+    : {f'{pp_next} CR' if pp_next else 'OFF':<6s}  [↑/5]", p["gold"] if pp_next else p["muted"], max_x=rmax)
        put_str(8, rx, f"RECORD   : W{self.wins} L{self.losses} (#{self.hand_num})", p["muted"], max_x=rmax)

        cur_r = 9
        if h >= 20:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "PAIR PLUS PAYTABLE", p["gold"], max_x=rmax)
            cur_r += 1
            pp_rows = [
                (5, "STR FLUSH       40:1"),
                (4, "3 OF A KIND     30:1"),
                (3, "STRAIGHT         6:1"),
                (2, "FLUSH            3:1"),
                (1, "PAIR             1:1"),
            ]
            for tier, txt in pp_rows:
                if cur_r >= h - 3:
                    break
                hit = ps[0] == tier
                hbg = _lerp_rgb(p["gold"], (128, 76, 14), 0.55) if hit else None
                put_str(cur_r, rx, (("▶" if hit else " ") + txt)[:rw], (255, 252, 200) if hit else p["text"], hbg, max_x=rmax)
                cur_r += 1

        if h >= 28 and cur_r + 4 < h - 3:
            put_str(cur_r, rx, "─" * rw, p["border"], max_x=rmax)
            cur_r += 1
            put_str(cur_r, rx, "ANTE BONUS (AUTO ON PLAY)", p["accent2"], max_x=rmax)
            cur_r += 1
            for tier, txt in ((5, "STR FLUSH        5:1"), (4, "3 OF A KIND      4:1"), (3, "STRAIGHT         1:1")):
                if cur_r >= h - 3:
                    break
                hit = ps[0] == tier
                hbg = _lerp_rgb(p["gold"], (128, 76, 14), 0.55) if hit else None
                put_str(cur_r, rx, (("▶" if hit else " ") + txt)[:rw], (255, 252, 200) if hit else p["muted"], hbg, max_x=rmax)
                cur_r += 1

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
        left_h = f" ◆ GRAND RIVIERA THREE-CARD POKER · Q-HIGH QUALIFIER · {self.theme.get('name', 'RIVIERA')} "
        right_h = f" HAND #{self.hand_num} · BANK {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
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
                ("GRAND RIVIERA THREE-CARD POKER — RULES & LEGEND", p["gold"]),
                ("─" * (mw - 4), p["border"]),
                ("GOAL: Beat the Dealer's 3-card hand! Note: STRAIGHT > FLUSH!", p["text"]),
                ("QUALIFIER: Dealer needs Queen-High+ to qualify. If Dealer fails", p["accent"]),
                ("           to qualify, ANTE pays 1:1 and PLAY pushes (returned).", p["accent"]),
                ("CONTROLS:", p["gold"]),
                ("  [Space / Enter / →]  PLAY (match Ante to showdown) / DEAL next", p["text"]),
                ("  [↓ / c / x]          FOLD (forfeit Ante & Pair+, reveals Dealer)", p["text"]),
                ("  [1-4 / ←→ on Done]   Select Ante Wager (50/100/250/500 CR)", p["text"]),
                ("  [↑ / 5]              Cycle Pair-Plus Side Bet (0/25/50/100 CR)", p["text"]),
                ("  [r]                  Instant Reset   [t] Theme   [?] Close", p["text"]),
                ("BONUS PAYOUTS (AUTOMATIC ON PLAY):", p["good"]),
                ("  PAIR PLUS : Pair 1:1 · Flush 3:1 · Str 6:1 · 3K 30:1 · SF 40:1", p["text"]),
                ("  ANTE BONUS: Straight 1:1 · 3-of-a-Kind 4:1 · Str Flush 5:1", p["text"]),
                ("STRATEGY TIP:", p["accent2"]),
                ("  Optimal play threshold is Q-6-4 or better (marked ★ PLAY)!", p["good"]),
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
