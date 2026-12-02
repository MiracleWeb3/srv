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
CARD_CHIPS = {"2": 2, "3": 3, "4": 4, "5": 5, "6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 10, "Q": 10, "K": 10, "A": 11}
SUITS = ["♠", "♥", "♦", "♣"]

HAND_BASE = {
    "STR FLUSH": (100, 8),
    "4 OF A KIND": (60, 7),
    "FULL HOUSE": (40, 4),
    "FLUSH": (35, 4),
    "STRAIGHT": (30, 4),
    "3 OF A KIND": (30, 3),
    "TWO PAIR": (20, 2),
    "PAIR": (10, 2),
    "HIGH CARD": (5, 1),
}

BOSS_MODS = [
    ("THE GOAD", "♠ DEBUFF", "♠"),
    ("THE HEAD", "♥ DEBUFF", "♥"),
    ("THE WINDOW", "♦ DEBUFF", "♦"),
    ("THE CLUB", "♣ DEBUFF", "♣"),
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
    """Balatro scoring pipeline: Base + CardChips, then Left-to-Right Jokers!"""
    if not cards:
        return ("SELECT CARDS", 0, 0, 0)
    hname, scoring = _eval_played(cards)
    chips, mult = HAND_BASE[hname]
    for r, s in scoring:
        if debuff_suit and s == debuff_suit:
            continue
        chips += CARD_CHIPS[r]

    for jtype, jval, _ in jokers:
        if jtype == "+c":
            chips += jval
        elif jtype == "+m":
            mult += jval
        elif jtype == "xm":
            mult = round(mult * jval, 1)

    total = int(round(chips * mult))
    return (hname, int(chips), mult, total)


def _best_subset(hand, jokers, debuff_suit=None):
    best_sc = -1
    best_idxs = [0]
    n = len(hand)
    for k in range(1, min(6, n + 1)):
        for comb in itertools.combinations(range(n), k):
            cards = [hand[i] for i in comb]
            _, _, _, tot = _score_pipeline(cards, jokers, debuff_suit)
            if tot > best_sc:
                best_sc = tot
                best_idxs = list(comb)
    return best_idxs


class Game:
    TITLE = "DEVIL'S ANTE"
    CONTROLS = "[←/→] Карта · [↑] Выбрать · [Space] Играть · [↓] Сброс · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.best = 1000
        self.score = 1000.0

        self.ante = 1
        self.blind_idx = 0
        self.target = 300
        self.blind_score = 0
        self.total_run_score = 0
        self.hands_left = 4
        self.discards_left = 3
        self.boss_name = ""
        self.boss_desc = ""
        self.debuff_suit = None

        self.jokers = []
        self.joker_flash_t = 0.0
        self.upg_cur = 0
        self.deck = []
        self.hand = []
        self.selected = set()
        self.cur = 0
        self.phase = "PLAY"  # PLAY | BLIND_WON | LOST
        self.last_play_txt = ""
        self.banner = ""
        self.banner_rgb = (255, 205, 135)

        self.wait_t = 0.0
        self.auto_cd = 0.72
        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.bloom_rgb = (255, 225, 95)
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 196
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.particles = []
        self.popups = []
        self._new_run()

    def _popup(self, x, y, text, rgb):
        self.popups.append([x, y, text, rgb, 1.15, 1.15])

    def _sparks(self, x, y, count, rgb0, rgb1=(185, 20, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.54)
            self.particles.append([
                x + random.uniform(-1.8, 1.8),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _new_run(self):
        self.ante = 1
        self.blind_idx = 0
        self.total_run_score = 0
        self.jokers = [
            ("+c", 30, "+30c"),
            ("+m", 6, "+6m"),
            ("xm", 2.0, "x2m"),
        ]
        self._start_blind()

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
        else:
            self.boss_name = "SMALL BLIND" if self.blind_idx == 0 else "BIG BLIND"
            self.boss_desc = ""
            self.debuff_suit = None

        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.hand = []
        self._draw_to_7()
        self.selected = set()
        self.cur = 0
        self.phase = "PLAY"
        self.last_play_txt = ""
        self.banner = "[←/→] MOVE · [↑] SELECT (1-5) · [Space] PLAY · [↓] DISCARD"
        self.banner_rgb = (255, 210, 145)

    def _draw_to_7(self):
        while len(self.hand) < 7 and self.deck:
            self.hand.append(self.deck.pop())
        self.hand.sort(key=lambda c: (-RANK_VAL[c[0]], SUITS.index(c[1])))

    def _apply_joker_upgrade(self, idx):
        jt, jv, _ = self.jokers[idx]
        if jt == "+c":
            nv = jv + 25
            self.jokers[idx] = (jt, nv, f"+{nv}c")
        elif jt == "+m":
            nv = jv + 5
            self.jokers[idx] = (jt, nv, f"+{nv}m")
        else:
            nv = round(jv + 0.5, 1)
            self.jokers[idx] = (jt, nv, f"x{nv:g}m")

    def _play_selected(self, from_user=False):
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
        self.joker_flash_t = 0.45
        self.last_play_txt = f"{hname}: {chips}c × {mult:g}m = +{pts}!"

        for i in reversed(idxs):
            self.hand.pop(i)
        self.selected.clear()
        self._draw_to_7()
        self.cur = min(self.cur, max(0, len(self.hand) - 1))

        self.score = float(1000 + self.total_run_score)
        if not self.auto_mode:
            self.best = max(self.best, 1000 + self.total_run_score)

        if self.blind_score >= self.target:
            self.phase = "BLIND_WON"
            self.upg_cur = 2  # Default highlight xMult Joker!
            self.wait_t = 0.0
            self.hitstop_t = 0.10
            self.bloom_t = 0.55
            self.bloom_rgb = (255, 235, 95)
            self.border_flash = 0.36
            self.border_flash_col = 226
            self.banner = f"BLIND DEFEATED! [←/→] PICK JOKER UPGRADE · [Space] NEXT BLIND"
            self.banner_rgb = (255, 238, 95)
            self._popup(self.w * 0.5, self.h * 0.42, f"★ +{pts} BLIND CLEAR! ★", (255, 242, 95))
            self._sparks(self.w * 0.5, self.h * 0.48, 24, (255, 240, 120), (255, 75, 120))
            if from_user:
                self.sfx.play("win")
        elif self.hands_left <= 0:
            self.phase = "LOST"
            self.wait_t = 0.0
            self.shake_t = 0.30
            self.shake_mag = 1.6
            self.bloom_t = 0.35
            self.bloom_rgb = (255, 45, 75)
            self.border_flash = 0.32
            self.border_flash_col = 196
            self.banner = f"DEVOURED BY {self.boss_name} ({self.blind_score}/{self.target}) · [Space] RETRY"
            self.banner_rgb = (255, 80, 105)
            self._sparks(self.w * 0.5, self.h * 0.48, 18, (255, 90, 110), (165, 18, 45))
            if from_user:
                self.sfx.play("crash")
        else:
            big = pts >= 400
            self.hitstop_t = 0.06 if big else 0.02
            self.bloom_t = 0.36 if big else 0.20
            self.bloom_rgb = (255, 220, 85) if big else (115, 235, 255)
            self.border_flash = 0.24 if big else 0.14
            self.border_flash_col = 220 if big else 51
            self.banner = f"SCORED +{pts} ({hname})! NEED {self.target - self.blind_score} MORE"
            self.banner_rgb = (255, 225, 105) if big else (130, 245, 195)
            self._popup(self.w * 0.5, self.h * 0.46, f"+{pts} PTS!", (255, 235, 95) if big else (115, 240, 255))
            self._sparks(self.w * 0.5, self.h * 0.52, 16 if big else 9, (255, 220, 95), (255, 65, 115))
            if from_user:
                self.sfx.play("boost" if big else "coin")

    def _discard_selected(self, from_user=False):
        if self.phase != "PLAY" or self.discards_left <= 0 or not self.hand:
            return
        if not self.selected:
            self.selected.add(self.cur)
        for i in sorted(self.selected, reverse=True):
            self.hand.pop(i)
        self.selected.clear()
        self.discards_left -= 1
        self._draw_to_7()
        self.cur = min(self.cur, max(0, len(self.hand) - 1))
        self.banner = f"DISCARDED! ({self.discards_left} LEFT) · PICK CARDS TO PLAY"
        self.banner_rgb = (165, 205, 245)
        if from_user:
            self.sfx.play("slash")

    def _next_blind(self):
        self._apply_joker_upgrade(self.upg_cur)
        self.blind_idx += 1
        if self.blind_idx > 2:
            self.blind_idx = 0
            self.ante += 1
        self._start_blind()

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.best = 1000
            self.score = 1000.0
            self._new_run()

    def on_key(self, action):
        self._take_control()
        if self.phase == "BLIND_WON":
            if action == "left":
                self.upg_cur = (self.upg_cur - 1) % len(self.jokers)
                self.sfx.play("select")
            elif action == "right":
                self.upg_cur = (self.upg_cur + 1) % len(self.jokers)
                self.sfx.play("select")
            elif action in ("action", "jump", "down"):
                self._next_blind()
                self.sfx.play("boost")
            return
        if self.phase == "LOST":
            if action in ("action", "jump", "down", "right", "left"):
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
        elif action == "jump":
            if self.cur in self.selected:
                self.selected.remove(self.cur)
                self.sfx.play("select")
            elif len(self.selected) < 5:
                self.selected.add(self.cur)
                self.sfx.play("jump")
        elif action == "action":
            self._play_selected(from_user=True)
        elif action in ("down", "slow"):
            self._discard_selected(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
        self.joker_flash_t = max(0.0, self.joker_flash_t - dt)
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

        if self.phase == "BLIND_WON":
            self.wait_t += dt
            if self.wait_t >= 1.35:
                self.upg_cur = random.randrange(len(self.jokers))
                self._next_blind()
            return
        if self.phase == "LOST":
            self.wait_t += dt
            if self.wait_t >= 1.45:
                self._new_run()
            return

        self.auto_cd -= dt
        if self.auto_cd <= 0:
            self.auto_cd = 0.52
            target_set = set(_best_subset(self.hand, self.jokers, self.debuff_suit))
            if self.selected != target_set:
                missing = sorted(target_set - self.selected)
                if missing:
                    self.cur = missing[0]
                    self.selected.add(missing[0])
                else:
                    self.selected = target_set
            else:
                self._play_selected(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Crimson-velvet Balatro table with moody spotlight & gold/crimson bloom
        bgs = []
        cx_l, cy_l = w * 0.50, h * 0.55
        bm = min(1.0, self.bloom_t / 0.45) * 0.24 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([24, 8, 14])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.58)
                dy = (r - cy_l) / max(1.0, h * 0.65)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 22 + glow * 26
                bg_ = 6 + glow * 8
                bb = 12 + glow * 14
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

        sel_cards = [self.hand[i] for i in sorted(self.selected) if i < len(self.hand)]
        hname, chips, mult, tot = _score_pipeline(sel_cards, self.jokers, self.debuff_suit)

        if h < 12:
            # Compact 7..11 row fallback
            jx = 2
            put_str(1, jx, "JOKERS:", (255, 195, 120))
            jx += 8
            for idx, (jt, _, jlbl) in enumerate(self.jokers):
                is_upg = self.phase == "BLIND_WON" and idx == self.upg_cur
                if jt == "+c":
                    fg_j, bg_j = (115, 235, 255), (20, 46, 78)
                elif jt == "+m":
                    fg_j, bg_j = (255, 115, 145), (78, 20, 38)
                else:
                    fg_j, bg_j = (255, 238, 100), (84, 52, 16)
                tok = f"▶{jlbl}◀" if is_upg else f"[{jlbl}]"
                put_str(1, jx, tok, (255, 252, 180) if is_upg else fg_j, bg_override=bg_j, max_x=w - 14)
                jx += len(tok) + 1

            hd_s = f"HND {self.hands_left} · DSC {self.discards_left}"
            put_str(1, max(jx + 1, w - len(hd_s) - 1), hd_s, (255, 225, 130))

            if sel_cards:
                p1, p2, p3, p4, p5 = f"{hname}: ", f"{chips}c", " × ", f"{mult:g}m", f" = {tot}"
                full_len = len(p1) + len(p2) + len(p3) + len(p4) + len(p5)
                fx = max(2, (w - full_len) // 2)
                put_str(2, fx, p1, (245, 220, 210))
                put_str(2, fx + len(p1), p2, (110, 230, 255), bg_override=(18, 42, 68))
                put_str(2, fx + len(p1) + len(p2), p3, (220, 175, 185))
                put_str(2, fx + len(p1) + len(p2) + len(p3), p4, (255, 105, 135), bg_override=(72, 18, 34))
                put_str(2, fx + len(p1) + len(p2) + len(p3) + len(p4), p5, (255, 240, 105))
            else:
                prev = self.last_play_txt if self.last_play_txt else f"TARGET: {self.blind_score} / {self.target} PTS · PICK 1..5 CARDS"
                prev = prev[: w - 2]
                put_str(2, max(1, (w - len(prev)) // 2), prev, (255, 210, 150))

            step_x = 6 if w >= 62 else 5
            n_cards = len(self.hand)
            cards_w = max(4, (n_cards - 1) * step_x + 4) if n_cards > 0 else 4
            x0 = max(2, (w - cards_w) // 2)
            for i, (rk, su) in enumerate(self.hand):
                cx = x0 + i * step_x
                is_sel = i in self.selected
                is_cur = i == self.cur and self.phase == "PLAY"
                is_debuff = self.debuff_suit == su
                if is_sel:
                    put_str(3, cx, "★SEL", (255, 240, 110), bg_override=(115, 42, 22))
                elif is_debuff:
                    put_str(3, cx, " X  ", (255, 85, 95))
                is_red = su in ("♥", "♦")
                fg_c = (150, 95, 105) if is_debuff else ((218, 30, 56) if is_red else (22, 24, 38))
                bg_c = (155, 135, 140) if is_debuff else ((255, 246, 205) if is_sel else (244, 240, 232))
                tok = f"{rk}{su}"
                put_str(4, cx, f"{tok:^4s}"[:4], fg_c, shake=True, bg_override=bg_c)
                if is_cur:
                    put_str(5, cx, "▲▲▲▲", (255, 230, 95))
                elif is_sel:
                    put_str(5, cx, " ── ", (255, 145, 115))
        else:
            # Spacious Balatro Crimson-Velvet Tabletop Mode (h in 12..22, w in 56..112)!
            # 1. Top Row Zone: Blind Progress Plaque (Left) + Framed Joker Rack (Right)!
            rack_h = 4 if h >= 15 else 3
            plaque_w = min(28, max(20, int(w * 0.32)))
            px = 2
            pct = min(1.0, self.blind_score / max(1, self.target))
            bw = max(8, plaque_w - 6)
            bf = int(round(pct * bw))

            # Blind Plaque Box
            bdr_p = (255, 115, 135) if self.blind_idx == 2 else (215, 155, 95)
            bg_p = (46, 12, 24) if self.blind_idx == 2 else (36, 14, 24)
            iw_p = plaque_w - 2
            put_str(1, px, "┌" + "─" * iw_p + "┐", bdr_p, bg_override=bg_p)
            b_title = f"{self.boss_name}" + (f" ({self.boss_desc})" if self.boss_desc else "")
            put(2, px, "│", bdr_p, shake=False, bg_override=bg_p)
            put_str(2, px + 1, f"{b_title:^{iw_p}s}"[:iw_p], (255, 220, 125) if self.blind_idx < 2 else (255, 115, 135), bg_override=bg_p)
            put(2, px + plaque_w - 1, "│", bdr_p, shake=False, bg_override=bg_p)

            if rack_h == 4:
                put(3, px, "│", bdr_p, shake=False, bg_override=bg_p)
                sc_s = f"{self.blind_score}/{self.target} H:{self.hands_left} D:{self.discards_left}"
                put_str(3, px + 1, f"{sc_s:^{iw_p}s}"[:iw_p], (245, 235, 220), bg_override=bg_p)
                put(3, px + plaque_w - 1, "│", bdr_p, shake=False, bg_override=bg_p)
                put_str(4, px, "└" + "─" * iw_p + "┘", bdr_p, bg_override=bg_p)
                bar_r = 5
                bar_s = f"PROGRESS: {'█' * bf}{'░' * (bw - bf)}"
                put_str(bar_r, px, bar_s[:plaque_w], (120, 255, 165) if pct >= 1.0 else (255, 185, 95))
            else:
                put_str(3, px, "└" + "─" * iw_p + "┘", bdr_p, bg_override=bg_p)
                sc_s = f"{self.blind_score}/{self.target} H:{self.hands_left} D:{self.discards_left}"
                put_str(4, px, f"{sc_s:^{plaque_w}s}"[:plaque_w], (255, 225, 130))

            # Framed Left-to-Right JOKER RACK
            rack_x0 = px + plaque_w + 2
            avail_r = w - rack_x0 - 2
            jw = min(13, max(8, (avail_r - 6) // 3))
            jgap = 3 if avail_r >= 3 * jw + 6 else 1
            j_start = rack_x0 + max(0, (avail_r - (3 * jw + 2 * jgap)) // 2)
            j_flash = self.joker_flash_t > 0
            j_meta = [
                ("CHIPS", (110, 235, 255), (18, 46, 78)),
                ("MULT", (255, 110, 145), (78, 18, 38)),
                ("X-MULT", (255, 238, 95), (86, 54, 16)),
            ]
            for ji, (jt, _, jlbl) in enumerate(self.jokers):
                jx = j_start + ji * (jw + jgap)
                jnm, jfg, jbg = j_meta[ji]
                is_upg = self.phase == "BLIND_WON" and ji == self.upg_cur
                bdr = (255, 248, 135) if (is_upg or j_flash) else jfg
                bg_c = (115, 82, 22) if is_upg else jbg
                iw_j = jw - 2
                put_str(1, jx, "┌" + "─" * iw_j + "┐", bdr, bg_override=bg_c)
                put(2, jx, "│", bdr, shake=False, bg_override=bg_c)
                put_str(2, jx + 1, f"{jlbl:^{iw_j}s}"[:iw_j], (255, 252, 195) if is_upg else jfg, bg_override=bg_c)
                put(2, jx + jw - 1, "│", bdr, shake=False, bg_override=bg_c)
                if rack_h == 4:
                    put(3, jx, "│", bdr, shake=False, bg_override=bg_c)
                    sub_j = "▲UPG▲" if is_upg else jnm
                    put_str(3, jx + 1, f"{sub_j:^{iw_j}s}"[:iw_j], (255, 245, 140) if is_upg else (220, 225, 235), bg_override=bg_c)
                    put(3, jx + jw - 1, "│", bdr, shake=False, bg_override=bg_c)
                    put_str(4, jx, "└" + "─" * iw_j + "┘", bdr, bg_override=bg_c)
                else:
                    put_str(3, jx, "└" + "─" * iw_j + "┘", bdr, bg_override=bg_c)
                if ji < 2 and jgap >= 3:
                    put(2, jx + jw + 1, "▶", (255, 215, 115), shake=False)

            # 2. Balatro Chips × Mult Engine Bar (centered vertically above hand)
            eng_r = rack_h + 2
            if sel_cards:
                t_hand = f" {hname} "
                t_chip = f" {chips:4d} CHIPS "
                t_x = " × "
                t_mult = f" {mult:g} MULT "
                t_eq = f" = {tot} PTS "
                full_l = len(t_hand) + 1 + len(t_chip) + len(t_x) + len(t_mult) + len(t_eq)
                ex = max(2, (w - full_l) // 2)
                put_str(eng_r, ex, t_hand, (255, 240, 195), bg_override=(68, 22, 36))
                ex += len(t_hand) + 1
                put_str(eng_r, ex, t_chip, (130, 240, 255), bg_override=(16, 56, 108))
                ex += len(t_chip)
                put_str(eng_r, ex, t_x, (255, 220, 225))
                ex += len(t_x)
                put_str(eng_r, ex, t_mult, (255, 145, 165), bg_override=(125, 20, 44))
                ex += len(t_mult)
                put_str(eng_r, ex, t_eq, (255, 242, 105), bg_override=(68, 48, 16))
            else:
                msg = self.last_play_txt if self.last_play_txt else f"SELECT 1..5 CARDS TO PREVIEW CHIPS × MULT · TARGET {self.target}"
                msg = msg[: w - 4]
                put_str(eng_r, max(2, (w - len(msg)) // 2), msg, (255, 215, 155))

            # 3. 7-Card Framed Hand — SELECTED CARDS PHYSICALLY POP UP!
            tall_cards = (h >= 17 and w >= 78)
            cw = 7 if (tall_cards and w >= 90) else (6 if tall_cards else 5)
            ch_h = 4 if tall_cards else 3
            gap = 2 if w >= 74 else 1
            n_cards = len(self.hand)
            tot_cw = max(cw, n_cards * cw + max(0, n_cards - 1) * gap)
            if tot_cw > w - 4:
                cw, gap = 5, 1
                ch_h = 3
                tall_cards = False
                tot_cw = max(cw, n_cards * cw + max(0, n_cards - 1) * gap)
            x0 = (w - tot_cw) // 2

            base_r = h - 2 - ch_h
            pop_lift = 2 if (base_r - eng_r >= 4) else 1

            for i, (rk, su) in enumerate(self.hand):
                cx = x0 + i * (cw + gap)
                is_sel = i in self.selected
                is_cur = i == self.cur and self.phase == "PLAY"
                is_debuff = self.debuff_suit == su
                cr = max(eng_r + 1, base_r - (pop_lift if is_sel else 0))

                if is_sel and cr - 1 > eng_r:
                    put_str(cr - 1, cx, f"{'★SEL':^{cw}s}"[:cw], (255, 240, 105), bg_override=(115, 42, 22))
                elif is_debuff and cr - 1 > eng_r:
                    put_str(cr - 1, cx, f"{'DEBUFF':^{cw}s}"[:cw], (255, 85, 95))

                is_red = su in ("♥", "♦")
                inner_w = cw - 2
                if is_debuff:
                    fg_c, bdr, bg_c = (145, 92, 102), (175, 65, 78), (155, 132, 138)
                else:
                    fg_c = (218, 28, 54) if is_red else (20, 24, 40)
                    bdr = (255, 232, 90) if is_cur else ((240, 178, 45) if is_sel else (158, 152, 146))
                    bg_c = (255, 248, 206) if is_sel else (246, 242, 234)

                put_str(cr, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                if ch_h == 4:
                    l1 = f"{rk}{su}".ljust(inner_w)[:inner_w]
                    ch_tag = "X0c" if is_debuff else f"+{CARD_CHIPS[rk]}c"
                    l2 = ch_tag.rjust(inner_w)[:inner_w]
                    put(cr + 1, cx, "│", bdr, bg_override=bg_c)
                    put_str(cr + 1, cx + 1, l1, fg_c, shake=True, bg_override=bg_c)
                    put(cr + 1, cx + cw - 1, "│", bdr, bg_override=bg_c)
                    put(cr + 2, cx, "│", bdr, bg_override=bg_c)
                    put_str(cr + 2, cx + 1, l2, (165, 60, 75) if is_debuff else (45, 115, 185), shake=True, bg_override=bg_c)
                    put(cr + 2, cx + cw - 1, "│", bdr, bg_override=bg_c)
                else:
                    tok = f"{rk}{su}"
                    mid = f"{tok:^{inner_w}s}"[:inner_w]
                    put(cr + 1, cx, "│", bdr, bg_override=bg_c)
                    put_str(cr + 1, cx + 1, mid, fg_c, shake=True, bg_override=bg_c)
                    put(cr + 1, cx + cw - 1, "│", bdr, bg_override=bg_c)
                put_str(cr + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)

                foot_r = h - 2
                if is_cur:
                    put_str(foot_r, cx, ("▲" * cw)[:cw], (255, 235, 95))
                elif is_sel:
                    put_str(foot_r, cx, ("─" * cw)[:cw], (255, 145, 115))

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
        boss_tag = f" ({self.boss_desc})" if self.boss_desc else ""
        left_h = f"ANTE {self.ante} · {self.boss_name}{boss_tag}" if not self.auto_mode else f"AUTO DEMO · ANTE {self.ante}"
        put_str(0, 1, left_h, (255, 145, 165))
        right_h = f"PTS {self.blind_score}/{self.target} · PEAK {self.best}"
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
        rows.append(f"\x1b[38;2;210;65;95;48;2;34;10;16m{'▀' * w}\x1b[0m")
        return rows
