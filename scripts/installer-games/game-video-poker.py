import itertools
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

# Authentic 9/6 Jacks or Better paytable (5-coin max Royal 800x!)
PAYTABLE = [
    ("ROYAL FLUSH", 800),
    ("STR FLUSH", 50),
    ("4 OF A KIND", 25),
    ("FULL HOUSE", 9),
    ("FLUSH", 6),
    ("STRAIGHT", 4),
    ("3 OF A KIND", 3),
    ("TWO PAIR", 2),
    ("JACKS OR BETTER", 1),
]


def _eval_job(cards):
    vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
    suits = [s for _, s in cards]
    is_flush = len(set(suits)) == 1
    uniq = sorted(set(vals), reverse=True)
    is_straight = len(uniq) == 5 and (uniq[0] - uniq[4] == 4 or uniq == [14, 5, 4, 3, 2])
    if is_straight and is_flush:
        return ("ROYAL FLUSH", 800) if uniq[0] == 14 and uniq[4] == 10 else ("STR FLUSH", 50)
    counts = {}
    for v in vals:
        counts[v] = counts.get(v, 0) + 1
    groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)
    if groups[0][0] == 4:
        return ("4 OF A KIND", 25)
    if groups[0][0] == 3 and groups[1][0] == 2:
        return ("FULL HOUSE", 9)
    if is_flush:
        return ("FLUSH", 6)
    if is_straight:
        return ("STRAIGHT", 4)
    if groups[0][0] == 3:
        return ("3 OF A KIND", 3)
    if groups[0][0] == 2 and groups[1][0] == 2:
        return ("TWO PAIR", 2)
    if groups[0][0] == 2 and groups[0][1] >= 11:
        return ("JACKS OR BETTER", 1)
    return ("NO WIN", 0)


def _optimal_hold(cards):
    """9/6 Jacks or Better optimal hold advisor (99.54% EV strategy)."""
    vals = [RANK_VAL[r] for r, _ in cards]
    suits = [s for _, s in cards]
    name, mult = _eval_job(cards)

    if mult in (800, 50, 9):
        return [True] * 5, f"PAT {name}"
    if mult == 25:
        cnts = {v: vals.count(v) for v in set(vals)}
        q = max(cnts, key=cnts.get)
        return [v == q for v in vals], "HOLD QUADS"

    royal_set = {10, 11, 12, 13, 14}
    for s in SUITS:
        idxs = [i for i in range(5) if suits[i] == s and vals[i] in royal_set]
        if len(idxs) == 4:
            return [i in idxs for i in range(5)], "4 TO ROYAL"

    if mult in (6, 4):
        return [True] * 5, f"PAT {name}"
    if mult == 3:
        cnts = {v: vals.count(v) for v in set(vals)}
        t = max(cnts, key=cnts.get)
        return [v == t for v in vals], "HOLD TRIPS"

    for comb in itertools.combinations(range(5), 4):
        if len({suits[i] for i in comb}) == 1:
            sv = sorted(vals[i] for i in comb)
            if len(set(sv)) == 4 and (sv[3] - sv[0] <= 4 or set(sv).issubset({14, 2, 3, 4, 5})):
                return [i in comb for i in range(5)], "4 TO STR FLUSH"

    if mult == 2:
        cnts = {v: vals.count(v) for v in set(vals)}
        return [cnts[v] == 2 for v in vals], "HOLD TWO PAIR"
    if mult == 1:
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


