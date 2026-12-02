import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _mix(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


DEFAULT_THEME = {
    "key": "infernal",
    "name": "INFERNAL VELVET SANCTUM",
    "bg": (18, 6, 10),
    "bg2": (30, 10, 16),
    "panel": (26, 11, 18),
    "border": (166, 118, 62),
    "text": (246, 236, 224),
    "muted": (158, 126, 134),
    "accent": (248, 194, 84),
    "accent2": (96, 226, 252),
    "good": (98, 236, 158),
    "warn": (252, 188, 76),
    "bad": (246, 72, 98),
    "gold": (255, 228, 104),
}

RANKS = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"]
RANK_VAL = {r: i + 2 for i, r in enumerate(RANKS)}
CARD_CHIPS = {"2": 2, "3": 3, "4": 4, "5": 5, "6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 10, "Q": 10, "K": 10, "A": 11}
SUITS = ["♠", "♥", "♦", "♣"]

HAND_ORDER = [
    "STR FLUSH",
    "4 OF A KIND",
    "FULL HOUSE",
    "FLUSH",
    "STRAIGHT",
    "3 OF A KIND",
    "TWO PAIR",
    "PAIR",
    "HIGH CARD",
]

HAND_BASE = {
    "STR FLUSH":   (100, 8),
    "4 OF A KIND": (60, 7),
    "FULL HOUSE":  (40, 4),
    "FLUSH":       (35, 4),
    "STRAIGHT":    (30, 4),
    "3 OF A KIND": (30, 3),
    "TWO PAIR":    (20, 2),
    "PAIR":        (10, 2),
    "HIGH CARD":   (5, 1),
}

BOSS_MODS = [
    ("THE GOAD",   "♠ DEBUFF", "♠"),
    ("THE HEAD",   "♥ DEBUFF", "♥"),
    ("THE WINDOW", "♦ DEBUFF", "♦"),
    ("THE CLUB",   "♣ DEBUFF", "♣"),
]


def _eval_played(cards):
    if not cards:
        return ("HIGH CARD", [])
    n = len(cards)
    vals = [RANK_VAL[r] for r, _ in cards]
    suits = [s for _, s in cards]
    counts = {}
    for v in vals:
        counts[v] = counts.get(v, 0) + 1
    groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)

    is_flush = n == 5 and len(set(suits)) == 1
    uniq = sorted(set(vals), reverse=True)
    is_straight = n == 5 and len(uniq) == 5 and (uniq[0] - uniq[4] == 4 or uniq == [14, 5, 4, 3, 2])

    if is_straight and is_flush:
        return ("STR FLUSH", list(cards))
    if groups[0][0] == 4:
        q = groups[0][1]
        return ("4 OF A KIND", [c for c in cards if RANK_VAL[c[0]] == q])
    if len(groups) >= 2 and groups[0][0] == 3 and groups[1][0] == 2:
        return ("FULL HOUSE", list(cards))
    if is_flush:
        return ("FLUSH", list(cards))
    if is_straight:
        return ("STRAIGHT", list(cards))
    if groups[0][0] == 3:
        t = groups[0][1]
        return ("3 OF A KIND", [c for c in cards if RANK_VAL[c[0]] == t])
    if len(groups) >= 2 and groups[0][0] == 2 and groups[1][0] == 2:
        p1, p2 = groups[0][1], groups[1][1]
        return ("TWO PAIR", [c for c in cards if RANK_VAL[c[0]] in (p1, p2)])
    if groups[0][0] == 2:
        p1 = groups[0][1]
        return ("PAIR", [c for c in cards if RANK_VAL[c[0]] == p1])
    hi = max(cards, key=lambda c: RANK_VAL[c[0]])
    return ("HIGH CARD", [hi])


def _score_pipeline(cards, jokers, debuff_suit=None):
    if not cards:
        return ("SELECT CARDS", 0, 0, 0)
    hname, scoring = _eval_played(cards)
    chips, mult = HAND_BASE[hname]
    for r, s in scoring:
        if debuff_suit and s == debuff_suit:
            continue
        chips += CARD_CHIPS[r]
    for jtype, jval, _, _ in jokers:
        if jtype == "+c":
            chips += jval
        elif jtype == "+m":
            mult += jval
        elif jtype == "xm":
            mult = round(mult * jval, 1)
    total = int(round(chips * mult))
    return (hname, int(chips), mult, total)


def _card_pips_5x7(rank, suit, inner_w):
    """Returns 5 interior rows for a 7-row playing card with authentic pip art!"""
    s = suit
    # Center 3 pip rows (rows 2, 3, 4 of the 7-row card; rows 1 and 5 hold corner rank + chips)
    if rank == "A":
        mid = ["  ╭─╮  ", f"  │{s}│  ", "  ╰─╯  "]
    elif rank == "K":
        mid = [" ◢▲▲▲◣ ", f"  {s} K {s}", " ▀▀▀▀▀ "]
    elif rank == "Q":
        mid = ["  ✦✧✦  ", f"  {s} Q {s}", "  ╰═╯  "]
    elif rank == "J":
        mid = ["  ╭═╮  ", f"  {s} J {s}", "  ╰─╯  "]
    elif rank == "2":
        mid = [f"   {s}   ", "       ", f"   {s}   "]
    elif rank == "3":
        mid = [f"   {s}   ", f"   {s}   ", f"   {s}   "]
    elif rank == "4":
        mid = [f" {s}   {s} ", "       ", f" {s}   {s} "]
    elif rank == "5":
        mid = [f" {s}   {s} ", f"   {s}   ", f" {s}   {s} "]
    elif rank == "6":
        mid = [f" {s}   {s} ", f" {s}   {s} ", f" {s}   {s} "]
    elif rank == "7":
        mid = [f" {s} {s} {s} ", f" {s}   {s} ", f" {s}   {s} "]
    elif rank == "8":
        mid = [f" {s} {s} {s} ", f" {s}   {s} ", f" {s} {s} {s} "]
    elif rank == "9":
        mid = [f" {s} {s} {s} ", f" {s} {s} {s} ", f" {s} {s} {s} "]
    else:  # 10
        mid = [f" {s} {s} {s} ", f"{s} {s} {s} {s}", f" {s} {s} {s} "]

    top_l = f"{rank}{s}".ljust(inner_w)[:inner_w]
    bot_r = f"{rank}{s}".rjust(inner_w)[:inner_w]
    return [top_l] + [m.center(inner_w)[:inner_w] for m in mid] + [bot_r]


class Game:
    V2_KEYS = True
    TITLE = "DEVIL'S ANTE"
    CONTROLS = "[←/→] Карта · [↑/1-7] Выбрать · [Space/Enter] Играть · [↓/c] Сброс · [e] Сорт · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 196
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.ante = 1
        self.blind_idx = 0
        self.target = 300
        self.blind_score = 0
        self.total_run_score = 0
        self.hands_left = 4
        self.discards_left = 3
        self.boss_name = "SMALL BLIND"
        self.boss_desc = ""
        self.debuff_suit = None
        self.sort_by_suit = False

        self.jokers = []
        self.joker_flash_t = 0.0
        self.upg_cur = 2
        self.deck = []
        self.hand = []
        self.selected = set()
        self.cur = 0
        self.phase = "PLAY"  # PLAY | BLIND_WON | LOST
        self.last_play_txt = ""
        self.banner = ""
        self.banner_key = "gold"
        self.delta_text = ""
        self.delta_key = "gold"
        self.delta_t = 0.0

        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.t = 0.0
        self.particles = []
        self.popups = []

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._ansi_fg = {}
        self._ansi_bg = {}
        self._pal = {}
        self._rebuild_bg()
        self._new_run()

    def _log(self, msg, key="text"):
        self.log_lines.append((msg, key))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_delta(self, msg, key):
        self.delta_text = msg
        self.delta_key = key
        self.delta_t = 1.80

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = width
        self.h = height
        self._rebuild_bg()
        self.particles = [p for p in self.particles if 0 <= p[0] < self.w and 0 <= p[1] < self.h]

    def _rebuild_bg(self):
        th = self.theme
        bg = _rgb(th["bg"])
        bg2 = _rgb(th["bg2"])
        panel = _rgb(th["panel"])
        border = _rgb(th["border"])
        text = _rgb(th["text"])
        muted = _rgb(th["muted"])
        accent = _rgb(th["accent"])
        accent2 = _rgb(th["accent2"])
        good = _rgb(th["good"])
        warn = _rgb(th["warn"])
        bad = _rgb(th["bad"])
        gold = _rgb(th["gold"])

        velvet_dark = _mix(bg, (10, 2, 6), 0.35)
        velvet_hi = _mix(bg2, bad, 0.16)
        chip_bg = _mix(bg, accent2, 0.28)
        mult_bg = _mix(bg, bad, 0.34)
        gold_bg = _mix(bg, gold, 0.26)
        card_ivory = (246, 240, 228)
        card_sel_bg = (255, 248, 204)
        card_deb_bg = (146, 120, 126)
        card_red = (212, 26, 52)
        card_blk = (22, 24, 38)
        card_dim = (118, 68, 78)
        rail_fg = _mix(gold, border, 0.35)

        self._pal = {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "velvet_dark": velvet_dark, "velvet_hi": velvet_hi,
            "chip_bg": chip_bg, "mult_bg": mult_bg, "gold_bg": gold_bg,
            "card_ivory": card_ivory, "card_sel_bg": card_sel_bg, "card_deb_bg": card_deb_bg,
            "card_red": card_red, "card_blk": card_blk, "card_dim": card_dim,
            "rail_fg": rail_fg,
        }
        self._ansi_fg.clear()
        self._ansi_bg.clear()

        w, h = self.w, self.h
        ch = [[" "] * w for _ in range(h)]
        fg = [[muted] * w for _ in range(h)]
        bg_m = [[bg] * w for _ in range(h)]

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        hud_x = stage_w if wide else w

        # Precompute Infernal Crimson Velvet Sanctum backdrop ONCE!
        cx = stage_w * 0.50
        cy = h * 0.54
        rx = max(1.0, stage_w * 0.54)
        ry = max(1.0, h * 0.58)
        fil_fg = _mix(velvet_hi, border, 0.25)
        for r in range(h):
            for c in range(stage_w):
                if r == 0:
                    bg_m[r][c] = bg2
                    continue
                dx = (c - cx) / rx
                dy = (r - cy) / ry
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                bg_m[r][c] = _mix(velvet_dark, velvet_hi, glow * 0.82)
                if r >= 2 and ((r + c) % 23 == 0 and r % 4 == 2):
                    ch[r][c] = "·"
                    fg[r][c] = fil_fg

        # Framed brass sanctum border around the velvet stage
        if h >= 20 and stage_w >= 60:
            for c in range(2, stage_w - 2):
                ch[1][c], fg[1][c] = "═", rail_fg
                ch[h - 1][c], fg[h - 1][c] = "═", rail_fg
            for r in range(2, h - 1):
                ch[r][1], fg[r][1] = "║", rail_fg
                ch[r][stage_w - 2], fg[r][stage_w - 2] = "║", rail_fg
            ch[1][1], fg[1][1] = "╔", rail_fg
            ch[1][stage_w - 2], fg[1][stage_w - 2] = "╗", rail_fg
            ch[h - 1][1], fg[h - 1][1] = "╚", rail_fg
            ch[h - 1][stage_w - 2], fg[h - 1][stage_w - 2] = "╝", rail_fg

        # Right Command HUD panel
        if wide and hud_x < w:
            for r in range(h):
                ch[r][hud_x] = "│"
                fg[r][hud_x] = border
                bg_m[r][hud_x] = panel
                for c in range(hud_x + 1, w):
                    bg_m[r][c] = bg2 if r == 0 else panel
                    fg[r][c] = text
            if h > 2:
                for c in range(hud_x + 1, w):
                    ch[2][c] = "─"
                    fg[2][c] = border

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _popup(self, x, y, text, key):
        self.popups.append([x, y, text, key, 1.25, 1.25])

    def _sparks(self, x, y, count, c0, c1):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.54)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-20.0, 20.0),
                random.uniform(-7.0, 7.0),
                random.choice(("✦", "✧", "★", "*", "·")),
                ttl,
                ttl,
                c0,
                c1,
            ])

    def _new_run(self):
        self.ante = 1
        self.blind_idx = 0
        self.total_run_score = 0
        self.log_lines = []
        self.particles = []
        self.popups = []
        self.delta_t = 0.0
        self.joker_flash_t = 0.0
        self.bloom_t = 0.0
        self.jokers = [
            ("+c", 30,  "+30 CHIPS", "THE FOOL"),
            ("+m", 6,   "+6 MULT",   "CRIMSON IMP"),
            ("xm", 2.0, "x2.0 MULT", "HELL CROWN"),
        ]
        self._log("SANCTUM OPENED · ANTE 1 SMALL BLIND", "gold")
        self._start_blind()

    def _sort_hand(self):
        if self.sort_by_suit:
            self.hand.sort(key=lambda c: (SUITS.index(c[1]), -RANK_VAL[c[0]]))
        else:
            self.hand.sort(key=lambda c: (-RANK_VAL[c[0]], SUITS.index(c[1])))

    def _start_blind(self):
        base_t = int(300 * (1.85 ** (self.ante - 1)))
        mults = [1.0, 1.5, 2.1]
        self.target = int(round(base_t * mults[self.blind_idx] / 10.0) * 10)
        self.blind_score = 0
        self.hands_left = 4
        self.discards_left = 3
        if self.blind_idx == 2:
            bn, bd, suit = random.choice(BOSS_MODS)
            self.boss_name = bn
            self.boss_desc = bd
            self.debuff_suit = suit
            self._log(f"BOSS BLIND: {bn} ({bd}) · TARGET {self.target}", "bad")
        else:
            self.boss_name = "SMALL BLIND" if self.blind_idx == 0 else "BIG BLIND"
            self.boss_desc = ""
            self.debuff_suit = None
            self._log(f"ANTE {self.ante} {self.boss_name} · TARGET {self.target}", "accent")

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.hand = []
        self._draw_to_7()
        self.selected = set()
        self.cur = 0
        self.phase = "PLAY"
        self.last_play_txt = ""
        self.banner = "[1-7 or ↑] SELECT 1..5 CARDS · [Space/Enter] PLAY · [↓/c] DISCARD · [e] SORT"
        self.banner_key = "gold"

    def _draw_to_7(self):
        while len(self.hand) < 7 and self.deck:
            self.hand.append(self.deck.pop())
        self._sort_hand()

    def _apply_joker_upgrade(self, idx):
        jt, jv, _, jname = self.jokers[idx]
        if jt == "+c":
            nv = jv + 25
            self.jokers[idx] = (jt, nv, f"+{nv} CHIPS", jname)
            self._log(f"UPGRADED {jname} -> +{nv} CHIPS!", "accent2")
            self._flash_delta(f"{jname} +{nv}c!", "accent2")
        elif jt == "+m":
            nv = jv + 5
            self.jokers[idx] = (jt, nv, f"+{nv} MULT", jname)
            self._log(f"UPGRADED {jname} -> +{nv} MULT!", "bad")
            self._flash_delta(f"{jname} +{nv}m!", "bad")
        else:
            nv = round(jv + 0.5, 1)
            self.jokers[idx] = (jt, nv, f"x{nv:g} MULT", jname)
            self._log(f"UPGRADED {jname} -> x{nv:g} MULT!", "gold")
            self._flash_delta(f"{jname} x{nv:g}m!", "gold")

    def _play_selected(self):
        if self.phase != "PLAY" or not self.hand:
            return
        if not self.selected:
            self.selected.add(self.cur)
        idxs = sorted(self.selected)
        played = [self.hand[i] for i in idxs]
        hname, chips, mult, pts = _score_pipeline(played, self.jokers, self.debuff_suit)

        self.blind_score += pts
        self.total_run_score += pts
        self.hands_left -= 1
        self.joker_flash_t = 0.55
        self.last_play_txt = f"{hname}: {chips}c × {mult:g}m = +{pts:,}!"
        self._log(f"{hname}: {chips}c × {mult:g}m = +{pts:,}", "gold" if pts >= 400 else "good")

        for i in reversed(idxs):
            self.hand.pop(i)
        self.selected.clear()
        self._draw_to_7()
        self.cur = min(self.cur, max(0, len(self.hand) - 1))

        self.score = float(1000 + self.total_run_score)
        self.best = max(self.best, 1000 + self.total_run_score)
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w

        if self.blind_score >= self.target:
            self.phase = "BLIND_WON"
            self.upg_cur = 2
            self.hitstop_t = 0.08
            self.bloom_t = 0.55
            self.border_flash = 0.36
            self.border_flash_col = 226
            self.banner = "BLIND CRUSHED! [1-3 or ←/→+Space] UPGRADE A JOKER RELIC!"
            self.banner_key = "gold"
            self._flash_delta(f"+{pts:,} BLIND CLEAR!", "gold")
            self._log(f"CLEARED {self.boss_name}! CHOOSE JOKER UPGRADE", "gold")
            self._popup(stage_w * 0.5, self.h * 0.40, f"★ +{pts:,} BLIND CLEAR! ★", "gold")
            self._sparks(stage_w * 0.5, self.h * 0.44, 26, self._pal["gold"], self._pal["bad"])
            self.sfx.play("win")
        elif self.hands_left <= 0:
            self.phase = "LOST"
            self.shake_t = 0.30
            self.shake_mag = 1.6
            self.bloom_t = 0.35
            self.border_flash = 0.32
            self.border_flash_col = 196
            self.banner = f"DEVOURED BY {self.boss_name} ({self.blind_score}/{self.target}) · [Space/Enter] RETRY"
            self.banner_key = "bad"
            self._flash_delta("BLIND FAILED!", "bad")
            self._log(f"OUT OF HANDS ({self.blind_score}/{self.target})", "bad")
            self._sparks(stage_w * 0.5, self.h * 0.46, 18, self._pal["bad"], self._pal["warn"])
            self.sfx.play("crash")
        else:
            big = pts >= 400
            self.hitstop_t = 0.05 if big else 0.02
            self.bloom_t = 0.36 if big else 0.18
            self.border_flash = 0.24 if big else 0.14
            self.border_flash_col = 220 if big else 51
            self.banner = f"SCORED +{pts:,} ({hname})! NEED {self.target - self.blind_score:,} MORE"
            self.banner_key = "gold" if big else "good"
            self._flash_delta(f"+{pts:,} PTS!", "gold" if big else "accent2")
            self._popup(stage_w * 0.5, self.h * 0.42, f"+{pts:,} PTS!", "gold" if big else "accent2")
            self._sparks(stage_w * 0.5, self.h * 0.48, 16 if big else 10, self._pal["gold"], self._pal["bad"])
            self.sfx.play("boost" if big else "coin")

    def _discard_selected(self):
        if self.phase != "PLAY" or not self.hand:
            return
        if self.discards_left <= 0:
            self.banner = "NO DISCARDS LEFT THIS BLIND!"
            self.banner_key = "bad"
            self.sfx.play("crash")
            return
        if not self.selected:
            self.selected.add(self.cur)
        n = len(self.selected)
        for i in sorted(self.selected, reverse=True):
            self.hand.pop(i)
        self.selected.clear()
        self.discards_left -= 1
        self._draw_to_7()
        self.cur = min(self.cur, max(0, len(self.hand) - 1))
        self.banner = f"DISCARDED {n} CARD(S) ({self.discards_left} DISCARDS LEFT)"
        self.banner_key = "accent2"
        self._flash_delta(f"DREW {n} NEW", "accent2")
        self._log(f"DISCARDED {n} CARD(S) · {self.discards_left} LEFT", "accent2")
        self.sfx.play("slash")

    def _next_blind(self):
        self._apply_joker_upgrade(self.upg_cur)
        self.blind_idx += 1
        if self.blind_idx > 2:
            self.blind_idx = 0
            self.ante += 1
        self._start_blind()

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
            self._new_run()
            self.sfx.play("select")
            return

        if self.phase == "BLIND_WON":
            if action == "left":
                self.upg_cur = (self.upg_cur - 1) % len(self.jokers)
                self.sfx.play("select")
            elif action == "right":
                self.upg_cur = (self.upg_cur + 1) % len(self.jokers)
                self.sfx.play("select")
            elif action in ("1", "2", "3"):
                self.upg_cur = int(action) - 1
                self._next_blind()
                self.sfx.play("boost")
            elif action in ("space", "enter", "action"):
                self._next_blind()
                self.sfx.play("boost")
            return

        if self.phase == "LOST":
            if action in ("space", "enter", "action"):
                self._new_run()
                self.sfx.play("select")
            return

        if action == "left":
            if self.hand:
                self.cur = (self.cur - 1) % len(self.hand)
                self.sfx.play("select")
        elif action == "right":
            if self.hand:
                self.cur = (self.cur + 1) % len(self.hand)
                self.sfx.play("select")
        elif action in ("up", "jump"):
            if self.hand:
                if self.cur in self.selected:
                    self.selected.remove(self.cur)
                    self.sfx.play("select")
                elif len(self.selected) < 5:
                    self.selected.add(self.cur)
                    self.sfx.play("jump")
                else:
                    self.banner = "MAX 5 CARDS PER HAND!"
                    self.banner_key = "warn"
                    self.sfx.play("select")
        elif action in ("1", "2", "3", "4", "5", "6", "7"):
            idx = int(action) - 1
            if idx < len(self.hand):
                self.cur = idx
                if idx in self.selected:
                    self.selected.remove(idx)
                    self.sfx.play("select")
                elif len(self.selected) < 5:
                    self.selected.add(idx)
                    self.sfx.play("jump")
                else:
                    self.banner = "MAX 5 CARDS PER HAND!"
                    self.banner_key = "warn"
                    self.sfx.play("select")
        elif action in ("space", "enter"):
            self._play_selected()
        elif action in ("down", "slow"):
            self._discard_selected()
        elif action == "action":
            self.sort_by_suit = not self.sort_by_suit
            sel_cards = [self.hand[i] for i in self.selected if i < len(self.hand)]
            self._sort_hand()
            self.selected = {i for i, c in enumerate(self.hand) if c in sel_cards}
            mode = "BY SUIT" if self.sort_by_suit else "BY RANK"
            self.banner = f"HAND SORTED {mode}!"
            self.banner_key = "accent2"
            self._log(f"SORTED HAND {mode}", "muted")
            self.sfx.play("select")

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
        self.joker_flash_t = max(0.0, self.joker_flash_t - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.particles:
            w, h = self.w, self.h
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 0 <= p[1] < h
            ]
        if self.popups:
            self.popups = [
                [p[0], p[1] - 2.0 * dt, p[2], p[3], p[4] - dt, p[5]]
                for p in self.popups if p[4] - dt > 0
            ]

    def _encode_rows(self, ch_buf, fg_buf, bg_buf, use_color):
        if not use_color:
            return ["".join(row) for row in ch_buf]
        afg = self._ansi_fg
        abg = self._ansi_bg
        rows = []
        for r in range(self.h):
            rch = ch_buf[r]
            rfg = fg_buf[r]
            rbg = bg_buf[r]
            out = []
            cur_fg = None
            cur_bg = None
            for c in range(self.w):
                fg = rfg[c]
                bg = rbg[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg and bg != cur_bg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_fg};{s_bg}m")
                    elif fg != cur_fg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        out.append(f"\x1b[{s_fg}m")
                    elif bg != cur_bg:
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_bg}m")
                    cur_fg = fg
                    cur_bg = bg
                out.append(rch[c])
            out.append("\x1b[0m")
            rows.append("".join(out))
        if len(afg) > 512:
            afg.clear()
        if len(abg) > 512:
            abg.clear()
        return rows

    def render(self, use_color):
        w, h = self.w, self.h
        pal = self._pal
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_buf[r][c] = ch
                fg_buf[r][c] = fg
                if bg is not None:
                    bg_buf[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                c += sh_x
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            row_c = ch_buf[r]
            row_f = fg_buf[r]
            row_b = bg_buf[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                row_c[cc] = ch
                row_f[cc] = fg
                if bg is not None:
                    row_b[cc] = bg

        def draw_box(r0, c0, bw, bh, title, bfg, fill_bg, title_fg=None):
            if bw < 2 or bh < 2:
                return
            put_str(r0, c0, "╭" + "─" * (bw - 2) + "╮", bfg, fill_bg)
            for rr in range(r0 + 1, r0 + bh - 1):
                if 0 <= rr < h:
                    put_str(rr, c0, "│" + " " * (bw - 2) + "│", bfg, fill_bg)
            put_str(r0 + bh - 1, c0, "╰" + "─" * (bw - 2) + "╯", bfg, fill_bg)
            if title:
                t_s = f" {title} "[: max(0, bw - 4)]
                put_str(r0, c0 + 2, t_s, title_fg or bfg, fill_bg)

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        mid = stage_w // 2
        sel_cards = [self.hand[i] for i in sorted(self.selected) if i < len(self.hand)]
        hname, chips, mult, tot = _score_pipeline(sel_cards, self.jokers, self.debuff_suit)
        pct = min(1.0, self.blind_score / max(1, self.target))
        lethal = sel_cards and (self.blind_score + tot >= self.target)
        flame_ch = ("✦", "▲", "✧")[int(self.t * 8.0) % 3]

        # Row 0: Sanctum Header
        b_tag = f" ({self.boss_desc})" if self.boss_desc else ""
        put_str(0, 2, f"INFERNAL SANCTUM · ANTE {self.ante} · {self.boss_name}{b_tag}"[: stage_w - 22], pal["bad"] if self.blind_idx == 2 else pal["accent"], pal["bg2"])
        hd_s = f"HANDS:{self.hands_left}  DISC:{self.discards_left}"
        put_str(0, max(2, stage_w - len(hd_s) - 2), hd_s, pal["gold"], pal["bg2"], max_x=stage_w - 1)

        if h >= 26:
            # --- FULL-SCREEN INFERNAL VELVET POKER SANCTUM (160x40 / 240x56) ---
            # 1. Dramatic Blind Boss Banner & Progress Bar (Rows 2..5)
            bw_pl = min(stage_w - 8, 86)
            bx_pl = mid - bw_pl // 2
            boss_c = pal["bad"] if self.blind_idx == 2 else pal["gold"]
            boss_hdr = f"{flame_ch} ANTE {self.ante} · {self.boss_name}{b_tag} · TARGET {self.target:,} PTS {flame_ch}"
            draw_box(2, bx_pl, bw_pl, 4, boss_hdr, boss_c, pal["bg2"], boss_c)
            bar_w = max(14, bw_pl - 28)
            bf = int(round(pct * bar_w))
            sc_l = f"SCORE {self.blind_score:>6,}/{self.target:<6,} "
            put_str(3, bx_pl + 2, sc_l, pal["text"], pal["bg2"])
            put_str(3, bx_pl + 2 + len(sc_l), ("█" * bf) + ("░" * (bar_w - bf)), pal["good"] if pct >= 1.0 else pal["warn"], pal["bg2"])
            put_str(4, bx_pl + 2, (f"BOSS CURSE: ALL {self.debuff_suit} CARDS GIVE 0 CHIPS!" if self.debuff_suit else f"HANDS: {'●' * self.hands_left}{'○' * (4 - self.hands_left)}   DISCARDS: {'●' * self.discards_left}{'○' * (3 - self.discards_left)}   DECK: {len(self.deck)} LEFT")[: bw_pl - 4], pal["bad"] if self.debuff_suit else pal["muted"], pal["bg2"])

            # 2. Glowing Joker Relic Plaques on Upper Velvet Shelf (Rows 7..12)
            jw = min(23, max(16, (stage_w - 18) // 3))
            jgap = 4
            jtot = 3 * jw + 2 * jgap
            jx0 = max(3, mid - jtot // 2)
            j_flash = self.joker_flash_t > 0
            j_styles = [
                (pal["accent2"], pal["chip_bg"], "STAGE 1: CHIPS", "+25 CHIPS UPG"),
                (pal["bad"],     pal["mult_bg"], "STAGE 2: MULT",  "+5 MULT UPG"),
                (pal["gold"],    pal["gold_bg"], "STAGE 3: X-MULT","+0.5x UPG"),
            ]
            for ji, (jt, _, jlbl, jname) in enumerate(self.jokers):
                jx = jx0 + ji * (jw + jgap)
                jfg, jbg, jsub, jupg = j_styles[ji]
                is_upg = (self.phase == "BLIND_WON" and ji == self.upg_cur)
                bdr = pal["gold"] if (is_upg or j_flash) else jfg
                bgc = pal["gold_bg"] if is_upg else jbg
                title_j = f"{'▸' if is_upg else ' '}[{ji + 1}] {jname}"
                draw_box(7, jx, jw, 5, title_j, bdr, bgc, pal["gold"] if is_upg else jfg)
                put_str(8, jx + 2, f"✦ {jlbl} ✦"[: jw - 4].center(jw - 4), pal["text"] if (is_upg or j_flash) else jfg, bgc)
                put_str(9, jx + 2, (f"▲ {jupg} ▲" if is_upg else jsub)[: jw - 4].center(jw - 4), pal["gold"] if is_upg else pal["muted"], bgc)
                put_str(10, jx + 2, ("PRESS [Space]!" if is_upg else ("TRIGGERING!" if j_flash else "ACTIVE RELIC"))[: jw - 4].center(jw - 4), pal["good"] if is_upg else (pal["gold"] if j_flash else pal["muted"]), bgc)
                if ji < 2:
                    put_str(9, jx + jw, "══▶ ", pal["gold"] if j_flash else pal["rail_fg"])

            # 3. Dramatic Chips x Mult Fire Counter Plaque (vertically balanced above cards!)
            base_r = h - 3 - 7
            eng_r = max(14, min(base_r - 9, 14 + (h - 32) // 3)) if h >= 34 else 14
            if sel_cards:
                t_hand = f"  {hname:^11s}  "
                t_chip = f"  {chips:>5d} CHIPS  "
                t_x    = f" {flame_ch} × {flame_ch} "
                t_mult = f"  {mult:>5g} MULT  "
                t_eq   = f"  = {tot:>7,} PTS  "
                tot_l = len(t_hand) + len(t_chip) + len(t_x) + len(t_mult) + len(t_eq) + 2
                ex = max(3, mid - tot_l // 2)
                fire_c = pal["gold"] if lethal else pal["accent"]
                draw_box(eng_r, max(3, ex - 2), min(stage_w - 6, tot_l + 4), 4, "✦ LETHAL HAND — BLIND CRUSHED! ✦" if lethal else "LIVE SCORING PIPELINE", fire_c, pal["bg2"], fire_c)
                rx_p = ex
                put_str(eng_r + 1, rx_p, t_hand, pal["text"], pal["panel"])
                rx_p += len(t_hand) + 1
                put_str(eng_r + 1, rx_p, t_chip, pal["accent2"], pal["chip_bg"])
                rx_p += len(t_chip)
                put_str(eng_r + 1, rx_p, t_x, pal["gold"], pal["bg2"])
                rx_p += len(t_x)
                put_str(eng_r + 1, rx_p, t_mult, pal["bad"], pal["mult_bg"])
                rx_p += len(t_mult)
                put_str(eng_r + 1, rx_p, t_eq, pal["gold"], pal["gold_bg"])
                sub_p = f"SELECTED {len(sel_cards)}/5 CARDS · PRESS [Space/Enter] TO SCORE · [↓/c] TO DISCARD"
                put_str(eng_r + 2, max(4, mid - len(sub_p) // 2), sub_p[: stage_w - 8], pal["good"] if lethal else pal["muted"], pal["bg2"])
            else:
                box_w = min(stage_w - 8, 72)
                draw_box(eng_r, mid - box_w // 2, box_w, 4, "SCORING FIRE ENGINE", pal["border"], pal["bg2"], pal["accent"])
                msg = self.last_play_txt if self.last_play_txt else f"PICK 1..5 CARDS WITH [1-7] OR [↑] TO IGNITE CHIPS × MULT!"
                put_str(eng_r + 1, max(4, mid - len(msg) // 2), msg[: box_w - 4], pal["gold"], pal["bg2"])
                s2 = f"SORT: {'SUIT' if self.sort_by_suit else 'RANK'} ([e] TOGGLE) · NEED {max(0, self.target - self.blind_score):,} MORE PTS"
                put_str(eng_r + 2, max(4, mid - len(s2) // 2), s2[: box_w - 4], pal["muted"], pal["bg2"])

            # 4. HUGE 7-ROW PIPPED PLAYING CARDS WITH PHYSICAL SELECTION LIFT!
            cw = 11 if stage_w >= 96 else 9
            ch_h = 7
            gap = 2 if stage_w >= 88 else 1
            n_cards = len(self.hand)
            tot_cw = max(cw, n_cards * cw + max(0, n_cards - 1) * gap)
            if tot_cw > stage_w - 6:
                cw, gap = 9, 1
                tot_cw = max(cw, n_cards * cw + max(0, n_cards - 1) * gap)
            x0 = max(3, mid - tot_cw // 2)
            base_r = h - 3 - ch_h
            pop_lift = 3 if (base_r - (eng_r + 4) >= 4) else 2
            inner_w = cw - 2

            for i, (rk, su) in enumerate(self.hand):
                cx = x0 + i * (cw + gap)
                is_sel = i in self.selected
                is_cur = (i == self.cur and self.phase == "PLAY")
                is_debuff = (self.debuff_suit == su)
                cr = max(eng_r + 5, base_r - (pop_lift if is_sel else 0))

                if is_sel and cr - 1 > eng_r + 3:
                    put_str(cr - 1, cx, "★ PLAY ★".center(cw)[:cw], pal["gold"], pal["gold_bg"])
                elif is_debuff and cr - 1 > eng_r + 3:
                    put_str(cr - 1, cx, "DEBUFFED".center(cw)[:cw], pal["bad"], pal["bg2"])

                is_red = su in ("♥", "♦")
                if is_debuff:
                    fg_c, bdr, bg_c = pal["card_dim"], pal["bad"], pal["card_deb_bg"]
                else:
                    fg_c = pal["card_red"] if is_red else pal["card_blk"]
                    bdr = pal["gold"] if is_cur else (pal["warn"] if is_sel else pal["muted"])
                    bg_c = pal["card_sel_bg"] if is_sel else pal["card_ivory"]

                put_str(cr, cx, "╭" + "─" * inner_w + "╮", bdr, bg_c, shake=True)
                pips_rows = _card_pips_5x7(rk, su, inner_w)
                # Row 5 bottom line: chip value on left, corner rank on right
                ch_tag = "X0" if is_debuff else f"+{CARD_CHIPS[rk]}c"
                rk_tag = f"{rk}{su}"
                pad_sp = max(0, inner_w - len(ch_tag) - len(rk_tag))
                pips_rows[4] = (ch_tag + " " * pad_sp + rk_tag)[:inner_w]

                for ri, pr_txt in enumerate(pips_rows):
                    put(cr + 1 + ri, cx, "│", bdr, bg_c, shake=True)
                    row_fg = (pal["card_dim"] if is_debuff else pal["chip_bg"]) if ri == 4 and is_debuff else fg_c
                    put_str(cr + 1 + ri, cx + 1, pr_txt, row_fg, bg_c, shake=True)
                    put(cr + 1 + ri, cx + cw - 1, "│", bdr, bg_c, shake=True)
                put_str(cr + ch_h - 1, cx, "╰" + "─" * inner_w + "╯", bdr, bg_c, shake=True)

                # Key index & active cursor below card base
                foot_r = h - 3
                key_lbl = f"▲[{i + 1}]▲".center(cw)[:cw] if is_cur else f"[{i + 1}]".center(cw)[:cw]
                put_str(foot_r, cx, key_lbl, pal["gold"] if is_cur else (pal["warn"] if is_sel else pal["muted"]))

            # Banner at bottom of stage
            btxt = self.banner[: stage_w - 6]
            put_str(h - 2, max(3, mid - len(btxt) // 2), btxt, pal.get(self.banner_key, pal["gold"]), max_x=stage_w - 2)
        else:
            # --- COMPACT MODE (80x20 .. 109x25) ---
            put_str(2, 2, f"ANTE {self.ante} · {self.boss_name}{b_tag}: {self.blind_score}/{self.target} PTS"[: stage_w - 4], pal["gold"])
            jx = 2
            for ji, (_, _, jlbl, _) in enumerate(self.jokers):
                is_upg = (self.phase == "BLIND_WON" and ji == self.upg_cur)
                tok = f"▸[{ji + 1}]{jlbl}◂" if is_upg else f"[{ji + 1}:{jlbl}]"
                put_str(3, jx, tok, pal["gold"] if is_upg else pal["accent2"], pal["gold_bg"] if is_upg else pal["bg2"], max_x=stage_w - 2)
                jx += len(tok) + 2

            if sel_cards:
                eng_s = f"{hname}: {chips}c × {mult:g}m = {tot:,} PTS"
                put_str(5, max(2, mid - len(eng_s) // 2), eng_s, pal["gold"], pal["gold_bg"])
            else:
                put_str(5, 2, (self.last_play_txt or "PICK 1..5 CARDS WITH [1-7] OR [↑] -> [Space] PLAY")[: stage_w - 4], pal["text"])

            cw, gap = 7, 1
            n_cards = len(self.hand)
            x0 = max(2, mid - (n_cards * (cw + gap) - gap) // 2)
            for i, (rk, su) in enumerate(self.hand):
                cx = x0 + i * (cw + gap)
                is_sel = i in self.selected
                is_cur = (i == self.cur and self.phase == "PLAY")
                is_deb = (self.debuff_suit == su)
                cr = 8 if is_sel else 10
                is_red = su in ("♥", "♦")
                fg_c = pal["card_dim"] if is_deb else (pal["card_red"] if is_red else pal["card_blk"])
                bg_c = pal["card_deb_bg"] if is_deb else (pal["card_sel_bg"] if is_sel else pal["card_ivory"])
                bdr = pal["gold"] if is_cur else pal["muted"]
                put_str(cr, cx, "╭─────╮", bdr, bg_c)
                put_str(cr + 1, cx, f"│{rk+su:^5s}│", fg_c, bg_c)
                put_str(cr + 2, cx, f"│{'X0' if is_deb else '+'+str(CARD_CHIPS[rk])+'c':^5s}│", fg_c, bg_c)
                put_str(cr + 3, cx, "╰─────╯", bdr, bg_c)
                put_str(15, cx, f"{'▲' if is_cur else ' '}[{i + 1}]{'▲' if is_cur else ' '}", pal["gold"] if is_cur else pal["muted"])
            for li, (ltxt, lkey) in enumerate(self.log_lines[-2:]):
                if 16 + li < h - 1:
                    put_str(16 + li, 2, f"› {ltxt}"[: stage_w - 4], pal.get(lkey, pal["muted"]))
            put_str(h - 1, 2, self.banner[: stage_w - 4], pal.get(self.banner_key, pal["gold"]))

        # --- RIGHT COMMAND HUD & PERSISTENT EVENT LOG (wide >= 110) ---
        if wide:
            hx = stage_w + 2
            hw = w - hx - 1
            put_str(0, hx, "SANCTUM LEDGER"[:hw], pal["gold"], pal["bg2"])
            put_str(1, hx, f"ANTE {self.ante} · {self.boss_name}"[:hw], pal["bad"] if self.blind_idx == 2 else pal["accent"], pal["panel"])

            if self.delta_t > 0:
                put_str(3, hx, f"★ {self.delta_text}"[:hw].ljust(hw), pal.get(self.delta_key, pal["gold"]), pal["gold_bg"])
            else:
                put_str(3, hx, f"PHASE: {self.phase}"[:hw], pal["good"] if self.phase == "BLIND_WON" else pal["text"], pal["panel"])

            put_str(5, hx, f"BLIND PTS  {self.blind_score:>8,}"[:hw], pal["gold"], pal["panel"])
            put_str(6, hx, f"TARGET     {self.target:>8,}"[:hw], pal["warn"], pal["panel"])
            put_str(7, hx, f"HANDS      {'●' * self.hands_left + '○' * max(0, 4 - self.hands_left):>8s}"[:hw], pal["accent2"], pal["panel"])
            put_str(8, hx, f"DISCARDS   {'●' * self.discards_left + '○' * max(0, 3 - self.discards_left):>8s}"[:hw], pal["bad"], pal["panel"])
            put_str(9, hx, f"RUN TOTAL  {self.total_run_score:>8,}"[:hw], pal["good"], pal["panel"])
            put_str(10, hx, f"BEST PEAK  {self.best:>8,}"[:hw], pal["text"], pal["panel"])

            # Poker Hand Rank Table (live highlights currently previewed hand!)
            put_str(12, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(13, hx, "HAND RANKS (BASE C × M)"[:hw], pal["accent"], pal["panel"])
            for hi, hn in enumerate(HAND_ORDER):
                rr = 14 + hi
                if rr >= h - 11:
                    break
                bc, bm = HAND_BASE[hn]
                active_h = (sel_cards and hn == hname)
                line_h = f"{'▸' if active_h else ' '}{hn:<11s} {bc:>3d}c × {bm}m"
                put_str(rr, hx, line_h[:hw].ljust(hw), pal["gold"] if active_h else pal["muted"], pal["gold_bg"] if active_h else pal["panel"])

            # Persistent Event Log (8 lines!)
            log_r = min(h - 11, 24)
            if log_r + 3 < h:
                put_str(log_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(log_r + 1, hx, "SANCTUM EVENT LOG"[:hw], pal["accent"], pal["panel"])
                max_ev = min(8, h - log_r - 3)
                for i, (ltxt, lkey) in enumerate(self.log_lines[-max_ev:]):
                    put_str(log_r + 2 + i, hx, f"› {ltxt}"[:hw], pal.get(lkey, pal["text"]), pal["panel"])

        # Particles & Popups
        for px, py, _, _, ch, ttl, mttl, c0, c1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _mix(c0, c1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, key, ttl, mttl in self.popups:
            pr = max(1, min(h - 2, int(round(py))))
            pc = max(2, min(stage_w - len(txt) - 2, int(round(px)) - len(txt) // 2))
            put_str(pr, pc, txt, pal.get(key, pal["gold"]), pal["bg2"])

        # Centered Help & Symbol Legend Overlay
        if self.show_help:
            ow = min(w - 4, 70)
            oh = min(h - 2, 18)
            ox = (w - ow) // 2
            oy = (h - oh) // 2
            draw_box(oy, ox, ow, oh, "DEVIL'S ANTE · INFERNAL POKER GUIDE", pal["gold"], pal["panel"], pal["gold"])
            lines = [
                ("GOAL: Beat each Blind Target in 4 Hands using Poker + Joker Relics!", pal["text"]),
                ("SCORING PIPELINE (LEFT TO RIGHT):", pal["accent"]),
                ("  1) Base Hand (Chips × Mult) + Scoring Card Chips (2..10, JQK=10, A=11)", pal["text"]),
                ("  2) THE FOOL (+Chips) -> CRIMSON IMP (+Mult) -> HELL CROWN (×Mult)", pal["gold"]),
                ("  3) Boss Blinds (3rd Blind per Ante) DEBUFF one entire suit (0 chips)!", pal["bad"]),
                ("BLIND VICTORY REWARD:", pal["accent"]),
                ("  After beating any Blind, upgrade one of your 3 Joker Relics!", pal["good"]),
                ("CONTROLS:", pal["accent"]),
                ("  [1-7]         Direct Toggle Card #1..#7 (or Pick Joker Upgrade 1-3)", pal["text"]),
                ("  [←/→] + [↑]   Move Cursor & Select/Lift up to 5 Cards", pal["text"]),
                ("  [Space/Enter] Play Selected Hand / Confirm Joker Upgrade", pal["text"]),
                ("  [↓/c/x]       Discard Selected Cards (draw fresh replacements)", pal["text"]),
                ("  [e]           Toggle Hand Sort (By Rank <-> By Suit)", pal["text"]),
                ("  [r]           Instant New Run     [?] Close Guide", pal["text"]),
                ("Press [?], [Esc], or [Space] to return to the table.", pal["gold"]),
            ]
            for i, (txt, col) in enumerate(lines):
                if oy + 1 + i < oy + oh - 1:
                    put_str(oy + 1 + i, ox + 2, txt[: ow - 4], col, pal["panel"])

        return self._encode_rows(ch_buf, fg_buf, bg_buf, use_color)
