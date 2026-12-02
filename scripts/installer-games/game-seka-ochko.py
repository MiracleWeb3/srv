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


# Authentic 36-card Soviet deck (6..A)
RANKS_36 = ["6", "7", "8", "9", "10", "J", "Q", "K", "A"]
SUITS = ["♠", "♥", "♦", "♣"]

# Authentic Soviet Ochko values: J=2, Q=3, K=4, A=11, 6..10=face!
OCHKO_VAL = {"6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 2, "Q": 3, "K": 4, "A": 11}
SEKA_VAL = {"6": 6, "7": 7, "8": 8, "9": 9, "10": 10, "J": 10, "Q": 10, "K": 10, "A": 11}


def _ochko_score(cards):
    """Returns (points, is_golden_22). Golden 22 = A+A on opening 2 cards!"""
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
                return (34 if has_joker else 33), "3 ACES!" + (" (6♠)" if has_joker else "")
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


class Game:
    TITLE = "SEKA / OCHKO 21"
    CONTROLS = "[Space/↑] Карта/Ставка · [↓] Стоп/Вскрыть · [c] Очко/Сека · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.mode = "OCHKO"  # OCHKO | SEKA

        self.deck = []
        self.player = []
        self.rival = []
        self.bet = 100
        self.pot = 0
        self.svara_count = 0
        self.in_dark = False
        self.phase = "PLAY"  # OCHKO: PLAY|DONE ; SEKA: DARK|BET|DONE
        self.note = ""
        self.banner = ""
        self.banner_rgb = (135, 225, 250)
        self.history = []

        self.wait_t = 0.0
        self.auto_cd = 0.72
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

    def _hist(self, msg):
        self.history.append(msg)
        if len(self.history) > 5:
            self.history = self.history[-5:]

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

    def _fresh_deck(self):
        self.deck = [(r, s) for r in RANKS_36 for s in SUITS]
        random.shuffle(self.deck)

    def _deal(self, keep_svara=False):
        if self.bankroll < 100:
            self.bankroll = 1000
        self._fresh_deck()
        if not keep_svara:
            self.svara_count = 0
            self.pot = 0

        if self.mode == "OCHKO":
            self.bet = 100
            self.bankroll -= self.bet
            self.pot = self.bet * 2
            self.player = [self.deck.pop(), self.deck.pop()]
            self.rival = [self.deck.pop(), self.deck.pop()]
            self.phase = "PLAY"
            self.in_dark = False
            pts, gold = _ochko_score(self.player)
            self.note = "36-CARD OCHKO: J=2 Q=3 K=4 A=11 · A+A=GOLD 22!"
            self.banner = "[Space/↑] HIT (ЕЩЕ) · [↓] STAND (ХВАТИТ) · [c] SEKA"
            self.banner_rgb = (135, 225, 250)
            if gold or pts == 21:
                self._ochko_finish(from_user=not self.auto_mode)
        else:
            ante = 50
            self.bankroll -= ante
            self.pot += ante * 2
            self.player = [self.deck.pop() for _ in range(3)]
            self.rival = [self.deck.pop() for _ in range(3)]
            self.phase = "DARK"
            self.in_dark = True
            self.note = "SEKA 36K: 6♠=JOKER · DARK=BLIND BET · TIE=SVARA!"
            sv_tag = f"SVARA x{self.svara_count}! " if self.svara_count > 0 else ""
            self.banner = f"{sv_tag}[↑] DARK BET (+50) · [Space] LOOK CARDS · [c] OCHKO"
            self.banner_rgb = (255, 215, 95) if self.svara_count > 0 else (135, 225, 250)

        self.score = float(self.bankroll)

    def _ochko_hit(self, from_user=False):
        self.player.append(self.deck.pop())
        if from_user:
            self.sfx.play("select")
        pts, _ = _ochko_score(self.player)
        if pts > 21:
            self.phase = "DONE"
            self.wait_t = 0.0
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.bloom_t = 0.30
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.banner = f"ПЕРЕБОР ({pts})! -{self.bet} CR · [Space] DEAL"
            self.banner_rgb = (255, 80, 105)
            self._hist(f"OCHKO BUST {pts} -{self.bet}")
            self._sparks(self.w * 0.38, self.h * 0.65, 14, (255, 115, 110), (225, 35, 65))
            if from_user:
                self.sfx.play("crash")
        elif pts == 21:
            self._ochko_finish(from_user=from_user)

    def _ochko_finish(self, from_user=False):
        p_pts, p_gold = _ochko_score(self.player)
        d_pts, d_gold = _ochko_score(self.rival)
        if not p_gold:
            while not d_gold and d_pts < 17:
                self.rival.append(self.deck.pop())
                d_pts, d_gold = _ochko_score(self.rival)

        self.phase = "DONE"
        self.wait_t = 0.0

        if p_gold:
            win = self.bet * 3
            self.bankroll += win
            self.hitstop_t = 0.10
            self.bloom_t = 0.55
            self.bloom_rgb = (255, 240, 85)
            self.border_flash = 0.36
            self.border_flash_col = 226
            self.banner = f"★ GOLDEN 22 (A+A)! +{win - self.bet} CR · [Space] DEAL"
            self.banner_rgb = (255, 238, 90)
            self._hist(f"GOLD 22! +{win - self.bet}")
            self._popup(self.w * 0.38, self.h * 0.50, "★ GOLDEN 22! ★", (255, 242, 95))
            self._sparks(self.w * 0.38, self.h * 0.50, 24, (255, 245, 130), (90, 245, 165))
            if from_user:
                self.sfx.play("win")
        elif d_gold:
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.bloom_t = 0.30
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.banner = f"BANKER GOLDEN 22! -{self.bet} CR · [Space] DEAL"
            self.banner_rgb = (255, 80, 105)
            self._hist(f"DLR GOLD 22 -{self.bet}")
            if from_user:
                self.sfx.play("crash")
        elif d_pts > 21 or p_pts > d_pts:
            self.bankroll += self.bet * 2
            self.bloom_t = 0.28
            self.bloom_rgb = (105, 255, 165)
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.banner = f"YOU WIN ({p_pts} vs {d_pts})! +{self.bet} CR · [Space] DEAL"
            self.banner_rgb = (120, 255, 165)
            self._hist(f"OCHKO {p_pts}>{d_pts} +{self.bet}")
            self._popup(self.w * 0.38, self.h * 0.55, f"+{self.bet} CR", (125, 255, 175))
            self._sparks(self.w * 0.38, self.h * 0.55, 14, (145, 255, 185), (45, 195, 125))
            if from_user:
                self.sfx.play("coin")
        else:
            self.shake_t = 0.18
            self.shake_mag = 1.0
            self.border_flash = 0.20
            self.border_flash_col = 196
            tie_s = "TIE->BANKER" if p_pts == d_pts else "BANKER WINS"
            self.banner = f"{tie_s} ({d_pts} vs {p_pts}) · [Space] DEAL"
            self.banner_rgb = (255, 90, 110)
            self._hist(f"OCHKO {p_pts}<={d_pts} -{self.bet}")
            if from_user:
                self.sfx.play("crash")

        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def _seka_bet(self, dark_raise=False, from_user=False):
        if dark_raise:
            amt = min(50, self.bankroll)
            self.bankroll -= amt
            self.pot += amt * 3  # Rival pays 2x against Dark bet!
            self.in_dark = True
            self.phase = "BET"
            self.banner = f"DARK BET x2! POT {self.pot} · [Space] LOOK/RAISE · [↓] SHOWDOWN"
            self.banner_rgb = (255, 210, 90)
            self._hist(f"DARK BET POT {self.pot}")
            if from_user:
                self.sfx.play("boost")
            return

        if self.in_dark:
            self.in_dark = False
            self.phase = "BET"
            _, p_lbl = _seka_score(self.player)
            self.banner = f"HAND: {p_lbl} · [Space/↑] RAISE +50 · [↓] SHOWDOWN · [←] FOLD"
            self.banner_rgb = (135, 225, 250)
            if from_user:
                self.sfx.play("select")
            return

        amt = min(50, self.bankroll)
        if amt <= 0:
            self._seka_showdown(from_user=from_user)
            return
        self.bankroll -= amt
        self.pot += amt
        r_sc, _ = _seka_score(self.rival)
        if r_sc < 18 and random.random() < 0.45:
            self.phase = "DONE"
            self.wait_t = 0.0
            self.bankroll += self.pot
            self.bloom_t = 0.30
            self.bloom_rgb = (110, 255, 175)
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.banner = f"RIVAL FOLDS! +{self.pot} CR POT · [Space] DEAL"
            self.banner_rgb = (120, 255, 165)
            self._hist(f"SEKA FOLD +{self.pot}")
            self._popup(self.w * 0.38, self.h * 0.50, f"+{self.pot} CR!", (125, 255, 175))
            self._sparks(self.w * 0.38, self.h * 0.50, 14, (150, 255, 185), (50, 200, 125))
            if from_user:
                self.sfx.play("coin")
            self.score = float(self.bankroll)
            if not self.auto_mode:
                self.best = max(self.best, self.bankroll)
        else:
            self.pot += amt
            self.banner = f"RIVAL CALLS! POT {self.pot} · [Space/↑] RAISE · [↓] SHOWDOWN"
            self.banner_rgb = (255, 225, 105)
            if from_user:
                self.sfx.play("jump")

    def _seka_showdown(self, from_user=False):
        self.in_dark = False
        p_sc, p_lbl = _seka_score(self.player)
        r_sc, r_lbl = _seka_score(self.rival)

        if p_sc == r_sc:
            self.svara_count += 1
            self.hitstop_t = 0.08
            self.bloom_t = 0.48
            self.bloom_rgb = (255, 205, 65)
            self.border_flash = 0.34
            self.border_flash_col = 220
            self._hist(f"SVARA x{self.svara_count}! ({p_sc})")
            self._popup(self.w * 0.38, self.h * 0.45, f"★ SVARA x{self.svara_count}! ★", (255, 225, 80))
            self._sparks(self.w * 0.38, self.h * 0.48, 20, (255, 220, 80), (255, 110, 65))
            if from_user:
                self.sfx.play("boost")
            self._deal(keep_svara=True)
            return

        self.phase = "DONE"
        self.wait_t = 0.0
        if p_sc > r_sc:
            self.bankroll += self.pot
            big = self.svara_count > 0 or p_sc >= 31
            self.hitstop_t = 0.08 if big else 0.03
            self.bloom_t = 0.48 if big else 0.28
            self.bloom_rgb = (255, 235, 95) if big else (105, 255, 170)
            self.border_flash = 0.32 if big else 0.22
            self.border_flash_col = 226 if big else 82
            self.banner = f"SEKA WIN ({p_lbl} > {r_lbl}) +{self.pot} CR! · [Space] DEAL"
            self.banner_rgb = (255, 235, 95) if big else (120, 255, 165)
            self._hist(f"SEKA {p_sc}>{r_sc} +{self.pot}")
            self._popup(self.w * 0.38, self.h * 0.50, f"+{self.pot} CR!", (255, 240, 105))
            self._sparks(self.w * 0.38, self.h * 0.50, 18 if big else 12, (255, 240, 120), (85, 245, 165))
            if from_user:
                self.sfx.play("win" if big else "coin")
        else:
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.bloom_t = 0.28
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.banner = f"RIVAL WINS ({r_lbl} > {p_lbl}) · [Space] DEAL"
            self.banner_rgb = (255, 85, 105)
            self._hist(f"SEKA {p_sc}<{r_sc} LOST")
            if from_user:
                self.sfx.play("crash")

        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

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
        if action == "slow":
            self.mode = "SEKA" if self.mode == "OCHKO" else "OCHKO"
            self.sfx.play("boost")
            self._deal()
            return
        if self.phase == "DONE":
            if action in ("action", "jump", "down", "right", "left"):
                self._deal()
                self.sfx.play("select")
            return

        if self.mode == "OCHKO":
            if action in ("action", "jump"):
                self._ochko_hit(from_user=True)
            elif action == "down":
                self._ochko_finish(from_user=True)
        else:
            if self.phase == "DARK":
                if action == "jump":
                    self._seka_bet(dark_raise=True, from_user=True)
                elif action in ("action", "right"):
                    self._seka_bet(dark_raise=False, from_user=True)
                elif action == "down":
                    self._seka_showdown(from_user=True)
            else:
                if action in ("action", "jump", "right"):
                    self._seka_bet(dark_raise=False, from_user=True)
                elif action == "down":
                    self._seka_showdown(from_user=True)
                elif action == "left":
                    self.phase = "DONE"
                    self.wait_t = 0.0
                    self.banner = "FOLDED SEKA POT · [Space] DEAL NEXT"
                    self.banner_rgb = (235, 145, 130)
                    self.sfx.play("deflect")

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
                if random.random() < 0.35:
                    self.mode = "SEKA" if self.mode == "OCHKO" else "OCHKO"
                self._deal()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.68
                if self.mode == "OCHKO":
                    pts, _ = _ochko_score(self.player)
                    if pts < 17:
                        self._ochko_hit(from_user=False)
                    else:
                        self._ochko_finish(from_user=False)
                else:
                    if self.phase == "DARK":
                        self._seka_bet(dark_raise=(random.random() < 0.35), from_user=False)
                    else:
                        p_sc, _ = _seka_score(self.player)
                        if p_sc >= 22 and self.pot < 300 and random.random() < 0.5:
                            self._seka_bet(dark_raise=False, from_user=False)
                        else:
                            self._seka_showdown(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Vintage Soviet olive-green baize with warm overhead lamp spotlight
        bgs = []
        cx_l, cy_l = w * 0.36, h * 0.50
        bm = min(1.0, self.bloom_t / 0.45) * 0.22 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([14, 16, 12])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.56)
                dy = (r - cy_l) / max(1.0, h * 0.64)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 10 + glow * 12
                bg_ = 19 + glow * 20
                bb = 12 + glow * 11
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

        def draw_framed_card(top_r, cx, card, face_down=False, tall=False, max_x=None):
            lim = w if max_x is None else max_x
            cw = 6 if tall else 5
            ch_h = 4 if tall else 3
            if cx + cw >= lim or top_r + ch_h > h - 1:
                return
            inner_w = cw - 2
            if face_down:
                bdr = (195, 130, 95)
                bg_c = (56, 26, 24)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                for rr in range(1, ch_h - 1):
                    put_str(top_r + rr, cx, "│" + ("░▒▓▒"[:inner_w]) + "│", (165, 95, 78), shake=True, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr, shake=True, bg_override=bg_c)
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                is_joker = self.mode == "SEKA" and rk == "6" and su == "♠"
                fg_c = (205, 35, 220) if is_joker else ((218, 32, 52) if is_red else (22, 26, 36))
                bdr = (230, 125, 255) if is_joker else (160, 148, 124)
                bg_c = (255, 242, 195) if is_joker else (246, 241, 224)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr, shake=True, bg_override=bg_c)
                if tall:
                    l1 = f"{rk}{su}".ljust(inner_w)[:inner_w]
                    l2 = ("JKR!" if is_joker else f"{su}{rk}".rjust(inner_w))[:inner_w]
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
            side_x = max(36, w - 17)
            m1 = "[OCHKO 21]" if self.mode == "OCHKO" else " OCHKO 21 "
            m2 = "[SEKA 3K]" if self.mode == "SEKA" else " SEKA 3K "
            put_str(1, 2, m1, (255, 240, 115) if self.mode == "OCHKO" else (120, 150, 125), bg_override=(38, 52, 28) if self.mode == "OCHKO" else None)
            put_str(1, 13, m2, (255, 240, 115) if self.mode == "SEKA" else (120, 150, 125), bg_override=(58, 38, 24) if self.mode == "SEKA" else None)
            put_str(1, 24, f"POT {self.pot}", (255, 220, 95), max_x=side_x - 1)

            def draw_mini(row, x0, cards, hide_all=False, hide_after_first=False):
                cx = x0
                for idx, (rk, su) in enumerate(cards):
                    if cx + 4 >= side_x:
                        break
                    if hide_all or (hide_after_first and idx >= 1):
                        put_str(row, cx, " ▓▓ ", (165, 115, 90), shake=True, bg_override=(48, 28, 24))
                    else:
                        is_joker = self.mode == "SEKA" and rk == "6" and su == "♠"
                        fg_c = (210, 45, 220) if is_joker else ((220, 35, 55) if su in ("♥", "♦") else (22, 26, 36))
                        bg_c = (255, 245, 195) if is_joker else (244, 240, 226)
                        tok = f"{rk}{su}"
                        put_str(row, cx, f"{tok:^4s}"[:4], fg_c, shake=True, bg_override=bg_c)
                    cx += 5

            hide_r = self.phase != "DONE"
            if self.mode == "OCHKO":
                d_pts, d_gold = _ochko_score(self.rival)
                d_s = f"{OCHKO_VAL[self.rival[0][0]]}+?" if hide_r else ("G22" if d_gold else f"{d_pts:3d}")
                put_str(2, 2, f"BANKER({d_s:>3s})", (235, 175, 155))
                draw_mini(2, 15, self.rival, hide_after_first=hide_r)
                p_pts, p_gold = _ochko_score(self.player)
                p_s = "G22" if p_gold else f"{p_pts:3d}"
                put_str(4, 2, f"YOU   ({p_s:>3s})", (125, 255, 185))
                draw_mini(4, 15, self.player)
            else:
                r_sc, _ = _seka_score(self.rival)
                r_s = "???" if hide_r else f"{r_sc:3d}"
                put_str(2, 2, f"RIVAL ({r_s:>3s})", (235, 175, 155))
                draw_mini(2, 15, self.rival, hide_all=hide_r)
                p_sc, _ = _seka_score(self.player)
                p_s = "DRK" if self.in_dark else f"{p_sc:3d}"
                put_str(4, 2, f"YOU   ({p_s:>3s})", (125, 255, 185))
                draw_mini(4, 15, self.player, hide_all=self.in_dark)

            if self.mode == "SEKA" and self.svara_count > 0:
                put_str(3, 6, f"★ SVARA x{self.svara_count}! POT {self.pot} ★", (255, 225, 85), max_x=side_x - 1)
            elif self.mode == "SEKA" and self.in_dark:
                put_str(3, 6, "◆ DARK BET (2x CALL) ◆", (255, 190, 95), max_x=side_x - 1)
            elif self.mode == "OCHKO" and _ochko_score(self.player)[1]:
                put_str(3, 6, "★ GOLDEN OCHKO 22 (A+A) ★", (255, 238, 90), max_x=side_x - 1)

            put_str(5, 2, self.note[: max(1, side_x - 3)], (155, 200, 165), max_x=side_x - 1)

            for r in range(1, h - 1):
                put(r, side_x - 1, "│", (54, 78, 52), shake=False)
            side = (
                [("OCHKO 36K", (255, 225, 100)), ("J=2 Q=3 K=4", (165, 215, 175)), ("A=11 · 6-10", (165, 215, 175)), ("A+A = GOLD22", (255, 235, 95)), ("[c] -> SEKA", (125, 225, 245))]
                if self.mode == "OCHKO"
                else [("SEKA 3-CARD", (255, 225, 100)), ("6♠ = JOKER+11", (235, 130, 255)), ("TRIPS > 31", (165, 215, 175)), ("TIE -> SVARA!", (255, 190, 90)), ("[c] -> OCHKO", (125, 225, 245))]
            )
            for idx, (stxt, scol) in enumerate(side):
                if 1 + idx < h - 1:
                    put_str(1 + idx, side_x, stxt, scol, max_x=w - 1)
        else:
            # Spacious Soviet Street-Table Mode (h in 12..22, w in 56..112)!
            tall_cards = (h >= 17 and w >= 86)
            cw = 6 if tall_cards else 5
            ch_h = 4 if tall_cards else 3
            gap = 2 if w >= 80 else 1
            show_panel = w >= 72
            table_w = (w - 24) if show_panel else w
            side_x = table_w + 1

            # Row 1: Mode Switch Tabs
            m1 = "[ ★ OCHKO 21 (36K) ]" if self.mode == "OCHKO" else "   OCHKO 21 (36K)   "
            m2 = "[ ★ SEKA 3K (SVARA) ]" if self.mode == "SEKA" else "   SEKA 3K (SVARA)   "
            put_str(1, 2, m1, (255, 245, 125) if self.mode == "OCHKO" else (120, 155, 125), bg_override=(44, 62, 30) if self.mode == "OCHKO" else None, max_x=table_w - 1)
            put_str(1, 24, m2, (255, 245, 125) if self.mode == "SEKA" else (120, 155, 125), bg_override=(68, 42, 24) if self.mode == "SEKA" else None, max_x=table_w - 1)

            # Vertical positions
            r_top = 3
            mid_r = max(r_top + ch_h + 1, (h - 2) // 2)
            p_top = min(h - 2 - ch_h, max(mid_r + 2, h - ch_h - 2))
            if p_top < mid_r + 1:
                mid_r = r_top + ch_h
                p_top = min(h - 2 - ch_h, mid_r + 1)

            # Banker / Rival framed hand
            hide_r = self.phase != "DONE"
            if self.mode == "OCHKO":
                d_pts, d_gold = _ochko_score(self.rival)
                d_lbl = f"{OCHKO_VAL[self.rival[0][0]]}+?" if hide_r else ("GOLD 22!" if d_gold else f"{d_pts} PTS")
                put_str(r_top, 2, "BANKER", (240, 175, 155))
                put_str(r_top + 1, 2, d_lbl, (255, 225, 115))
                for idx, card in enumerate(self.rival):
                    draw_framed_card(r_top, 14 + idx * (cw + gap), card, face_down=(hide_r and idx >= 1), tall=tall_cards, max_x=table_w)
            else:
                r_sc, r_lbl = _seka_score(self.rival)
                put_str(r_top, 2, "RIVAL", (240, 175, 155))
                put_str(r_top + 1, 2, "HIDDEN" if hide_r else r_lbl[:11], (255, 225, 115))
                for idx, card in enumerate(self.rival):
                    draw_framed_card(r_top, 14 + idx * (cw + gap), card, face_down=hide_r, tall=tall_cards, max_x=table_w)

            # Center Pot & Special Status Ribbon (Golden 22 / Svara / Dark)
            if self.mode == "SEKA" and self.svara_count > 0:
                rib = f"★ SVARA x{self.svara_count}! POT {self.pot} CR ★"
                rcol, rbg = (255, 240, 95), (82, 46, 16)
            elif self.mode == "SEKA" and self.in_dark:
                rib = f"◆ PLAYING IN THE DARK (2x CALL) · POT {self.pot} CR ◆"
                rcol, rbg = (255, 210, 95), (56, 36, 18)
            elif self.mode == "OCHKO" and _ochko_score(self.player)[1]:
                rib = f"★ GOLDEN OCHKO 22 (A+A)! 2:1 PAYOUT ★"
                rcol, rbg = (255, 245, 95), (84, 62, 16)
            else:
                chips = "◉" * min(6, max(1, self.pot // 50))
                rib = f"{chips}  TABLE POT: {self.pot} CR  {chips}"
                rcol, rbg = (255, 225, 105), (26, 44, 24)
            rib = rib[: max(1, table_w - 4)]
            put_str(mid_r, max(2, (table_w - len(rib)) // 2), rib, rcol, bg_override=rbg, max_x=table_w - 1)

            # Player framed hand
            if self.mode == "OCHKO":
                p_pts, p_gold = _ochko_score(self.player)
                p_lbl = "GOLD 22!" if p_gold else f"{p_pts} PTS"
                put_str(p_top, 2, "YOU", (125, 255, 185))
                put_str(p_top + 1, 2, p_lbl, (255, 240, 105) if p_gold else (155, 245, 200))
                for idx, card in enumerate(self.player):
                    draw_framed_card(p_top, 14 + idx * (cw + gap), card, face_down=False, tall=tall_cards, max_x=table_w)
            else:
                p_sc, p_lbl = _seka_score(self.player)
                put_str(p_top, 2, "YOU", (125, 255, 185))
                put_str(p_top + 1, 2, "IN DARK" if self.in_dark else p_lbl[:11], (255, 205, 95) if self.in_dark else (155, 245, 200))
                for idx, card in enumerate(self.player):
                    draw_framed_card(p_top, 14 + idx * (cw + gap), card, face_down=self.in_dark, tall=tall_cards, max_x=table_w)

            # Rule hint above banner
            put_str(h - 2, 2, self.note[: max(1, table_w - 3)], (155, 205, 165), max_x=table_w - 1)

            # Right Panel: Soviet 36-Card Rules + History
            if show_panel:
                for rr in range(1, h - 1):
                    put(rr, side_x - 1, "│", (54, 82, 52), shake=False)
                pw = w - side_x - 1
                if self.mode == "OCHKO":
                    rules = [
                        ("OCHKO 21 (36K)", (255, 225, 100)),
                        ("6..10 = FACE VALUE", (175, 220, 180)),
                        ("J = 2 · Q = 3 · K = 4", (175, 220, 180)),
                        ("ACE = 11 PTS", (175, 220, 180)),
                        ("A+A = GOLDEN 22!", (255, 238, 95)),
                        ("GOLD 22 PAYS 2:1", (255, 238, 95)),
                        ("[c] SWITCH TO SEKA", (125, 225, 245)),
                    ]
                else:
                    rules = [
                        ("SEKA 3-CARD (36K)", (255, 225, 100)),
                        ("6♠ = JOKER (+11)", (235, 130, 255)),
                        ("3 ACES > TRIPS > 31", (175, 220, 180)),
                        ("MAX SAME-SUIT SUM", (175, 220, 180)),
                        ("DARK = BLIND 2x", (255, 205, 105)),
                        ("TIE -> SVARA POT!", (255, 225, 90)),
                        ("[c] SWITCH TO OCHKO", (125, 225, 245)),
                    ]
                for ri, (rt, rc) in enumerate(rules):
                    if 1 + ri < h - 1:
                        put_str(1 + ri, side_x, rt[:pw], rc, max_x=w - 1)
                if h >= 13:
                    put_str(8, side_x, "─" * min(pw, 21), (54, 82, 52), max_x=w - 1)
                    put_str(9, side_x, "RECENT HANDS", (165, 215, 175), max_x=w - 1)
                    for hi, htxt in enumerate(self.history[-(h - 11):]):
                        if 10 + hi < h - 1:
                            put_str(10 + hi, side_x, htxt[:pw], (185, 215, 190), max_x=w - 1)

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
        left_h = f"36K {self.mode} · POT {self.pot}" if not self.auto_mode else f"AUTO DEMO · SOVIET {self.mode}"
        put_str(0, 1, left_h, (150, 240, 165))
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
        rows.append(f"\x1b[38;2;155;105;56;48;2;24;16;10m{'▀' * w}\x1b[0m")
        return rows