class Game:
    TITLE = "VIDEO POKER 9/6 JoB"
    CONTROLS = "[←/→] Карта · [↑] Hold · [Space] Draw · [c] Double/Opt · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.bankroll = 1000
        self.bet = 100
        self.best = 1000
        self.score = 1000.0

        self.deck = []
        self.hand = []
        self.held = [False] * 5
        self.opt_mask = [False] * 5
        self.opt_reason = ""
        self.cur = 0
        self.phase = "HOLD"  # HOLD | RESULT | DOUBLE | DOUBLE_RES
        self.made_name = ""
        self.pending_win = 0
        self.dbl_streak = 0
        self.dbl_cards = []
        self.dbl_pick = -1

        self.banner = ""
        self.banner_rgb = (135, 225, 250)
        self.wait_t = 0.0
        self.auto_cd = 0.65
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
                x + random.uniform(-2.0, 2.0),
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
        if self.pending_win > 0:
            self.bankroll += self.pending_win
            self.pending_win = 0
        if self.bankroll < self.bet:
            self.bankroll = 1000
        self.bankroll -= self.bet
        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.hand = [self.deck.pop() for _ in range(5)]
        self.held = [False] * 5
        self.cur = 0
        self.phase = "HOLD"
        self.dbl_streak = 0
        self.opt_mask, self.opt_reason = _optimal_hold(self.hand)
        self.made_name, _ = _eval_job(self.hand)
        self.banner = "[←/→] MOVE · [↑] HOLD · [c] AUTO-OPT · [Space] DRAW"
        self.banner_rgb = (135, 225, 250)
        self.score = float(self.bankroll)

    def _draw_cards(self, from_user=False):
        for i in range(5):
            if not self.held[i]:
                self.hand[i] = self.deck.pop()
        name, mult = _eval_job(self.hand)
        self.made_name = name
        self.phase = "RESULT"
        self.wait_t = 0.0
        if mult > 0:
            self.pending_win = self.bet * mult
            big = mult >= 6
            self.hitstop_t = 0.09 if big else 0.03
            self.bloom_t = 0.52 if big else 0.28
            self.bloom_rgb = (255, 235, 95) if big else (105, 255, 175)
            self.border_flash = 0.32 if big else 0.22
            self.border_flash_col = 226 if big else 82
            self.banner = f"{name}! +{self.pending_win} CR · [c] DOUBLE 2x · [Space] COLLECT"
            self.banner_rgb = (255, 235, 95) if big else (120, 255, 165)
            self._popup(self.w * 0.5, self.h * 0.45, f"+{self.pending_win} CR!", (255, 240, 105))
            self._sparks(self.w * 0.5, self.h * 0.52, 22 if big else 12, (255, 240, 125), (90, 245, 175))
            if from_user:
                self.sfx.play("win" if big else "coin")
            if not self.auto_mode:
                self.best = max(self.best, self.bankroll + self.pending_win)
        else:
            self.pending_win = 0
            self.banner = "NO WIN · [Space] DEAL NEXT HAND"
            self.banner_rgb = (185, 195, 215)
            if from_user:
                self.sfx.play("deflect")
        self.score = float(self.bankroll + self.pending_win)

    def _start_double(self, from_user=False):
        if self.pending_win <= 0:
            return
        deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(deck)
        self.dbl_cards = [deck.pop() for _ in range(5)]
        self.dbl_pick = -1
        self.cur = 1
        self.phase = "DOUBLE"
        self.banner = f"DOUBLE-UP ({self.pending_win}->{self.pending_win * 2}): PICK > {self.dbl_cards[0][0]}{self.dbl_cards[0][1]}!"
        self.banner_rgb = (255, 210, 85)
        if from_user:
            self.sfx.play("boost")

    def _resolve_double(self, pick_idx, from_user=False):
        self.dbl_pick = pick_idx
        self.phase = "DOUBLE_RES"
        self.wait_t = 0.0
        dv = RANK_VAL[self.dbl_cards[0][0]]
        pv = RANK_VAL[self.dbl_cards[pick_idx][0]]
        if pv > dv:
            self.pending_win *= 2
            self.dbl_streak += 1
            self.hitstop_t = 0.08
            self.bloom_t = 0.45
            self.bloom_rgb = (255, 238, 95)
            self.border_flash = 0.30
            self.border_flash_col = 226
            self.banner = f"DOUBLED x{self.dbl_streak}! {self.pending_win} CR · [c] AGAIN · [Space] COLLECT"
            self.banner_rgb = (255, 240, 100)
            self._popup(self.w * 0.5, self.h * 0.45, f"2x -> {self.pending_win} CR!", (255, 242, 105))
            self._sparks(self.w * 0.5, self.h * 0.52, 18, (255, 245, 140), (95, 245, 175))
            if from_user:
                self.sfx.play("win")
            if not self.auto_mode:
                self.best = max(self.best, self.bankroll + self.pending_win)
        elif pv == dv:
            self.banner = f"TIE PUSH ({self.pending_win} CR) · [c] RETRY · [Space] COLLECT"
            self.banner_rgb = (165, 215, 245)
            if from_user:
                self.sfx.play("select")
        else:
            self.pending_win = 0
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.bloom_t = 0.30
            self.bloom_rgb = (255, 60, 85)
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.banner = "DOUBLE LOST! · [Space] DEAL NEXT"
            self.banner_rgb = (255, 80, 105)
            self._sparks(self.w * 0.5, self.h * 0.52, 14, (255, 110, 115), (220, 30, 60))
            if from_user:
                self.sfx.play("crash")
        self.score = float(self.bankroll + self.pending_win)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.pending_win = 0
            self.best = 1000
            self.score = 1000.0
            self._deal()

    def on_key(self, action):
        self._take_control()
        if self.phase == "HOLD":
            if action == "left":
                self.cur = (self.cur - 1) % 5
                self.sfx.play("select")
            elif action == "right":
                self.cur = (self.cur + 1) % 5
                self.sfx.play("select")
            elif action in ("jump", "down"):
                self.held[self.cur] = not self.held[self.cur]
                self.sfx.play("jump" if self.held[self.cur] else "select")
            elif action == "slow":
                self.held = list(self.opt_mask)
                self.sfx.play("boost")
            elif action == "action":
                self._draw_cards(from_user=True)
        elif self.phase == "RESULT":
            if action == "slow" and self.pending_win > 0:
                self._start_double(from_user=True)
            elif action in ("action", "jump", "down"):
                self._deal()
                self.sfx.play("select")
        elif self.phase == "DOUBLE":
            if action == "left":
                self.cur = 4 if self.cur <= 1 else self.cur - 1
                self.sfx.play("select")
            elif action == "right":
                self.cur = 1 if self.cur >= 4 else self.cur + 1
                self.sfx.play("select")
            elif action in ("action", "jump"):
                self._resolve_double(self.cur, from_user=True)
        elif self.phase == "DOUBLE_RES":
            if action == "slow" and self.pending_win > 0:
                self._start_double(from_user=True)
            elif action in ("action", "jump", "down"):
                self._deal()
                self.sfx.play("select")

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

        if not self.auto_mode:
            return

        if self.phase == "HOLD":
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.44
                if self.held != self.opt_mask:
                    for i in range(5):
                        if self.held[i] != self.opt_mask[i]:
                            self.cur = i
                            self.held[i] = self.opt_mask[i]
                            break
                else:
                    self._draw_cards(from_user=False)
        elif self.phase in ("RESULT", "DOUBLE_RES"):
            self.wait_t += dt
            if self.wait_t >= 1.25:
                if self.pending_win > 0 and self.dbl_streak == 0 and random.random() < 0.45:
                    self._start_double(from_user=False)
                else:
                    self._deal()
        elif self.phase == "DOUBLE":
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.55
                pick = random.randint(1, 4)
                self.cur = pick
                self._resolve_double(pick, from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Vegas electric-cobalt video poker CRT glow
        bgs = []
        cx_l, cy_l = w * 0.5, h * 0.52
        bm = min(1.0, self.bloom_t / 0.45) * 0.24 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([10, 12, 26])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.58)
                dy = (r - cy_l) / max(1.0, h * 0.62)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 7 + glow * 8
                bg_ = 12 + glow * 16
                bb = 30 + glow * 32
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

        in_double = self.phase in ("DOUBLE", "DOUBLE_RES")
        cards_to_draw = self.dbl_cards if in_double else self.hand

        if h < 12:
            # Compact 7..11 row layout
            pt_items = [
                ("RF 800", "ROYAL FLUSH"),
                ("SF 50", "STR FLUSH"),
                ("4K 25", "4 OF A KIND"),
                ("FH 9", "FULL HOUSE"),
                ("FL 6", "FLUSH"),
                ("ST 4", "STRAIGHT"),
                ("3K 3", "3 OF A KIND"),
                ("2P 2", "TWO PAIR"),
                ("JoB 1", "JACKS OR BETTER"),
            ]
            sep = "·" if w >= 66 else " "
            if w < 66:
                pt_items = [(s.replace(" ", ""), nm) for s, nm in pt_items]
            total_len = sum(len(s) for s, _ in pt_items) + len(sep) * (len(pt_items) - 1)
            px = max(1, (w - total_len) // 2)
            for idx, (lbl, full_nm) in enumerate(pt_items):
                hit = full_nm == self.made_name and self.phase in ("HOLD", "RESULT")
                put_str(1, px, lbl, (255, 250, 185) if hit else (130, 170, 225), bg_override=(165, 115, 18) if hit else None, max_x=w - 1)
                px += len(lbl)
                if idx < len(pt_items) - 1 and px < w - 1:
                    put(1, px, sep, (55, 78, 125), shake=False)
                    px += 1

            step_x = 8 if w >= 64 else 6
            cards_w = 4 * step_x + 4
            x0 = max(2, (w - cards_w) // 2)
            for i in range(5):
                cx = x0 + i * step_x
                is_cur = (i == self.cur) and (self.phase in ("HOLD", "DOUBLE"))
                if in_double:
                    face_down = (i > 0 and self.phase == "DOUBLE") or (i > 0 and self.phase == "DOUBLE_RES" and i != self.dbl_pick)
                    if i == 0:
                        put_str(2, cx, "DLR ", (255, 145, 155))
                    elif self.phase == "DOUBLE_RES" and i == self.dbl_pick:
                        put_str(2, cx, "PICK", (255, 235, 95), bg_override=(95, 72, 18))
                    elif is_cur:
                        put_str(2, cx, "PICK", (115, 245, 255))
                else:
                    face_down = False
                    if self.held[i]:
                        put_str(2, cx, "HOLD", (255, 245, 120), bg_override=(145, 92, 18))

                if face_down:
                    for k, ch in enumerate(" ▓▓ "):
                        put(3, cx + k, ch, (115, 155, 225), bg_override=(28, 42, 86))
                else:
                    rk, su = cards_to_draw[i]
                    is_red = su in ("♥", "♦")
                    fg_c = (225, 36, 60) if is_red else (20, 26, 44)
                    bg_c = (255, 250, 224) if (not in_double and self.held[i]) else (242, 242, 238)
                    tok = f"{rk}{su}"
                    pad_s = f"{tok:^4s}" if len(tok) <= 3 else tok[:4]
                    for k, ch in enumerate(pad_s):
                        put(3, cx + k, ch, fg_c, bg_override=bg_c)

                if is_cur:
                    put(3, cx - 1, "▶", (95, 245, 255), shake=False)
                    put(3, cx + 4, "◀", (95, 245, 255), shake=False)
                    put_str(4, cx, "▲▲▲▲", (95, 245, 255))
                elif not in_double and self.phase == "HOLD" and self.opt_mask[i]:
                    put_str(4, cx, " ★  ", (255, 215, 90))

            if in_double:
                info = f"DOUBLE-UP LADDER · POT {self.pending_win} CR · STREAK x{self.dbl_streak}"
                icol = (255, 220, 105)
            elif self.phase == "HOLD":
                opt_cards = " ".join(f"{self.hand[i][0]}{self.hand[i][1]}" for i in range(5) if self.opt_mask[i]) or "NONE"
                info = f"★ OPTIMAL: {self.opt_reason} ({opt_cards})"
                icol = (150, 235, 195)
            else:
                info = f"RESULT: {self.made_name}" + (f" · PENDING +{self.pending_win} CR" if self.pending_win > 0 else "")
                icol = (255, 235, 115) if self.pending_win > 0 else (155, 175, 215)
            info = info[: w - 2]
            put_str(5, max(1, (w - len(info)) // 2), info, icol)
        else:
            # Spacious Vegas Arcade Cabinet Mode (h in 12..22, w in 56..112)!
            # 1. Framed 3-Column 9/6 Paytable Box on rows 1..5
            pt_w = min(w - 4, 84)
            pt_x = (w - pt_w) // 2
            col_w = (pt_w - 4) // 3
            put_str(1, pt_x, "┌" + "─" * (pt_w - 2) + "┐", (78, 125, 215), bg_override=(14, 20, 46))
            for ri in range(3):
                put(2 + ri, pt_x, "│", (78, 125, 215), shake=False, bg_override=(14, 20, 46))
                put(2 + ri, pt_x + pt_w - 1, "│", (78, 125, 215), shake=False, bg_override=(14, 20, 46))
                for c_k in range(1, pt_w - 1):
                    bgs[2 + ri][pt_x + c_k] = [14, 20, 46]
                for ci in range(3):
                    pidx = ci * 3 + ri
                    nm, mult = PAYTABLE[pidx]
                    hit = nm == self.made_name and self.phase in ("HOLD", "RESULT")
                    pay_val = mult * self.bet
                    short_nm = nm[: max(6, col_w - 7)]
                    cell_txt = f" {short_nm:<{max(6, col_w - 7)}s}{pay_val:5d} "[:col_w]
                    cx_p = pt_x + 2 + ci * col_w
                    put_str(2 + ri, cx_p, cell_txt, (255, 250, 175) if hit else (165, 205, 255), bg_override=(165, 108, 18) if hit else (14, 20, 46), max_x=pt_x + pt_w - 1)
            put_str(5, pt_x, "└" + "─" * (pt_w - 2) + "┘", (78, 125, 215), bg_override=(14, 20, 46))

            # 2. Large Framed Cards (7x5 luxury when h>=16 & w>=74, else 5x3 framed)
            lux = (h >= 16 and w >= 72)
            cw = 9 if (lux and w >= 88) else (7 if lux else 5)
            ch_h = 5 if lux else 3
            gap = 3 if w >= 82 else 2
            total_cw = 5 * cw + 4 * gap
            if total_cw > w - 4:
                cw, gap = 5, 1
                ch_h = 3
                lux = False
                total_cw = 5 * cw + 4 * gap
            x0 = (w - total_cw) // 2

            # Vertical positioning (leave room for HOLD badge + lift + caret + optimal row)
            lift_ok = h >= 14
            min_base_r = 8 if lift_ok else 7
            base_card_r = max(min_base_r, min(h - 3 - ch_h, 6 + (h - 8 - ch_h) // 2))

            if in_double:
                # Double-Up Ladder Progress Ribbon above cards
                lad_r = max(6, base_card_r - 1)
                steps = [self.pending_win * (2 ** k) for k in range(4)]
                lad_s = f"DOUBLE-UP LADDER: " + " ▶ ".join(f"{v}" for v in steps)
                lad_s = lad_s[: w - 4]
                put_str(lad_r, max(2, (w - len(lad_s)) // 2), lad_s, (255, 225, 95))

            for i in range(5):
                cx = x0 + i * (cw + gap)
                is_cur = (i == self.cur) and (self.phase in ("HOLD", "DOUBLE"))
                is_held = (not in_double) and self.held[i]
                cr = base_card_r - (1 if (lift_ok and is_held) else 0)

                # Top Badge (HOLD / DLR / PICK)
                badge_r = cr - 1
                if badge_r >= 6:
                    if in_double:
                        if i == 0:
                            put_str(badge_r, cx, f"{'DEALER':^{cw}s}"[:cw], (255, 145, 155))
                        elif self.phase == "DOUBLE_RES" and i == self.dbl_pick:
                            put_str(badge_r, cx, f"{'PICKED':^{cw}s}"[:cw], (255, 240, 105), bg_override=(110, 78, 18))
                        elif is_cur:
                            put_str(badge_r, cx, f"{'▼PICK▼':^{cw}s}"[:cw], (95, 245, 255))
                    elif is_held:
                        put_str(badge_r, cx, f"{'HOLD':^{cw}s}"[:cw], (255, 248, 130), bg_override=(158, 98, 18))

                # Draw Framed Card
                face_down = in_double and ((i > 0 and self.phase == "DOUBLE") or (i > 0 and self.phase == "DOUBLE_RES" and i != self.dbl_pick))
                inner_w = cw - 2
                if face_down:
                    bdr = (95, 245, 255) if is_cur else (95, 145, 225)
                    bg_c = (28, 44, 92)
                    put_str(cr, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                    for rr in range(1, ch_h - 1):
                        pat = ("░▒▓▒░▒▓"[:inner_w])
                        put_str(cr + rr, cx, "│" + pat + "│", (85, 130, 210), shake=True, bg_override=bg_c)
                    put_str(cr + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)
                else:
                    rk, su = cards_to_draw[i]
                    is_red = su in ("♥", "♦")
                    fg_c = (220, 30, 56) if is_red else (18, 24, 44)
                    bdr = (95, 245, 255) if is_cur else ((235, 185, 45) if is_held else (155, 155, 165))
                    bg_c = (255, 249, 212) if is_held else (246, 245, 240)
                    put_str(cr, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                    if ch_h == 5:
                        l1 = f"{rk}{su}".ljust(inner_w)[:inner_w]
                        l2 = f"{su}".center(inner_w)[:inner_w]
                        l3 = f"{su}{rk}".rjust(inner_w)[:inner_w]
                        for dr_, ltxt in ((1, l1), (2, l2), (3, l3)):
                            put(cr + dr_, cx, "│", bdr, bg_override=bg_c)
                            put_str(cr + dr_, cx + 1, ltxt, fg_c, shake=True, bg_override=bg_c)
                            put(cr + dr_, cx + cw - 1, "│", bdr, bg_override=bg_c)
                    else:
                        tok = f"{rk}{su}"
                        mid = f"{tok:^{inner_w}s}"[:inner_w]
                        put(cr + 1, cx, "│", bdr, bg_override=bg_c)
                        put_str(cr + 1, cx + 1, mid, fg_c, shake=True, bg_override=bg_c)
                        put(cr + 1, cx + cw - 1, "│", bdr, bg_override=bg_c)
                    put_str(cr + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)

                # Bottom Caret / Optimal Marker
                foot_r = min(h - 3, base_card_r + ch_h)
                if is_cur:
                    put_str(foot_r, cx, ("▲" * cw)[:cw], (95, 245, 255))
                elif not in_double and self.phase == "HOLD" and self.opt_mask[i]:
                    put_str(foot_r, cx, f"{'★OPT':^{cw}s}"[:cw], (255, 218, 92))

            # Optimal Strategy Advisor Line above Banner
            adv_r = h - 2
            if in_double:
                info = f"DOUBLE-UP POT: {self.pending_win} CR · WIN STREAK x{self.dbl_streak}"
                icol = (255, 220, 105)
            elif self.phase == "HOLD":
                opt_cards = " ".join(f"{self.hand[i][0]}{self.hand[i][1]}" for i in range(5) if self.opt_mask[i]) or "DRAW 5"
                info = f"★ 9/6 OPTIMAL ADVISOR: {self.opt_reason} ({opt_cards}) · [c] APPLY"
                icol = (145, 240, 200)
            else:
                info = f"HAND: {self.made_name}" + (f" · PENDING +{self.pending_win} CR" if self.pending_win > 0 else "")
                icol = (255, 238, 115) if self.pending_win > 0 else (155, 180, 220)
            info = info[: w - 2]
            put_str(adv_r, max(1, (w - len(info)) // 2), info, icol)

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
        left_h = f"9/6 JoB · BET {self.bet} · 99.54% RTP" if not self.auto_mode else "AUTO DEMO · 9/6 OPTIMAL SOLVER"
        put_str(0, 1, left_h, (115, 225, 255))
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
        rows.append(f"\x1b[38;2;95;155;255;48;2;12;16;34m{'▀' * w}\x1b[0m")
        return rows
