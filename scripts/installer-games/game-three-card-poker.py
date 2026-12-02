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


RANKS = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"]
RANK_VAL = {r: i + 2 for i, r in enumerate(RANKS)}
SUITS = ["♠", "♥", "♦", "♣"]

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
    return cat >= 1 or tb[0] >= 12  # Q-High or better


def _should_play_opt(score_3):
    """Mathematically proven optimal Three Card Poker threshold: Q-6-4 or better."""
    cat, tb = score_3
    if cat >= 1:
        return True
    return tb >= (12, 6, 4)


class Game:
    TITLE = "THREE CARD POKER"
    CONTROLS = "[Space] Deal/Play · [↓] Fold · [↑] Pair+ · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.ante = 100
        self.pair_plus_on = True
        self.pair_plus_amt = 50
        self.play_bet = 0
        self.last_ante_won = False
        self.last_play_won = False
        self.last_pp_won = False

        self.deck = []
        self.player = []
        self.dealer = []
        self.phase = "DECIDE"  # DECIDE | DONE
        self.breakdown = ""
        self.banner = ""
        self.banner_rgb = (135, 225, 250)

        self.wait_t = 0.0
        self.auto_cd = 0.78
        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.bloom_rgb = (255, 235, 95)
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
        self.popups = []
        self._deal()

    def _popup(self, x, y, text, rgb):
        self.popups.append([x, y, text, rgb, 1.15, 1.15])

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.54)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _deal(self):
        pp = self.pair_plus_amt if self.pair_plus_on else 0
        need = self.ante * 2 + pp
        if self.bankroll < need:
            self.bankroll = 1000
        self.active_pp = pp
        self.play_bet = 0
        self.last_ante_won = False
        self.last_play_won = False
        self.last_pp_won = False
        self.bankroll -= (self.ante + self.active_pp)

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.player = [self.deck.pop() for _ in range(3)]
        self.dealer = [self.deck.pop() for _ in range(3)]
        self.phase = "DECIDE"

        ps = _eval_3(self.player)
        opt = "PLAY (Q-6-4+)" if _should_play_opt(ps) else "FOLD (<Q-6-4)"
        self.breakdown = f"OPT: {opt} · STRAIGHT BEATS FLUSH!"
        self.banner = f"[Space] PLAY (+{self.ante}) · [↓] FOLD · [↑] PAIR+ {'ON' if self.pair_plus_on else 'OFF'}"
        self.banner_rgb = (135, 225, 250)
        self.score = float(self.bankroll)

    def _play(self, from_user=False):
        if self.phase != "DECIDE":
            return
        self.play_bet = min(self.ante, self.bankroll)
        self.bankroll -= self.play_bet
        self.phase = "DONE"
        self.wait_t = 0.0

        ps = _eval_3(self.player)
        ds = _eval_3(self.dealer)
        d_qual = _dealer_qualifies(ds)

        total_in = self.ante + self.play_bet + self.active_pp
        ret = 0
        parts = []

        if not d_qual:
            ret += self.ante * 2 + self.play_bet
            self.last_ante_won = True
            parts.append(f"NO-QUAL ANTE+{self.ante}")
        elif ps > ds:
            ret += self.ante * 2 + self.play_bet * 2
            self.last_ante_won = True
            self.last_play_won = True
            parts.append(f"WIN +{self.ante + self.play_bet}")
        elif ps == ds:
            ret += self.ante + self.play_bet
            parts.append("PUSH")
        else:
            parts.append("DEALER WINS")

        ab_m = ANTE_BONUS_MULT.get(ps[0], 0)
        if ab_m > 0:
            ab = self.ante * ab_m
            ret += ab
            self.last_ante_won = True
            parts.append(f"BONUS+{ab}")

        pp_m = PAIR_PLUS_MULT.get(ps[0], 0) if self.active_pp > 0 else 0
        if pp_m > 0:
            pp_win = self.active_pp * (pp_m + 1)
            ret += pp_win
            self.last_pp_won = True
            parts.append(f"P+{self.active_pp * pp_m}")

        self.bankroll += ret
        net = ret - total_in
        self.breakdown = " · ".join(parts)

        if net > 0:
            big = ps[0] >= 3
            self.hitstop_t = 0.09 if big else 0.03
            self.bloom_t = 0.50 if big else 0.28
            self.bloom_rgb = (255, 235, 95) if big else (105, 255, 175)
            self.border_flash = 0.32 if big else 0.22
            self.border_flash_col = 226 if big else 82
            self.banner = f"{HAND_NAMES[ps[0]]}! +{net} CR · [Space] DEAL"
            self.banner_rgb = (255, 235, 95) if big else (120, 255, 165)
            self._popup(self.w * 0.34, self.h * 0.52, f"+{net} CR!", (255, 240, 105))
            self._sparks(self.w * 0.34, self.h * 0.52, 20 if big else 12, (255, 240, 125), (90, 245, 175))
            if from_user:
                self.sfx.play("win" if big else "coin")
        elif net == 0:
            self.banner = f"PUSH ({HAND_NAMES[ps[0]]}) · [Space] DEAL"
            self.banner_rgb = (175, 210, 245)
            if from_user:
                self.sfx.play("select")
        else:
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.bloom_t = 0.28
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.22
            self.border_flash_col = 196
            self.banner = f"LOST {net} CR ({HAND_NAMES[ds[0]]}) · [Space] DEAL"
            self.banner_rgb = (255, 85, 105)
            if from_user:
                self.sfx.play("crash")

        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def _fold(self, from_user=False):
        if self.phase != "DECIDE":
            return
        self.phase = "DONE"
        self.wait_t = 0.0
        lost = self.ante + self.active_pp
        self.breakdown = f"FOLDED · LOST ANTE {self.ante}" + (f" + P+ {self.active_pp}" if self.active_pp else "")
        self.banner = f"FOLDED (-{lost} CR) · [Space] DEAL NEXT"
        self.banner_rgb = (235, 145, 130)
        if from_user:
            self.sfx.play("deflect")
        self.score = float(self.bankroll)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.score = 1000.0
            self._deal()

    def on_key(self, action):
        self._take_control()
        if action == "jump":
            self.pair_plus_on = not self.pair_plus_on
            self.sfx.play("select")
            if self.phase == "DECIDE":
                self.banner = f"NEXT HAND PAIR+ {'ON (50)' if self.pair_plus_on else 'OFF'} · [Space] PLAY · [↓] FOLD"
                self.banner_rgb = (255, 220, 105)
            return
        if self.phase == "DONE":
            if action in ("action", "down", "right", "left", "slow"):
                self._deal()
                self.sfx.play("select")
            return
        if action in ("action", "right"):
            self._play(from_user=True)
        elif action in ("down", "slow", "left"):
            self._fold(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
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
        self.popups = [
            [p[0], p[1] - 2.2 * dt, p[2], p[3], p[4] - dt, p[5]]
            for p in self.popups if p[4] - dt > 0
        ]

        if self.phase == "DONE":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.35:
                self._deal()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.72
                if _should_play_opt(_eval_3(self.player)):
                    self._play(from_user=False)
                else:
                    self._fold(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Royal emerald-teal felt with spotlight & win bloom
        bgs = []
        cx_l, cy_l = w * 0.36, h * 0.50
        bm = min(1.0, self.bloom_t / 0.45) * 0.22 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([8, 16, 18])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.56)
                dy = (r - cy_l) / max(1.0, h * 0.62)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 5 + glow * 8
                bg_ = 18 + glow * 20
                bb = 20 + glow * 22
                if bm > 0:
                    br += self.bloom_rgb[0] * bm * glow
                    bg_ += self.bloom_rgb[1] * bm * glow
                    bb += self.bloom_rgb[2] * bm * glow
                row_bg.append([_clamp(br), _clamp(bg_), _clamp(bb)])
            bgs.append(row_bg)

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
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

        hide_d = self.phase == "DECIDE"
        ds = _eval_3(self.dealer)
        ps = _eval_3(self.player)

        def draw_framed_card(top_r, cx, card, face_down=False, glow=False, tall=False):
            cw = 7 if tall else 5
            ch_h = 4 if tall else 3
            if cx + cw > w or top_r + ch_h > h - 1:
                return
            inner_w = cw - 2
            if face_down:
                bg_c = (22, 36, 72)
                bdr = (95, 148, 222)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                for rr in range(1, ch_h - 1):
                    put_str(top_r + rr, cx, "│" + ("░▒▓▒░"[:inner_w]) + "│", (78, 126, 198), shake=True, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                fg_c = (220, 32, 56) if is_red else (20, 26, 44)
                bdr = (230, 180, 42) if glow else (155, 152, 145)
                bg_c = (255, 248, 206) if glow else (246, 244, 236)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                if tall:
                    l1 = f"{rk}{su}".ljust(inner_w)[:inner_w]
                    l2 = f"{su}{rk}".rjust(inner_w)[:inner_w]
                    put(top_r + 1, cx, "│", bdr, bg_override=bg_c)
                    put_str(top_r + 1, cx + 1, l1, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 1, cx + cw - 1, "│", bdr, bg_override=bg_c)
                    put(top_r + 2, cx, "│", bdr, bg_override=bg_c)
                    put_str(top_r + 2, cx + 1, l2, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 2, cx + cw - 1, "│", bdr, bg_override=bg_c)
                else:
                    tok = f"{rk}{su}"
                    mid = f"{tok:^{inner_w}s}"[:inner_w]
                    put(top_r + 1, cx, "│", bdr, bg_override=bg_c)
                    put_str(top_r + 1, cx + 1, mid, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 1, cx + cw - 1, "│", bdr, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)

        if h < 12:
            # Compact 7..11 row fallback
            side_x = max(35, w - 18)
            d_tag = "DEALER  (HIDDEN)" if hide_d else f"DEALER ({HAND_NAMES[ds[0]][:8]} {'Q' if _dealer_qualifies(ds) else 'NQ'})"
            put_str(1, 2, d_tag, (175, 200, 205) if hide_d else (255, 165, 155), max_x=side_x - 1)
            for i, card in enumerate(self.dealer):
                cx = 10 + i * 5
                if hide_d:
                    put_str(2, cx, " ▓▓ ", (100, 145, 210), shake=True, bg_override=(22, 36, 68))
                else:
                    rk, su = card
                    tok = f"{rk}{su}"
                    put_str(2, cx, f"{tok:^4s}"[:4], (225, 36, 60) if su in ("♥", "♦") else (20, 26, 42), shake=True, bg_override=(244, 242, 234))

            pp_s = f"P+:{self.active_pp}" if self.active_pp > 0 else "P+:OFF"
            pl_s = f"PLAY:{self.play_bet}" if self.play_bet > 0 else "PLAY:?"
            put_str(3, 2, f"ANTE:{self.ante} · {pl_s} · {pp_s}", (255, 225, 105), max_x=side_x - 1)

            put_str(4, 2, "YOU", (125, 255, 195))
            for i, card in enumerate(self.player):
                cx = 10 + i * 5
                rk, su = card
                tok = f"{rk}{su}"
                put_str(4, cx, f"{tok:^4s}"[:4], (225, 36, 60) if su in ("♥", "♦") else (20, 26, 42), shake=True, bg_override=(255, 248, 216) if ps[0] >= 1 else (244, 242, 234))
            put_str(4, 26, HAND_NAMES[ps[0]][: max(1, side_x - 27)], (255, 235, 115) if ps[0] >= 1 else (165, 210, 210), max_x=side_x - 1)
            put_str(5, 2, self.breakdown[: max(1, side_x - 3)], (145, 225, 215), max_x=side_x - 1)

            for r in range(1, h - 1):
                put(r, side_x - 1, "│", (42, 74, 78), shake=False)
            side = [
                ("PAIR+ / ANTE+", (255, 220, 100)),
                ("SF   40:1 / 5:1", (255, 235, 120) if ps[0] == 5 else (150, 200, 205)),
                ("3K   30:1 / 4:1", (255, 235, 120) if ps[0] == 4 else (150, 200, 205)),
                ("STR   6:1 / 1:1", (255, 235, 120) if ps[0] == 3 else (150, 200, 205)),
                ("FL 3:1 · PR 1:1", (255, 235, 120) if ps[0] in (1, 2) else (130, 175, 185)),
            ]
            for idx, (stxt, scol) in enumerate(side):
                if 1 + idx < h - 1:
                    put_str(1 + idx, side_x, stxt, scol, max_x=w - 1)
        else:
            # Spacious Casino Table Mode (h in 12..22, w in 56..112)!
            tall_cards = (h >= 17 and w >= 86)
            cw = 7 if tall_cards else 5
            ch_h = 4 if tall_cards else 3
            gap = 3 if w >= 86 else 2
            show_plaque = w >= 68
            table_w = (w - 25) if show_plaque else w
            side_x = table_w + 1

            cards_w = 3 * cw + 2 * gap
            cx0 = max(14, (table_w - cards_w) // 2)

            # Dealer Zone (top)
            d_top = 1
            put_str(d_top, 2, "DEALER", (240, 180, 175))
            if hide_d:
                put_str(d_top + 1, 2, "HIDDEN", (145, 180, 188))
                put_str(d_top + 2, 2, "Q-HI QUAL", (125, 170, 178))
            else:
                q_s = "QUALIFIES" if _dealer_qualifies(ds) else "NO QUAL!"
                put_str(d_top + 1, 2, HAND_NAMES[ds[0]][:11], (255, 225, 125))
                put_str(d_top + 2, 2, q_s, (255, 130, 130) if _dealer_qualifies(ds) else (120, 255, 175))
            for i, card in enumerate(self.dealer):
                draw_framed_card(d_top, cx0 + i * (cw + gap), card, face_down=hide_d, glow=(not hide_d and ds[0] >= 3), tall=tall_cards)

            # Center 3-Spot Felt Betting Circles (PAIR+ / ANTE / PLAY)
            bet_r = max(d_top + ch_h + 1, (h - 3) // 2)
            box_w = 11 if table_w >= 42 else 9
            bgap = 2 if table_w >= 42 else 1
            tot_bw = 3 * box_w + 2 * bgap
            bx0 = max(2, (table_w - tot_bw) // 2)
            spots = [
                ("PAIR+", f"{self.active_pp}" if self.active_pp > 0 else "OFF", self.last_pp_won, self.active_pp > 0),
                ("ANTE", f"{self.ante}", self.last_ante_won, True),
                ("PLAY", f"{self.play_bet}" if self.play_bet > 0 else ("?" if self.phase == "DECIDE" else "FOLD"), self.last_play_won, self.play_bet > 0),
            ]
            if bet_r + 2 < h - 1 - ch_h:
                for si, (slbl, sval, swon, sact) in enumerate(spots):
                    sx = bx0 + si * (box_w + bgap)
                    iw = box_w - 2
                    bdr = (255, 235, 95) if swon else ((115, 225, 215) if sact else (65, 95, 102))
                    bg_s = (65, 52, 16) if swon else ((14, 42, 44) if sact else (10, 24, 28))
                    put_str(bet_r, sx, "┌" + "─" * iw + "┐", bdr, bg_override=bg_s)
                    mid = f"{slbl} {sval}"[:iw]
                    put(bet_r + 1, sx, "│", bdr, shake=False, bg_override=bg_s)
                    put_str(bet_r + 1, sx + 1, f"{mid:^{iw}s}"[:iw], (255, 248, 155) if swon else ((235, 245, 245) if sact else (115, 145, 152)), bg_override=bg_s)
                    put(bet_r + 1, sx + box_w - 1, "│", bdr, shake=False, bg_override=bg_s)
                    put_str(bet_r + 2, sx, "└" + "─" * iw + "┘", bdr, bg_override=bg_s)
                p_top = min(h - 2 - ch_h, bet_r + 4)
            else:
                put_str(bet_r, max(2, (table_w - 30) // 2), f"PAIR+:{self.active_pp} · ANTE:{self.ante} · PLAY:{self.play_bet}", (255, 225, 105))
                p_top = min(h - 2 - ch_h, bet_r + 2)

            # Player Zone (bottom)
            put_str(p_top, 2, "YOUR HAND", (125, 255, 195))
            put_str(p_top + 1, 2, HAND_NAMES[ps[0]][:11], (255, 238, 110) if ps[0] >= 1 else (170, 215, 215))
            opt_short = "★ PLAY" if _should_play_opt(ps) else "↓ FOLD"
            put_str(p_top + 2, 2, f"OPT:{opt_short}", (120, 255, 165) if _should_play_opt(ps) else (245, 155, 130))
            for i, card in enumerate(self.player):
                draw_framed_card(p_top, cx0 + i * (cw + gap), card, face_down=False, glow=(ps[0] >= 1), tall=tall_cards)

            # Breakdown line just above banner
            bd_r = h - 2
            bd_s = self.breakdown[: max(1, table_w - 4)]
            put_str(bd_r, max(2, (table_w - len(bd_s)) // 2), bd_s, (150, 232, 220), max_x=table_w - 1)

            # Right-hand Framed Payout Plaque
            if show_plaque:
                for rr in range(1, h - 1):
                    put(rr, side_x - 1, "│", (42, 78, 84), shake=False)
                pw = w - side_x - 1
                put_str(1, side_x, "PAIR PLUS PAYOUTS", (255, 225, 100), max_x=w - 1)
                pp_rows = [
                    (5, "STR FLUSH   40:1"),
                    (4, "3 OF A KIND 30:1"),
                    (3, "STRAIGHT     6:1"),
                    (2, "FLUSH        3:1"),
                    (1, "PAIR         1:1"),
                ]
                for idx, (tier, txt) in enumerate(pp_rows):
                    hit = ps[0] == tier
                    put_str(2 + idx, side_x, txt[:pw], (255, 248, 150) if hit else (155, 205, 210), bg_override=(125, 86, 18) if hit else None, max_x=w - 1)
                if h >= 13:
                    put_str(7, side_x, "─" * min(pw, 22), (42, 78, 84), max_x=w - 1)
                    put_str(8, side_x, "ANTE BONUS (AUTO)", (255, 225, 100), max_x=w - 1)
                    ab_rows = [(5, "STR FLUSH    5:1"), (4, "3 OF A KIND  4:1"), (3, "STRAIGHT     1:1")]
                    for idx, (tier, txt) in enumerate(ab_rows):
                        if 9 + idx < h - 1:
                            hit = ps[0] == tier
                            put_str(9 + idx, side_x, txt[:pw], (255, 248, 150) if hit else (145, 195, 202), bg_override=(125, 86, 18) if hit else None, max_x=w - 1)
                if h >= 15:
                    put_str(13, side_x, "★ STRAIGHT > FLUSH", (125, 245, 215), max_x=w - 1)
                    put_str(14, side_x, "★ OPTIMAL: Q-6-4+", (125, 245, 215), max_x=w - 1)

        # Row h-1: Banner
        btxt = self.banner[: w - 2]
        put_str(h - 1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, col, ttl, mttl in self.popups:
            pr = int(round(py))
            pc = max(1, int(round(px)) - len(txt) // 2)
            fade = max(0.25, ttl / max(0.01, mttl))
            pcol = (_clamp(col[0] * fade), _clamp(col[1] * fade), _clamp(col[2] * fade))
            if 1 <= pr < h - 1:
                put_str(pr, pc, txt, pcol)

        # Row 0: HUD
        left_h = f"3-CARD POKER · Q-HI QUAL · P+ {'ON' if self.pair_plus_on else 'OFF'}" if not self.auto_mode else "AUTO DEMO · OPTIMAL Q-6-4"
        put_str(0, 1, left_h, (125, 240, 215))
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        put_str(0, rhx, right_h, (255, 235, 110))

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

        if not use_color:
            rows.append("═" * w)
            return rows
        rows.append(f"\x1b[38;2;180;135;68;48;2;20;18;14m{'▀' * w}\x1b[0m")
        return rows
