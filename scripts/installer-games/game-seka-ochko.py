import math
import random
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


# Authentic 36-card Soviet deck (6..A)
RANKS_36 = ("6", "7", "8", "9", "10", "J", "Q", "K", "A")
SUITS = ("♠", "♥", "♦", "♣")

# Authentic Soviet Ochko values: J=2, Q=3, K=4, A=11, 6..10=face
OCHKO_VAL = {"6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 2, "Q": 3, "K": 4, "A": 11}
SEKA_VAL = {"6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 10, "Q": 10, "K": 10, "A": 11}
BET_SIZES = (50, 100, 250, 500)

DEFAULT_THEME = {
    "key": "odessa",
    "name": "ODESSA DEN",
    "bg": (10, 20, 14),
    "bg2": (15, 30, 20),
    "panel": (18, 22, 16),
    "border": (118, 92, 54),
    "text": (244, 238, 222),
    "muted": (152, 164, 144),
    "accent": (242, 198, 92),
    "accent2": (116, 214, 232),
    "good": (106, 232, 148),
    "warn": (246, 198, 78),
    "bad": (240, 88, 102),
    "gold": (255, 220, 96),
}

_TELLS_WEAK = (
    "Sweats, adjusts collar...",
    "Glances twice at his hole cards",
    "Taps brass lighter nervously",
    "Clears throat, stares at pot",
)
_TELLS_MID = (
    "Narrows eyes under lamp haze",
    "Rolls a silver chip on knuckles",
    "Tilts cap, studies your face",
    "Leans back in silence",
)
_TELLS_STRONG = (
    "Smirks, slides chips effortlessly",
    "Stone-cold stare, dead still",
    "Whistles an Odessa tune softly",
    "Rests hands calmly on the baize",
)

_SENTINEL = object()


def _ochko_score(cards):
    """Returns (points, is_golden_22). Golden 22 = A+A on opening 2 cards."""
    if len(cards) == 2 and cards[0][0] == "A" and cards[1][0] == "A":
        return 22, True
    return sum(OCHKO_VAL[r] for r, _ in cards), False


def _seka_score(cards):
    """3-card Seka evaluator with 6♠ as Joker (+11 / wild for trips & suits)."""
    has_joker = ("6", "♠") in cards
    regular = [c for c in cards if c != ("6", "♠")]

    r_cnt = {}
    for r, _ in regular:
        r_cnt[r] = r_cnt.get(r, 0) + 1
    if regular:
        top_r, top_c = max(r_cnt.items(), key=lambda kv: (kv[1], RANKS_36.index(kv[0])))
        if top_c == 3 or (top_c == 2 and has_joker):
            if top_r == "A":
                return (34 if has_joker else 33), ("3 ACES+6♠!" if has_joker else "3 ACES!")
            return (32, f"TRIPS {top_r}" + ("+6♠" if has_joker else ""))

    suit_sums = {s: 0 for s in SUITS}
    for r, s in regular:
        suit_sums[s] += SEKA_VAL[r]
    best_s = max(suit_sums, key=suit_sums.get)
    best_suit = suit_sums[best_s] + (11 if has_joker else 0)

    aces = sum(1 for r, _ in regular if r == "A") + (1 if has_joker else 0)
    if aces >= 2 and best_suit < 22:
        return 22, "2 ACES (22)"

    jtag = "+6♠" if has_joker else ""
    return best_suit, f"{best_suit} PTS ({best_s}{jtag})"


def _build_card_9x7(rk, su, is_joker=False):
    """Build 5 inner rows (each exactly 7 chars wide) for a HUGE 9x7 card."""
    tl = f"{rk}{su}".ljust(7)
    br = f"{su}{rk}".rjust(7)
    if is_joker:
        return (
            f"{rk}{su}   ★ ",
            " ★ JKR ★ ",  # trimmed below
            "  6♠+11 ",
            " ✦WILD✦ ",
            f" ★   {su}{rk}",
        )
    if rk == "6":
        mid = (f"  {su} {su}  ", f"  {su} {su}  ", f"  {su} {su}  ")
    elif rk == "7":
        mid = (f"  {su} {su}  ", f"  {su}{su}{su}  ", f"  {su} {su}  ")
    elif rk == "8":
        mid = (f"  {su}{su}{su}  ", f"  {su} {su}  ", f"  {su}{su}{su}  ")
    elif rk == "9":
        mid = (f" {su} {su} {su} ", f"  {su} {su}  ", f" {su} {su} {su} ")
    elif rk == "10":
        mid = (f" {su} {su} {su} ", f" {su}{su} {su}{su} ", f" {su} {su} {su} ")
    elif rk == "J":
        mid = (" ╭─J─╮ ", f" │ {su} │ ", " ╰───╯ ")
    elif rk == "Q":
        mid = (" ✦ Q ✦ ", f" ◇ {su} ◇ ", " ✦───✦ ")
    elif rk == "K":
        mid = (" ▲ K ▲ ", f" ═ {su} ═ ", " ▼───▼ ")
    else:  # Ace
        mid = (" ╭───╮ ", f" │ {su} │ ", " ╰───╯ ")
    return (tl[:7], mid[0][:7], mid[1][:7], mid[2][:7], br[-7:])


def _build_card_7x5(rk, su, is_joker=False):
    """Build 3 inner rows (each 5 chars wide) for medium 7x5 card."""
    tl = f"{rk}{su}".ljust(5)[:5]
    br = f"{su}{rk}".rjust(5)[-5:]
    if is_joker:
        return (tl, "★JKR★", br)
    if rk == "A":
        return (tl, f"◈ {su} ◈", br)
    if rk in ("J", "Q", "K"):
        return (tl, f"◆{rk}{su}◆", br)
    return (tl, f" {su} {su} ", br)


class Game:
    V2_KEYS = True
    TITLE = "ODESSA CARD DEN · SEKA & OCHKO"
    CONTROLS = "[Space/Enter] Карта/Взять · [↓] Стоп/Вскрыть · [↑] Втёмную · [1-4] Ставка · [c] Режим · [r] Рестарт · [?] Правила"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.size_idx = 1  # 100 CR
        self.mode = "OCHKO"  # OCHKO | SEKA
        self.hands_played = 0
        self.wins = 0
        self.svara_wins = 0
        self.gold22_hits = 0
        self.rebuy_count = 0

        self.deck = []
        self.player = []
        self.rival = []
        self.bet = BET_SIZES[self.size_idx]
        self.pot = 0
        self.svara_count = 0
        self.in_dark = False
        self.folded_reveal = False
        # OCHKO: PLAY | NATURAL | DONE ; SEKA: DARK | BET | SVARA_SHOW | DONE
        self.phase = "PLAY"
        self.rival_tell = ""
        self.banner = ""
        self.banner_rgb = self.theme["accent2"]
        self.delta_val = 0
        self.delta_t = 0.0

        self.log_lines = []  # [(text, rgb), ...]
        self.show_help = False
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.crashed_after_done = False
        self.crash_timer = 0.0

        self.t = 0.0
        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.bloom_rgb = self.theme["gold"]
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        self._rebuild_bg()
        self._log("Entered Odessa Card Den · 1000 CR", self.theme["gold"])
        self._deal(initial=True)

    def _log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.theme["text"]
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 16:
            self.log_lines = self.log_lines[-16:]

    def _flash_delta(self, amount):
        if amount != 0:
            self.delta_val = amount
            self.delta_t = 2.4

    def _update_colors(self):
        th = self.theme
        # Blend live theme with Odessa table nuance so [t] live-rethemes visibly
        self.c_wall = _rgb(th["bg"])
        self.c_hud_bg = _rgb(th["panel"])
        self.c_panel_bg = _rgb(th["bg2"])
        self.c_border = _rgb(th["border"])
        self.c_wood = _lerp_rgb(th["border"], (122, 74, 38), 0.32)
        self.c_wood_bg = _lerp_rgb(th["bg"], (46, 26, 14), 0.30)
        # Baize felt derived from live theme so Neon/Obsidian/MonteCarlo all transform
        self.c_felt0 = _lerp_rgb(th["bg"], (12, 34, 22), 0.35)
        self.c_felt1 = _lerp_rgb(th["bg2"], (18, 48, 30), 0.38)
        self.c_felt2 = _lerp_rgb(th["panel"], (24, 62, 38), 0.40)
        self.c_felt3 = _lerp_rgb(th["panel"], (34, 78, 48), 0.42)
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
        hud_w = max(30, min(44, int(w * 0.28))) if wide else 0
        stage_w = (w - hud_w) if wide else w
        return wide, stage_w, hud_w

    def _rebuild_bg(self):
        self._update_colors()
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[self.c_muted] * w for _ in range(h)]
        bg_bg = [[self.c_wall] * w for _ in range(h)]

        # Top header & bottom controls bars
        for c in range(w):
            bg_bg[0][c] = self.c_hud_bg
            bg_bg[h - 1][c] = self.c_hud_bg

        # Quantized lamp-lit Odessa card table inside Main Stage (rows 1..h-2, cols 0..stage_w-1)
        tx0, ty0 = 1, 1
        tx1, ty1 = stage_w - 2, h - 2
        cx = (tx0 + tx1) * 0.5
        cy = (ty0 + ty1) * 0.48
        rx = max(8.0, (tx1 - tx0) * 0.52)
        ry = max(4.0, (ty1 - ty0) * 0.54)
        bands = (self.c_felt3, self.c_felt2, self.c_felt1, self.c_felt0)

        for r in range(ty0, ty1 + 1):
            dy = (r - cy) / ry
            dy2 = dy * dy
            row_bg = bg_bg[r]
            row_ch = bg_ch[r]
            row_fg = bg_fg[r]
            for c in range(tx0, tx1 + 1):
                if r == ty0 or r == ty1 or c == tx0 or c == tx1:
                    row_bg[c] = self.c_wood_bg
                    row_fg[c] = self.c_wood
                    if r == ty0 and c == tx0:
                        row_ch[c] = "╔"
                    elif r == ty0 and c == tx1:
                        row_ch[c] = "╗"
                    elif r == ty1 and c == tx0:
                        row_ch[c] = "╚"
                    elif r == ty1 and c == tx1:
                        row_ch[c] = "╝"
                    elif r == ty0 or r == ty1:
                        row_ch[c] = "═"
                    else:
                        row_ch[c] = "║"
                else:
                    dx = (c - cx) / rx
                    d2 = dx * dx + dy2
                    if d2 < 0.18:
                        row_bg[c] = bands[0]
                    elif d2 < 0.44:
                        row_bg[c] = bands[1]
                    elif d2 < 0.78:
                        row_bg[c] = bands[2]
                    else:
                        row_bg[c] = bands[3]

        # Decorative brass corner studs & overhead lamp fixture on large tables
        if tx1 - tx0 > 24 and ty1 - ty0 > 12:
            for cr, cc in ((ty0 + 1, tx0 + 2), (ty0 + 1, tx1 - 2), (ty1 - 1, tx0 + 2), (ty1 - 1, tx1 - 2)):
                bg_ch[cr][cc] = "◈"
                bg_fg[cr][cc] = self.c_border
            # Subtle brass rail inlays along horizontal wood border
            mid_c = (tx0 + tx1) // 2
            lamp = "══◈ ODESSA UNDERGROUND TABLE ◈══"
            lx = max(tx0 + 2, mid_c - len(lamp) // 2)
            for i, ch in enumerate(lamp):
                if lx + i < tx1 - 1:
                    bg_ch[ty0][lx + i] = ch
                    bg_fg[ty0][lx + i] = self.c_gold

        # Right Command HUD & Event Log panel
        if wide and hud_w >= 26:
            px0 = stage_w
            px1 = w - 1
            for r in range(1, h - 1):
                for c in range(px0, px1 + 1):
                    bg_bg[r][c] = self.c_panel_bg
                bg_ch[r][px0] = "│"
                bg_fg[r][px0] = self.c_border
                bg_ch[r][px1] = "│"
                bg_fg[r][px1] = self.c_border
            for c in range(px0 + 1, px1):
                bg_ch[1][c] = "─"
                bg_fg[1][c] = self.c_border
                bg_ch[h - 2][c] = "─"
                bg_fg[h - 2][c] = self.c_border
            bg_ch[1][px0], bg_fg[1][px0] = "╭", self.c_border
            bg_ch[1][px1], bg_fg[1][px1] = "╮", self.c_border
            bg_ch[h - 2][px0], bg_fg[h - 2][px0] = "╰", self.c_border
            bg_ch[h - 2][px1], bg_fg[h - 2][px1] = "╯", self.c_border

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _sparks(self, count, rgb0, rgb1):
        _, stage_w, _ = self._layout_metrics()
        # Spawn sparks safely along the table rim & pot zone, avoiding card text centers
        cx = stage_w * 0.5
        cy = self.h * 0.5
        for _ in range(count):
            ang = random.uniform(0.0, math.tau)
            dist_x = random.uniform(stage_w * 0.22, stage_w * 0.42)
            dist_y = random.uniform(self.h * 0.14, self.h * 0.34)
            px = max(3.0, min(stage_w - 4.0, cx + math.cos(ang) * dist_x))
            py = max(3.0, min(self.h - 4.0, cy + math.sin(ang) * dist_y))
            ttl = random.uniform(0.26, 0.58)
            self.particles.append([
                px, py,
                math.cos(ang) * random.uniform(6.0, 14.0),
                math.sin(ang) * random.uniform(2.5, 5.5),
                random.choice(("✦", "✧", "★", "·", "◈")),
                ttl, ttl, _rgb(rgb0), _rgb(rgb1),
            ])

    def _fresh_deck(self):
        self.deck = [(r, s) for r in RANKS_36 for s in SUITS]
        random.shuffle(self.deck)

    def _pick_rival_tell(self):
        if self.mode == "OCHKO":
            up_r, _ = self.rival[0]
            v = OCHKO_VAL[up_r]
            if v >= 10:
                self.rival_tell = "Banker shows heavy card — steady hands"
            elif v <= 4:
                self.rival_tell = "Banker shows court card — calculating"
            else:
                self.rival_tell = "Banker slides shoe onto the cloth"
        else:
            r_sc, _ = _seka_score(self.rival)
            if r_sc >= 27:
                self.rival_tell = random.choice(_TELLS_STRONG)
            elif r_sc >= 19:
                self.rival_tell = random.choice(_TELLS_MID)
            else:
                self.rival_tell = random.choice(_TELLS_WEAK)

    def _ensure_bankroll(self, min_needed):
        if self.bankroll < min_needed:
            self.rebuy_count += 1
            self.bankroll += 1000
            self._flash_delta(1000)
            self._log(f"HOUSE CREDIT #{self.rebuy_count}: +1000 CR", self.c_warn)
            self.border_flash = 0.30
            self.border_flash_col = 220

    def _deal(self, keep_svara=False, initial=False):
        self.folded_reveal = False
        desired = BET_SIZES[self.size_idx]
        self._ensure_bankroll(BET_SIZES[0])
        actual_bet = min(desired, self.bankroll)
        # Snap to nearest affordable chip size
        if actual_bet < BET_SIZES[0]:
            actual_bet = BET_SIZES[0]
        self._fresh_deck()

        if not keep_svara:
            self.svara_count = 0
            self.pot = 0

        self.bet = actual_bet
        self.hands_played += 1

        if self.mode == "OCHKO":
            self.bankroll -= self.bet
            self.pot = self.bet * 2
            self.player = [self.deck.pop(), self.deck.pop()]
            self.rival = [self.deck.pop(), self.deck.pop()]
            self.in_dark = False
            self._pick_rival_tell()
            pts, gold = _ochko_score(self.player)
            if gold:
                self.phase = "NATURAL"
                self.bloom_t = 0.50
                self.bloom_rgb = self.c_gold
                self.banner = "★ GOLDEN 22 (A+A) DEALT! [Space/Enter] REVEAL BANKER (2:1) ★"
                self.banner_rgb = self.c_gold
                if not initial:
                    self._log(f"OCHKO #{self.hands_played}: Dealt GOLDEN A+A!", self.c_gold)
            elif pts == 21:
                self.phase = "NATURAL"
                self.bloom_t = 0.35
                self.bloom_rgb = self.c_good
                self.banner = "★ NATURAL 21! [Space/Enter] REVEAL BANKER ★"
                self.banner_rgb = self.c_good
                if not initial:
                    self._log(f"OCHKO #{self.hands_played}: Dealt Natural 21!", self.c_good)
            else:
                self.phase = "PLAY"
                self.banner = f"OCHKO 21 ({pts} PTS) · [Space/Enter/↑] ЕЩЁ · [↓] ХВАТИТ · [1-4] Ставка"
                self.banner_rgb = self.c_accent2
        else:
            ante = min(self.bet, self.bankroll)
            self.bet = ante
            self.bankroll -= ante
            self.pot += ante * 2
            self.player = [self.deck.pop() for _ in range(3)]
            self.rival = [self.deck.pop() for _ in range(3)]
            self.phase = "DARK"
            self.in_dark = True
            self._pick_rival_tell()
            sv_tag = f"★ SVARA x{self.svara_count}! " if self.svara_count > 0 else ""
            self.banner = f"{sv_tag}[↑] ВТЁМНУЮ (+{ante} -> 2x) · [Space/Enter] СМОТРЕТЬ · [↓] ВСКРЫТЬ"
            self.banner_rgb = self.c_gold if self.svara_count > 0 else self.c_accent2
            if keep_svara:
                self._log(f"SVARA x{self.svara_count} SHOOTOUT! Pot {self.pot} CR", self.c_gold)

        self.score = float(self.bankroll)

    def _ochko_hit(self):
        self.player.append(self.deck.pop())
        self.sfx.play("select")
        pts, _ = _ochko_score(self.player)
        if pts > 21:
            self.phase = "DONE"
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.bloom_t = 0.28
            self.bloom_rgb = self.c_bad
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.rival_tell = "Banker sweeps the pot with a dry nod"
            self.banner = f"ПЕРЕБОР ({pts} PTS)! -{self.bet} CR · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_bad
            self._flash_delta(-self.bet)
            self._log(f"OCHKO BUST {pts} pts (-{self.bet} CR)", self.c_bad)
            self._sparks(14, self.c_bad, (160, 28, 42))
            self.sfx.play("crash")
            self.score = float(self.bankroll)
        elif pts == 21:
            self._ochko_finish()
        else:
            self.banner = f"OCHKO 21 ({pts} PTS) · [Space/Enter/↑] ЕЩЁ · [↓] ХВАТИТ"
            self.banner_rgb = self.c_accent2

    def _ochko_finish(self):
        p_pts, p_gold = _ochko_score(self.player)
        d_pts, d_gold = _ochko_score(self.rival)
        if not p_gold and not d_gold:
            while d_pts < 17 and self.deck:
                self.rival.append(self.deck.pop())
                d_pts, d_gold = _ochko_score(self.rival)

        self.phase = "DONE"
        if p_gold and d_gold:
            # Rare Double Golden 22 Push!
            self.bankroll += self.bet
            self.bloom_t = 0.45
            self.bloom_rgb = self.c_gold
            self.rival_tell = "Both hit A+A! Stunned silence at the table"
            self.banner = f"DOUBLE GOLDEN 22 (A+A vs A+A)! PUSH +{self.bet} CR · [Space/Enter] DEAL"
            self.banner_rgb = self.c_gold
            self._log("OCHKO DOUBLE GOLD 22 -> PUSH", self.c_gold)
            self.sfx.play("boost")
        elif p_gold:
            win = self.bet * 3  # bet returned + 2:1 profit
            profit = win - self.bet
            self.bankroll += win
            self.wins += 1
            self.gold22_hits += 1
            self.hitstop_t = 0.08
            self.bloom_t = 0.55
            self.bloom_rgb = self.c_gold
            self.border_flash = 0.36
            self.border_flash_col = 226
            self.rival_tell = "Banker slams fist — Golden Aces!"
            self.banner = f"★ GOLDEN 22 (A+A) 2:1! +{profit} CR · [Space/Enter] НОВАЯ РАЗДАЧА ★"
            self.banner_rgb = self.c_gold
            self._flash_delta(profit)
            self._log(f"★ GOLDEN 22 (A+A)! +{profit} CR", self.c_gold)
            self._sparks(24, self.c_gold, self.c_good)
            self.sfx.play("win")
        elif d_gold:
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.bloom_t = 0.30
            self.bloom_rgb = self.c_bad
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.rival_tell = "Banker flashes Twin Aces with a grin"
            self.banner = f"BANKER GOLDEN 22 (A+A)! -{self.bet} CR · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_bad
            self._flash_delta(-self.bet)
            self._log(f"BANKER GOLD 22 (-{self.bet} CR)", self.c_bad)
            self.sfx.play("crash")
        elif d_pts > 21 or p_pts > d_pts:
            self.bankroll += self.bet * 2
            self.wins += 1
            self.bloom_t = 0.30
            self.bloom_rgb = self.c_good
            self.border_flash = 0.24
            self.border_flash_col = 82
            why = f"BANKER BUST {d_pts}" if d_pts > 21 else f"{p_pts} vs {d_pts}"
            self.rival_tell = "Banker counts out your chips grimly"
            self.banner = f"ПОБЕДА ({why})! +{self.bet} CR · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_good
            self._flash_delta(self.bet)
            self._log(f"OCHKO WIN ({why}) +{self.bet} CR", self.c_good)
            self._sparks(16, self.c_good, self.c_gold)
            self.sfx.play("coin")
        else:
            self.shake_t = 0.18
            self.shake_mag = 1.0
            self.border_flash = 0.20
            self.border_flash_col = 196
            tie_s = f"НИЧЬЯ {p_pts}={d_pts} -> БАНКИР" if p_pts == d_pts else f"БАНКИР {d_pts} > {p_pts}"
            self.rival_tell = "Banker rakes chips toward the house"
            self.banner = f"{tie_s} (-{self.bet} CR) · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_bad
            self._flash_delta(-self.bet)
            self._log(f"OCHKO LOSS ({p_pts} vs {d_pts}) -{self.bet} CR", self.c_bad)
            self.sfx.play("crash")

        self.score = float(self.bankroll)
        self.best = max(self.best, int(self.bankroll))

    def _seka_dark_bet(self):
        amt = min(self.bet, self.bankroll)
        if amt <= 0:
            self._seka_look()
            return
        self.bankroll -= amt
        self.pot += amt * 3  # Rival must call 2x against blind dark bet!
        self.in_dark = True
        self.phase = "BET"
        self.rival_tell = "Rival grits teeth & matches 2x blind!"
        self.banner = f"DARK BET +{amt} (RIVAL 2x)! POT {self.pot} · [↑] DARK · [Space] LOOK · [↓] SHOW"
        self.banner_rgb = self.c_gold
        self._flash_delta(-amt)
        self._log(f"SEKA DARK BET -{amt} (Pot {self.pot})", self.c_warn)
        self.sfx.play("boost")
        self.score = float(self.bankroll)

    def _seka_look(self):
        self.in_dark = False
        self.phase = "BET"
        _, p_lbl = _seka_score(self.player)
        self.banner = f"РУКА: {p_lbl} · [Space/Enter/↑] РЕЙЗ +{self.bet} · [↓] ВСКРЫТЬ · [←/f] ПАС"
        self.banner_rgb = self.c_accent2
        self._log(f"SEKA LOOK: {p_lbl}", self.c_accent2)
        self.sfx.play("select")

    def _seka_raise(self):
        amt = min(self.bet, self.bankroll)
        if amt <= 0:
            self._seka_showdown()
            return
        self.bankroll -= amt
        self.pot += amt
        r_sc, r_lbl = _seka_score(self.rival)
        if r_sc < 19 and random.random() < 0.48:
            self.phase = "DONE"
            self.folded_reveal = True
            self.bankroll += self.pot
            self.wins += 1
            self.bloom_t = 0.30
            self.bloom_rgb = self.c_good
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.rival_tell = f"Folds! Shows weak {r_lbl}"
            self.banner = f"СОПЕРНИК ПАС ({r_lbl})! +{self.pot} CR · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_good
            self._flash_delta(self.pot - amt)
            self._log(f"RIVAL FOLD ({r_lbl}) +{self.pot} CR", self.c_good)
            self._sparks(16, self.c_good, self.c_gold)
            self.sfx.play("coin")
            self.score = float(self.bankroll)
            self.best = max(self.best, int(self.bankroll))
        else:
            self.pot += amt
            self.rival_tell = "Shoves matching stack — 'I see your raise!'"
            self.banner = f"RIVAL CALLS +{amt}! POT {self.pot} · [Space/↑] РЕЙЗ · [↓] ВСКРЫТЬ · [←/f] ПАС"
            self.banner_rgb = self.c_warn
            self._flash_delta(-amt)
            self._log(f"SEKA RAISE +{amt} -> Rival calls (Pot {self.pot})", self.c_warn)
            self.sfx.play("jump")
            self.score = float(self.bankroll)

    def _seka_fold(self):
        self.in_dark = False
        self.folded_reveal = True
        self.phase = "DONE"
        r_sc, r_lbl = _seka_score(self.rival)
        bluff = r_sc < 18
        if bluff:
            self.rival_tell = f"Laughs — BLUFFED with {r_lbl}!"
            self.banner = f"ПАС! СОПЕРНИК БЛЕФОВАЛ ({r_lbl}) · POT {self.pot} LOST · [Space/Enter] DEAL"
            self._log(f"FOLDED! Rival bluffed ({r_lbl})", self.c_warn)
        else:
            self.rival_tell = f"Flips strong hand: {r_lbl}"
            self.banner = f"ПАС (СОПЕРНИК: {r_lbl}) · ПОТ {self.pot} УШЁЛ · [Space/Enter] DEAL"
            self._log(f"FOLDED vs {r_lbl} (Pot {self.pot})", self.c_muted)
        self.banner_rgb = self.c_warn if bluff else self.c_bad
        self.sfx.play("deflect")

    def _seka_showdown(self):
        self.in_dark = False
        p_sc, p_lbl = _seka_score(self.player)
        r_sc, r_lbl = _seka_score(self.rival)

        if p_sc == r_sc:
            # CRITICAL FIX: Never erase cards in 0ms! Show SVARA_SHOW reveal first!
            self.svara_count += 1
            self.phase = "SVARA_SHOW"
            self.hitstop_t = 0.08
            self.bloom_t = 0.55
            self.bloom_rgb = self.c_gold
            self.border_flash = 0.36
            self.border_flash_col = 220
            self.rival_tell = f"TIE {p_sc} vs {r_sc}! 'SVARA! POT STAYS ON TABLE!'"
            self.banner = f"★ SVARA x{self.svara_count}! TIE {p_lbl} = {r_lbl} · POT {self.pot} CARRIES! [Space/Enter] SHOOTOUT ★"
            self.banner_rgb = self.c_gold
            self._log(f"★ SVARA x{self.svara_count}! Tie {p_sc}={r_sc} (Pot {self.pot})", self.c_gold)
            self._sparks(24, self.c_gold, self.c_bad)
            self.sfx.play("boost")
            return

        self.phase = "DONE"
        if p_sc > r_sc:
            self.bankroll += self.pot
            self.wins += 1
            if self.svara_count > 0:
                self.svara_wins += 1
            big = self.svara_count > 0 or p_sc >= 31
            self.hitstop_t = 0.08 if big else 0.03
            self.bloom_t = 0.48 if big else 0.28
            self.bloom_rgb = self.c_gold if big else self.c_good
            self.border_flash = 0.34 if big else 0.22
            self.border_flash_col = 226 if big else 82
            self.rival_tell = f"Mucks {r_lbl} in disgust"
            self.banner = f"ПОБЕДА В СЕКЕ ({p_lbl} > {r_lbl}) +{self.pot} CR! · [Space/Enter] DEAL"
            self.banner_rgb = self.c_gold if big else self.c_good
            self._flash_delta(self.pot)
            self._log(f"SEKA WIN {p_lbl} > {r_lbl} +{self.pot} CR", self.c_gold if big else self.c_good)
            self._sparks(22 if big else 14, self.c_gold, self.c_good)
            self.sfx.play("win" if big else "coin")
        else:
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.bloom_t = 0.28
            self.bloom_rgb = self.c_bad
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.rival_tell = f"Scoops {self.pot} CR pot with {r_lbl}!"
            self.banner = f"СОПЕРНИК ВЗЯЛ ПОТ ({r_lbl} > {p_lbl}) · [Space/Enter] НОВАЯ РАЗДАЧА"
            self.banner_rgb = self.c_bad
            self._log(f"SEKA LOSS {p_lbl} < {r_lbl} (Pot {self.pot})", self.c_bad)
            self.sfx.play("crash")

        self.score = float(self.bankroll)
        self.best = max(self.best, int(self.bankroll))

    def _reset_session(self):
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.hands_played = 0
        self.wins = 0
        self.svara_wins = 0
        self.gold22_hits = 0
        self.rebuy_count = 0
        self.svara_count = 0
        self.pot = 0
        self.delta_val = 0
        self.delta_t = 0.0
        self.particles.clear()
        self.log_lines.clear()
        self._log(f"Fresh table · 1000 CR ({self.mode})", self.c_gold)
        self._deal(initial=True)

    def _switch_mode(self):
        # Refund current in-flight stake when switching modes cleanly
        if self.phase not in ("DONE", "SVARA_SHOW") and self.pot > 0:
            refund = self.bet
            self.bankroll += refund
            self._log(f"Refunded {refund} CR on mode switch", self.c_muted)
        self.mode = "SEKA" if self.mode == "OCHKO" else "OCHKO"
        self.sfx.play("boost")
        self._log(f"Switched table -> {self.mode}", self.c_accent)
        self._deal()

    def _set_bet_size(self, idx):
        self.size_idx = idx % len(BET_SIZES)
        sz = BET_SIZES[self.size_idx]
        self.sfx.play("select")
        self._log(f"Next hand stake set: {sz} CR", self.c_accent)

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

        if action in ("1", "2", "3", "4"):
            self._set_bet_size(int(action) - 1)
            return
        if action in ("slow", "5"):
            self._switch_mode()
            return

        if self.phase == "DONE":
            if action in ("space", "enter"):
                self.sfx.play("select")
                self._deal()
            elif action == "left":
                self._set_bet_size((self.size_idx - 1) % len(BET_SIZES))
            elif action == "right":
                self._set_bet_size((self.size_idx + 1) % len(BET_SIZES))
            return

        if self.phase == "SVARA_SHOW":
            if action in ("space", "enter"):
                self.sfx.play("boost")
                self._deal(keep_svara=True)
            return

        if self.mode == "OCHKO":
            if self.phase == "NATURAL":
                if action in ("space", "enter", "down", "up", "jump"):
                    self._ochko_finish()
                return
            if action in ("space", "enter", "up", "jump"):
                self._ochko_hit()
            elif action == "down":
                self._ochko_finish()
            elif action == "left":
                self._set_bet_size((self.size_idx - 1) % len(BET_SIZES))
            elif action == "right":
                self._set_bet_size((self.size_idx + 1) % len(BET_SIZES))
        else:
            # SEKA 3K
            if self.phase == "DARK":
                if action in ("up", "jump"):
                    self._seka_dark_bet()
                elif action in ("space", "enter", "right"):
                    self._seka_look()
                elif action == "down":
                    self._seka_showdown()
                elif action in ("left", "action"):
                    self._seka_fold()
            else:
                # phase == "BET"
                if self.in_dark:
                    if action in ("up", "jump"):
                        self._seka_dark_bet()
                    elif action in ("space", "enter", "right"):
                        self._seka_look()
                    elif action == "down":
                        self._seka_showdown()
                    elif action in ("left", "action"):
                        self._seka_fold()
                else:
                    if action in ("space", "enter", "up", "jump", "right"):
                        self._seka_raise()
                    elif action == "down":
                        self._seka_showdown()
                    elif action in ("left", "action"):
                        self._seka_fold()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.particles:
            w_lim = self.w
            h_lim = self.h - 1
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1.0 <= nx < w_lim - 1 and 1.0 <= ny < h_lim:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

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

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            if shake:
                c += sh_x
            row_c = chars[r]
            row_f = fgs[r]
            row_b = bgs[r]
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

        def draw_box(r0, c0, bw, bh, title, b_fg, fill_bg):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0 + 1), r1):
                row_c, row_f, row_b = chars[rr], fgs[rr], bgs[rr]
                for cc in range(max(0, c0 + 1), c1):
                    row_c[cc] = " "
                    row_f[cc] = self.c_text
                    row_b[cc] = fill_bg
                put(rr, c0, "│", b_fg, fill_bg)
                put(rr, c1, "│", b_fg, fill_bg)
            put_str(r0, c0, "╭" + "─" * max(0, c1 - c0 - 1) + "╮", b_fg, fill_bg)
            put_str(r1, c0, "╰" + "─" * max(0, c1 - c0 - 1) + "╯", b_fg, fill_bg)
            if title and bw > 6:
                t = f" {title} "[: bw - 4]
                put_str(r0, c0 + 2, t, b_fg, fill_bg)

        def draw_card(top_r, cx, card, face_down=False, style="big", golden_glow=False, max_x=None):
            lim = stage_w - 2 if max_x is None else max_x
            if style == "big":
                cw, ch_h = 9, 7
            elif style == "med":
                cw, ch_h = 7, 5
            else:
                cw, ch_h = 5, 3
            if cx < 2 or cx + cw > lim or top_r < 2 or top_r + ch_h > h - 2:
                return

            # 1-cell drop shadow on cloth (bottom & right)
            sh_bg = _scale_rgb(self.c_felt0, 0.55)
            for rr in range(top_r + 1, min(h - 2, top_r + ch_h + 1)):
                if cx + cw < lim:
                    put(rr, cx + cw, "░", self.c_wall, sh_bg, shake=True)
            if top_r + ch_h < h - 2:
                for cc in range(cx + 1, min(lim, cx + cw + 1)):
                    put(top_r + ch_h, cc, "░", self.c_wall, sh_bg, shake=True)

            iw = cw - 2
            if face_down:
                bdr = (212, 146, 86)
                bg_c = (68, 22, 26)
                pat_fg = (178, 86, 78)
                put_str(top_r, cx, "╭" + "─" * iw + "╮", bdr, bg_c, shake=True)
                if style == "big":
                    backs = ("╱╲╱╲╱╲╱", "╲╱╭─╮╲╱", "╱╲│◈│╱╲", "╲╱╰─╯╲╱", "╱╲╱╲╱╲╱")
                elif style == "med":
                    backs = ("╱╲╱╲╱", "╲╱◈╲╱", "╱╲╱╲╱")
                else:
                    backs = ("╱◈╲",)
                for bi, bline in enumerate(backs):
                    put(top_r + 1 + bi, cx, "│", bdr, bg_c, shake=True)
                    put_str(top_r + 1 + bi, cx + 1, bline[:iw], pat_fg, bg_c, shake=True)
                    put(top_r + 1 + bi, cx + cw - 1, "│", bdr, bg_c, shake=True)
                put_str(top_r + ch_h - 1, cx, "╰" + "─" * iw + "╯", bdr, bg_c, shake=True)
                return

            rk, su = card
            is_red = su in ("♥", "♦")
            is_joker = self.mode == "SEKA" and rk == "6" and su == "♠"
            if is_joker:
                fg_c = (158, 24, 198)
                bdr = (242, 194, 72)
                bg_c = (255, 244, 200)
            elif golden_glow:
                fg_c = (188, 24, 42) if is_red else (26, 22, 18)
                bdr = (255, 212, 62)
                bg_c = (255, 247, 206)
            else:
                fg_c = (206, 28, 46) if is_red else (22, 26, 36)
                bdr = (176, 162, 134)
                bg_c = (246, 240, 224)

            if golden_glow:
                put_str(top_r, cx, "╔" + "═" * iw + "╗", bdr, bg_c, shake=True)
                vbar = "║"
                bot_line = "╚" + "═" * iw + "╝"
            else:
                put_str(top_r, cx, "╭" + "─" * iw + "╮", bdr, bg_c, shake=True)
                vbar = "│"
                bot_line = "╰" + "─" * iw + "╯"

            if style == "big":
                if is_joker:
                    inner = (f"{rk}{su}   ★ ", "★ JKR ★", " 6♠ +11", "✦ WILD✦", f" ★   {su}{rk}")
                else:
                    inner = _build_card_9x7(rk, su, False)
            elif style == "med":
                inner = _build_card_7x5(rk, su, is_joker)
            else:
                tok = f"{rk}{su}"
                inner = (tok.center(iw)[:iw],)

            for idx_i, line in enumerate(inner):
                rr = top_r + 1 + idx_i
                put(rr, cx, vbar, bdr, bg_c, shake=True)
                put_str(rr, cx + 1, line[:iw].ljust(iw), fg_c, bg_c, shake=True)
                put(rr, cx + cw - 1, vbar, bdr, bg_c, shake=True)
            put_str(top_r + ch_h - 1, cx, bot_line, bdr, bg_c, shake=True)

        # --- TOP HEADER BAR (Row 0) ---
        mode_tag = "OCHKO 21 (36K)" if self.mode == "OCHKO" else "SEKA 3K (SVARA)"
        if w >= 100:
            left_h = f" ♠ ODESSA CARD DEN · {mode_tag} · HAND #{self.hands_played} "
            right_h = f" BANK {self.bankroll} CR · PEAK {self.best} CR · [?] HELP "
        else:
            left_h = f" ♠ ODESSA · {self.mode} #{self.hands_played} "
            right_h = f" BANK {self.bankroll} · PEAK {self.best} · [?] "
        put_str(0, 1, left_h, self.c_gold, self.c_hud_bg, max_x=w - 2)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, self.c_accent, self.c_hud_bg)

        # --- MAIN STAGE (Left ~72% on wide, full on compact) ---
        # Choose card size dynamically to fill screen lushly
        if h >= 30 and stage_w >= 64:
            card_style, cw, ch_h, cgap = "big", 9, 7, 3
        elif h >= 22 and stage_w >= 54:
            card_style, cw, ch_h, cgap = "med", 7, 5, 2
        else:
            card_style, cw, ch_h, cgap = "small", 5, 3, 2

        inner_left = 3
        inner_right = stage_w - 3
        inner_w = max(20, inner_right - inner_left)
        stage_cx = inner_left + inner_w // 2

        # Row 2: Mode Tabs & Stake Selector Strip inside table
        tab_r = 2
        m1 = " [ ★ OCHKO 21 ] " if self.mode == "OCHKO" else "   OCHKO 21   "
        m2 = " [ ★ SEKA 3K ] " if self.mode == "SEKA" else "   SEKA 3K   "
        tab_x = inner_left + 3
        put_str(tab_r, tab_x, m1,
                (18, 16, 12) if self.mode == "OCHKO" else self.c_muted,
                self.c_gold if self.mode == "OCHKO" else self.c_felt0, max_x=inner_right)
        put_str(tab_r, tab_x + len(m1) + 2, m2,
                (18, 16, 12) if self.mode == "SEKA" else self.c_muted,
                self.c_gold if self.mode == "SEKA" else self.c_felt0, max_x=inner_right)

        # Stake badges on right side of row 2 (exact width fit inside table border)
        if inner_w >= 62:
            stake_parts = []
            for si, sz in enumerate(BET_SIZES):
                sel = (si == self.size_idx)
                tok = f"[{si+1}:{sz}]" if sel else f" {si+1}:{sz} "
                stake_parts.append((tok, sel))
            tot_sw = 5 + sum(len(t) for t, _ in stake_parts) + (len(stake_parts) - 1)
            sx = inner_right - tot_sw - 2
            put_str(tab_r, sx, "BET:", self.c_muted, max_x=inner_right)
            sx += 5
            for tok, sel in stake_parts:
                put_str(tab_r, sx, tok, (18, 16, 12) if sel else self.c_text,
                        self.c_accent if sel else self.c_felt0, max_x=inner_right)
                sx += len(tok) + 1

        # Compute vertical anchors so the entire stage height is beautifully filled
        usable_top = 4
        usable_bot = h - 4
        span = max(8, usable_bot - usable_top)
        rival_r = usable_top + (1 if span >= 20 else 0)
        player_r = max(rival_r + ch_h + 3, usable_bot - ch_h - (1 if span >= 20 else 0))
        mid_r = (rival_r + ch_h + player_r) // 2

        # --- RIVAL / BANKER ZONE ---
        hide_r = self.phase not in ("DONE", "SVARA_SHOW")
        if self.mode == "OCHKO":
            d_pts, d_gold = _ochko_score(self.rival)
            d_lbl = f"{OCHKO_VAL[self.rival[0][0]]} + ?" if hide_r else ("★ GOLDEN 22 ★" if d_gold else f"{d_pts} PTS")
            r_hdr = f"◆ BANKER · {d_lbl}"
        else:
            r_sc, r_lbl = _seka_score(self.rival)
            r_hdr = f"◆ ODESSA RIVAL · {'HIDDEN' if hide_r else r_lbl}"

        put_str(rival_r, max(inner_left + 1, stage_cx - len(r_hdr) // 2), r_hdr,
                self.c_gold if (not hide_r and ("GOLDEN" in r_hdr or "ACES" in r_hdr)) else self.c_warn,
                max_x=inner_right)

        # Rival tell line right beneath header when tall enough
        card_r_top = rival_r + 1
        if span >= 22:
            tell_s = f'"{self.rival_tell}"'
            put_str(rival_r + 1, max(inner_left + 1, stage_cx - len(tell_s) // 2),
                    tell_s[: inner_w - 2], self.c_muted, max_x=inner_right)
            card_r_top = rival_r + 2

        n_r = len(self.rival)
        r_total_w = n_r * cw + max(0, n_r - 1) * cgap
        rx0 = max(inner_left + 1, stage_cx - r_total_w // 2)
        d_is_gold = (self.mode == "OCHKO" and not hide_r and _ochko_score(self.rival)[1])
        for idx, card in enumerate(self.rival):
            fdown = (hide_r and idx >= 1) if self.mode == "OCHKO" else hide_r
            draw_card(card_r_top, rx0 + idx * (cw + cgap), card, face_down=fdown,
                      style=card_style, golden_glow=d_is_gold, max_x=inner_right)

        # --- CENTER POT STACK & TROPHY / SVARA SHOOTOUT ZONE ---
        p_pts_o, p_gold_o = _ochko_score(self.player) if self.mode == "OCHKO" else (0, False)
        is_svara_banner = (self.mode == "SEKA" and (self.svara_count > 0 or self.phase == "SVARA_SHOW"))
        is_gold_banner = (self.mode == "OCHKO" and p_gold_o)

        pot_box_w = min(inner_w - 4, 54 if wide else 46)
        pot_box_h = 5 if span >= 22 else 3
        pot_c0 = max(inner_left + 1, stage_cx - pot_box_w // 2)
        pot_r0 = max(card_r_top + ch_h + 1, mid_r - pot_box_h // 2)
        if pot_r0 + pot_box_h >= player_r:
            pot_r0 = max(card_r_top + ch_h, player_r - pot_box_h)

        if is_gold_banner:
            pb_fg = self.c_gold
            pb_bg = _lerp_rgb(self.c_felt0, (112, 78, 16), 0.65)
            pb_title = "★ GOLDEN 21/22 TROPHY ★"
        elif is_svara_banner:
            pb_fg = self.c_gold
            pb_bg = _lerp_rgb(self.c_felt0, (108, 36, 22), 0.60)
            pb_title = f"★ SVARA x{self.svara_count} SHOOTOUT POT ★"
        elif self.mode == "SEKA" and self.in_dark:
            pb_fg = self.c_warn
            pb_bg = _lerp_rgb(self.c_felt0, (62, 40, 18), 0.55)
            pb_title = "◆ DARK BET (RIVAL CALLS 2x) ◆"
        else:
            pb_fg = self.c_accent
            pb_bg = self.c_felt0
            pb_title = "TABLE POT & CHIP STACK"

        draw_box(pot_r0, pot_c0, pot_box_w, pot_box_h, pb_title, pb_fg, pb_bg)

        # Visual Chip Stacks inside Pot Box
        chip_stacks = min(8, max(1, self.pot // 50))
        chip_art = " ".join("◉" for _ in range(chip_stacks))
        pot_txt = f"{chip_art}  POT: {self.pot} CR  {chip_art}"
        put_str(pot_r0 + 1, pot_c0 + max(2, (pot_box_w - len(pot_txt)) // 2),
                pot_txt[: pot_box_w - 4], self.c_gold, pb_bg)
        if pot_box_h >= 5:
            # Visual layered chip column silhouette
            stack_bar = "  ".join("═══" for _ in range(min(5, max(1, self.pot // 100))))
            put_str(pot_r0 + 2, pot_c0 + max(2, (pot_box_w - len(stack_bar)) // 2),
                    stack_bar[: pot_box_w - 4], self.c_accent2 if not is_svara_banner else self.c_warn, pb_bg)
            if is_gold_banner:
                sub = "A + A INSTANT GOLDEN 22 · PAYS 2:1!"
            elif self.phase == "SVARA_SHOW":
                sub = "TIE ON SHOWDOWN! PRESS [Space/Enter] FOR SVARA!"
            elif self.mode == "SEKA" and self.in_dark:
                sub = "CARDS FACE-DOWN · [↑] DARK RAISE · [Space] LOOK"
            elif self.mode == "OCHKO":
                sub = f"STAKE: {self.bet} CR · 36K DECK (J=2 Q=3 K=4 A=11)"
            else:
                sub = f"ANTE: {self.bet} CR · 6♠=JOKER (+11) · TIE=SVARA"
            put_str(pot_r0 + 3, pot_c0 + max(2, (pot_box_w - len(sub)) // 2),
                    sub[: pot_box_w - 4], self.c_text, pb_bg)

        # --- PLAYER ZONE ---
        if self.mode == "OCHKO":
            p_lbl = "★ GOLDEN 22 (A+A) ★" if p_gold_o else f"{p_pts_o} PTS"
            p_col = self.c_gold if p_gold_o else (self.c_bad if p_pts_o > 21 else self.c_good)
            p_hdr = f"★ YOU · {p_lbl}"
        else:
            p_sc, p_slbl = _seka_score(self.player)
            p_lbl = "PLAYING IN THE DARK" if self.in_dark else p_slbl
            p_col = self.c_warn if self.in_dark else (self.c_gold if p_sc >= 31 else self.c_good)
            p_hdr = f"★ YOU · {p_lbl}"

        p_card_top = player_r
        if p_card_top - 1 > pot_r0 + pot_box_h - 1:
            put_str(p_card_top - 1, max(inner_left + 1, stage_cx - len(p_hdr) // 2),
                    p_hdr, p_col, max_x=inner_right)
        else:
            put_str(max(2, p_card_top - 1), inner_left + 2, p_hdr, p_col, max_x=inner_right)

        n_p = len(self.player)
        p_total_w = n_p * cw + max(0, n_p - 1) * cgap
        px0 = max(inner_left + 1, stage_cx - p_total_w // 2)
        for idx, card in enumerate(self.player):
            draw_card(p_card_top, px0 + idx * (cw + cgap), card,
                      face_down=(self.mode == "SEKA" and self.in_dark),
                      style=card_style, golden_glow=p_gold_o, max_x=inner_right)

        # Action Banner inside bottom of felt table (row h - 3)
        b_row = h - 3
        btxt = f" {self.banner} "[: inner_w - 2]
        put_str(b_row, max(inner_left + 1, stage_cx - len(btxt) // 2), btxt,
                self.banner_rgb, self.c_felt0, max_x=inner_right)

        # --- RIGHT COMMAND HUD & PERSISTENT EVENT LOG ---
        if wide and hud_w >= 26:
            hx = stage_w + 2
            hw = hud_w - 4
            put_str(2, hx, "★ ODESSA CARD DEN ★"[:hw], self.c_gold, self.c_panel_bg)
            put_str(3, hx, ("MODE: " + ("OCHKO 21" if self.mode == "OCHKO" else "SEKA 3K"))[:hw],
                    self.c_accent2, self.c_panel_bg)
            put_str(4, hx, "─" * hw, self.c_border, self.c_panel_bg)

            # Bankroll + Live Delta Flash
            put_str(5, hx, "BANKROLL", self.c_muted, self.c_panel_bg)
            bank_s = f"{self.bankroll} CR"
            put_str(6, hx, bank_s, self.c_gold, self.c_panel_bg)
            if self.delta_t > 0.0 and self.delta_val != 0:
                sign = "+" if self.delta_val > 0 else ""
                ds = f" {sign}{self.delta_val} CR"
                dcol = self.c_good if self.delta_val > 0 else self.c_bad
                put_str(6, hx + len(bank_s) + 1, ds[: max(0, hw - len(bank_s) - 1)], dcol, self.c_panel_bg)

            put_str(8, hx, f"PEAK : {self.best} CR"[:hw], self.c_text, self.c_panel_bg)
            put_str(9, hx, f"STAKE: {BET_SIZES[self.size_idx]} CR  [1-4]"[:hw], self.c_accent, self.c_panel_bg)
            put_str(10, hx, f"POT  : {self.pot} CR" + (f" (SVARA x{self.svara_count})" if self.svara_count else "")[:hw],
                    self.c_warn if self.svara_count else self.c_text, self.c_panel_bg)
            wr = int(round(100.0 * self.wins / max(1, self.hands_played)))
            put_str(11, hx, f"WINS : {self.wins}/{self.hands_played} ({wr}%)"[:hw], self.c_good, self.c_panel_bg)
            put_str(12, hx, f"GOLD22: {self.gold22_hits} · SVARA: {self.svara_wins}"[:hw], self.c_gold, self.c_panel_bg)

            put_str(14, hx, "─" * hw, self.c_border, self.c_panel_bg)
            if self.mode == "OCHKO":
                ref_title = "36-CARD OCHKO VALUES"
                refs = (
                    ("6..10 = FACE · A = 11", self.c_text),
                    ("J = 2 · Q = 3 · K = 4", self.c_text),
                    ("A+A = GOLDEN 22 (2:1!)", self.c_gold),
                    ("TIE -> BANKER · [c] SEKA", self.c_muted),
                )
            else:
                ref_title = "SEKA 3K HIERARCHY"
                refs = (
                    ("6♠ = WILD JOKER (+11)", (226, 138, 255)),
                    ("3 ACES > TRIPS > SUIT", self.c_text),
                    ("DARK BET = RIVAL 2x", self.c_warn),
                    ("TIE = SVARA SHOOTOUT!", self.c_gold),
                )
            put_str(15, hx, ref_title[:hw], self.c_accent, self.c_panel_bg)
            rr_cur = 16
            for rt, rc in refs:
                if rr_cur < h - 8:
                    put_str(rr_cur, hx, rt[:hw], rc, self.c_panel_bg)
                    rr_cur += 1

            log_sep_r = rr_cur + 1
            if log_sep_r + 3 < h - 2:
                put_str(log_sep_r, hx, "─" * hw, self.c_border, self.c_panel_bg)
                put_str(log_sep_r + 1, hx, "TABLE LOG", self.c_accent2, self.c_panel_bg)
                avail_log = max(1, (h - 2) - (log_sep_r + 2))
                recent = self.log_lines[-avail_log:]
                for li, (ltxt, lcol) in enumerate(recent):
                    put_str(log_sep_r + 2 + li, hx, ("▸ " + ltxt)[:hw], lcol, self.c_panel_bg)

        # --- SAFE CELEBRATION PARTICLES (never overwrite card faces) ---
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr, pc = int(round(py)), int(round(px))
            if 2 <= pr < h - 3 and 2 <= pc < stage_w - 2 and chars[pr][pc] == " ":
                put(pr, pc, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # --- BOTTOM CONTEXTUAL CONTROLS BAR (Row h - 1) ---
        if self.mode == "OCHKO":
            ctrl = " [Space/Enter/↑] Ещё · [↓] Стоп · [1-4] Ставка · [c] Сека · [r] Рестарт · [?] Правила "
        else:
            ctrl = " [↑] Втёмную · [Space/Enter] Смотреть/Рейз · [↓] Вскрыть · [←/f] Пас · [c] Очко · [?] "
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], self.c_text, self.c_hud_bg)

        # --- HELP & LEGEND OVERLAY ([?]) ---
        if self.show_help:
            mw = min(w - 6, 72)
            mh = min(h - 4, 18)
            mr = max(1, (h - mh) // 2)
            mc = max(2, (w - mw) // 2)
            draw_box(mr, mc, mw, mh, "★ ODESSA CARD DEN — RULES & KEYS [?] ★", self.c_gold, self.c_hud_bg)
            help_rows = (
                ("OCHKO 21 (36-Card Soviet Deck):", self.c_gold),
                ("  6..10 = face value | J=2, Q=3, K=4, A=11 | A+A = GOLDEN 22 (2:1!)", self.c_text),
                ("  Beat the Banker without busting >21. Equal scores go to Banker.", self.c_muted),
                ("SEKA 3K (3-Card Odessa Shootout):", self.c_gold),
                ("  6♠ is WILD JOKER (+11 or completes Trips). Score = best same-suit sum.", self.c_text),
                ("  Rank: 3 Aces (33-34) > Trips (32) > Suit Sum (up to 31) > 2 Aces (22).", self.c_text),
                ("  DARK BET [↑]: bet blind; rival pays 2x to call! TIE -> SVARA pot carryover!", self.c_warn),
                ("CONTROLS:", self.c_accent2),
                ("  [Space / Enter] Hit / Look / Raise / Deal Next Hand", self.c_text),
                ("  [↑] Dark Bet (Seka) / Hit (Ochko)   |  [↓] Stand / Showdown", self.c_text),
                ("  [← / f] Fold in Seka (reveals rival bluff!)", self.c_text),
                ("  [1-4] Stake 50/100/250/500  |  [c/5] Switch Mode  |  [r] Restart", self.c_text),
                ("  Press [?], [Space], or [Esc] to return to the table.", self.c_good),
            )
            for idx_h, (htxt, hcol) in enumerate(help_rows):
                if mr + 2 + idx_h < mr + mh - 1:
                    put_str(mr + 2 + idx_h, mc + 2, htxt[: mw - 4], hcol, self.c_hud_bg)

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
