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


RANKS = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"]
SUITS = ["♠", "♥", "♦", "♣"]
BETS = [
    ("PLAYER", "P 1:1", "PLAYER 1:1", (115, 205, 255)),
    ("BANKER", "B .95", "BANKER .95:1", (255, 105, 120)),
    ("TIE", "T 8:1", "TIE 8:1", (115, 245, 165)),
    ("SUPER6", "S6 12x", "SUPER 6 12:1", (255, 215, 90)),
]
WAGERS = [50, 100, 200, 500]


def _card_val(card):
    r = card[0]
    if r == "A":
        return 1
    if r in ("10", "J", "Q", "K"):
        return 0
    return int(r)


def _bac_tot(cards):
    return sum(_card_val(c) for c in cards) % 10


def _peek_glyph(card):
    """Authentic Macau squeeze edge hint without spoiling exact rank."""
    r = card[0]
    if r in ("J", "Q", "K"):
        return "PIC"
    if r == "A":
        return " 1 "
    if r in ("2", "3"):
        return "2-3"
    if r in ("4", "5"):
        return "2LG"
    if r in ("6", "7", "8"):
        return "3LG"
    return "4LG"


def _compute_big_eye_boy(big_road):
    """Authentic Macau Big Eye Boy derived road (step k=1): 'R'=pattern/symmetry, 'B'=chaos."""
    entries = []
    for c_idx in range(len(big_road)):
        col_len = len(big_road[c_idx])
        for r_idx in range(col_len):
            # Big Eye Boy starts at col 1 row 1 (2nd col, 2nd row) OR col 2 row 0 (3rd col, 1st row)
            if c_idx == 0 or (c_idx == 1 and r_idx == 0):
                continue
            if r_idx == 0:
                # Top of new column: compare depths of previous two columns (c-1 vs c-2)
                d1 = len(big_road[c_idx - 1])
                d2 = len(big_road[c_idx - 2])
                entries.append("R" if d1 == d2 else "B")
            else:
                # Going down a streak: check cell at (c-1, r) vs (c-1, r-1)
                prev_len = len(big_road[c_idx - 1])
                has_cur = r_idx < prev_len
                has_above = (r_idx - 1) < prev_len
                entries.append("R" if (has_cur or not has_above) else "B")

    # Fold entries into derived columns (switch column on R <-> B)
    cols = []
    for e in entries:
        if not cols or cols[-1][0] != e:
            cols.append([e])
        else:
            cols[-1].append(e)
    return cols


class Game:
    TITLE = "BACCARAT PUNTO BANCO"
    CONTROLS = "[←/→] Ставка · [Space] Deal/Squeeze · [↑] Размер · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.bet_idx = 1    # BANKER default (1.06% HE)
        self.wager_idx = 1  # 100 CR

        self.shoe = []
        self.player = []
        self.banker = []
        self.phase = "BET"  # BET | SQUEEZE | DONE
        self.squeeze_t = 0.0
        self.squeeze_dur = 0.95
        self.rule_note = "8-DECK SHOE · MACAU 3RD-CARD TABLEAU"
        self.banner = "[←/→] CHOOSE BET · [Space] DEAL"
        self.banner_rgb = (135, 225, 250)

        # Live Macau Trend Boards: Bead Plate + Big Road + Big Eye Boy
        self.bead = []       # list of ("P"|"B"|"T", is_super6)
        self.big_road = []   # list of columns: [ [winner, ties_count], ... ]
        self.big_eye = []    # list of columns: ["R"|"B", ...]

        self.wait_t = 0.0
        self.auto_cd = 0.55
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
        self._build_shoe()
        self._deal(from_user=False)

    def _build_shoe(self):
        self.shoe = [(r, s) for _ in range(8) for r in RANKS for s in SUITS]
        random.shuffle(self.shoe)

    def _draw(self):
        if len(self.shoe) < 28:
            self._build_shoe()
        return self.shoe.pop()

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

    def _record_road(self, winner, is_s6):
        self.bead.append((winner, is_s6))
        if len(self.bead) > 96:
            self.bead = self.bead[-96:]
        if winner == "T":
            if self.big_road and self.big_road[-1]:
                self.big_road[-1][-1][1] += 1
            return
        if not self.big_road or self.big_road[-1][0][0] != winner:
            self.big_road.append([[winner, 0]])
        else:
            self.big_road[-1].append([winner, 0])
        if len(self.big_road) > 36:
            self.big_road = self.big_road[-36:]
        self.big_eye = _compute_big_eye_boy(self.big_road)

    def _current_bet_amt(self):
        return min(self.bankroll, WAGERS[self.wager_idx])

    def _deal(self, from_user=False):
        if self.bankroll < 50:
            self.bankroll = 1000
        self.active_bet = self._current_bet_amt()
        self.active_side = BETS[self.bet_idx][0]
        self.bankroll -= self.active_bet

        self.player = [self._draw(), self._draw()]
        self.banker = [self._draw(), self._draw()]
        pt = _bac_tot(self.player)
        bt = _bac_tot(self.banker)

        # Exact Vegas/Macau Punto Banco 3rd-card drawing tableau
        if pt in (8, 9) or bt in (8, 9):
            self.rule_note = f"NATURAL! P={pt} vs B={bt} (BOTH STAND)"
        else:
            p3 = None
            if pt <= 5:
                p3 = self._draw()
                self.player.append(p3)
            if p3 is None:
                if bt <= 5:
                    self.banker.append(self._draw())
                    self.rule_note = f"P STOOD ({pt}) · B DREW ON {bt}"
                else:
                    self.rule_note = f"BOTH STOOD: P={pt} · B={bt}"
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
                    self.rule_note = f"P3={p3[0]}({v3}) · B DREW ON {bt}"
                else:
                    self.rule_note = f"P3={p3[0]}({v3}) · B STOOD ON {bt}"

        self.phase = "SQUEEZE"
        self.squeeze_t = 0.0
        self.banner = "SQUEEZING CARDS... [Space] SNAP REVEAL"
        self.banner_rgb = (255, 225, 110)
        if from_user:
            self.sfx.play("select")

    def _settle(self, from_user=False):
        self.phase = "DONE"
        self.wait_t = 0.0
        pt = _bac_tot(self.player)
        bt = _bac_tot(self.banker)
        if pt > bt:
            winner = "P"
        elif bt > pt:
            winner = "B"
        else:
            winner = "T"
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
        win_lbl = "SUPER 6!" if is_s6 else ("NATURAL " + ("PLAYER" if winner == "P" else "BANKER") if is_nat and winner != "T" else ("PLAYER" if winner == "P" else ("BANKER" if winner == "B" else "TIE")))

        if net > 0:
            big = net >= bet * 4 or is_nat
            self.hitstop_t = 0.08 if big else 0.03
            self.bloom_t = 0.50 if big else 0.28
            self.bloom_rgb = (255, 235, 95) if big else (105, 255, 165)
            self.border_flash = 0.32 if big else 0.22
            self.border_flash_col = 226 if big else 82
            self.banner = f"{win_lbl} ({pt}-{bt}) +{net} CR! · [Space] DEAL"
            self.banner_rgb = (255, 235, 95) if big else (120, 255, 165)
            self._popup(self.w * 0.28, self.h * 0.45, f"+{net} CR!", (255, 240, 105))
            self._sparks(self.w * 0.30, self.h * 0.48, 20 if big else 12, (255, 240, 120), (90, 245, 165))
            if from_user:
                self.sfx.play("win" if big else "coin")
        elif net == 0:
            self.banner = f"TIE PUSH ({pt}-{bt}) · [Space] DEAL"
            self.banner_rgb = (175, 215, 245)
            if from_user:
                self.sfx.play("select")
        else:
            self.shake_t = 0.20
            self.shake_mag = 1.1
            self.bloom_t = 0.28
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.22
            self.border_flash_col = 196
            self.banner = f"{win_lbl} ({pt}-{bt}) -{bet} CR · [Space] DEAL"
            self.banner_rgb = (255, 90, 110)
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
            self.phase = "BET"
            self.banner = "[←/→] CHOOSE BET · [Space] DEAL"
            self.banner_rgb = (135, 225, 250)

    def on_key(self, action):
        self._take_control()
        if self.phase == "SQUEEZE":
            if action in ("action", "jump"):
                self.squeeze_t = self.squeeze_dur
                self._settle(from_user=True)
            return
        if action == "left":
            self.bet_idx = (self.bet_idx - 1) % len(BETS)
            self.sfx.play("select")
            if self.phase == "DONE":
                self.phase = "BET"
                self.banner = f"BET: {BETS[self.bet_idx][0]} {self._current_bet_amt()} CR · [Space] DEAL"
                self.banner_rgb = BETS[self.bet_idx][3]
        elif action == "right":
            self.bet_idx = (self.bet_idx + 1) % len(BETS)
            self.sfx.play("select")
            if self.phase == "DONE":
                self.phase = "BET"
                self.banner = f"BET: {BETS[self.bet_idx][0]} {self._current_bet_amt()} CR · [Space] DEAL"
                self.banner_rgb = BETS[self.bet_idx][3]
        elif action in ("jump", "down"):
            d = 1 if action == "jump" else -1
            self.wager_idx = (self.wager_idx + d) % len(WAGERS)
            self.sfx.play("select")
            self.banner = f"WAGER: {self._current_bet_amt()} CR ON {BETS[self.bet_idx][0]} · [Space] DEAL"
            self.banner_rgb = (255, 225, 105)
        elif action in ("action", "slow"):
            self._deal(from_user=True)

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

        if self.phase == "SQUEEZE":
            self.squeeze_t += dt
            if self.squeeze_t >= self.squeeze_dur:
                self._settle(from_user=not self.auto_mode)
            return

        if self.phase == "DONE":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.35:
                self.bet_idx = random.choices([0, 1, 2, 3], weights=[40, 46, 8, 6])[0]
                self._deal(from_user=False)
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.60
                self._deal(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Macau VIP sapphire-emerald velvet felt with lamp vignette & bloom
        bgs = []
        cx_l, cy_l = w * 0.30, h * 0.48
        bm = min(1.0, self.bloom_t / 0.45) * 0.22 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([10, 14, 22])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.55)
                dy = (r - cy_l) / max(1.0, h * 0.65)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.80)
                br = 7 + glow * 8
                bg_ = 15 + glow * 16
                bb = 22 + glow * 22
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

        prog = 1.0 if self.phase != "SQUEEZE" else min(1.0, self.squeeze_t / max(0.01, self.squeeze_dur))
        p_vis = prog >= 0.85
        b_vis = prog >= 0.95

        def draw_mini_cards(row, x0, cards, delay_offset, max_x):
            cx = x0
            for idx, card in enumerate(cards):
                if cx + 4 >= max_x:
                    break
                c_prog = (prog - delay_offset - idx * 0.16) / 0.34
                if c_prog < 0.25:
                    for i, ch in enumerate(" ▓▓ "):
                        put(row, cx + i, ch, (105, 130, 195), bg_override=(26, 32, 62))
                elif c_prog < 0.80:
                    pk = f"▒{_peek_glyph(card)[:3]}"
                    for i, ch in enumerate(pk):
                        put(row, cx + i, ch, (255, 225, 120), bg_override=(55, 62, 92))
                else:
                    rk, su = card
                    is_red = su in ("♥", "♦")
                    fg_c = (225, 38, 62) if is_red else (22, 28, 42)
                    tok = f"{rk}{su}"
                    pad_s = f"{tok:^4s}" if len(tok) <= 3 else tok[:4]
                    for i, ch in enumerate(pad_s):
                        put(row, cx + i, ch, fg_c, bg_override=(244, 242, 234))
                cx += 5

        def draw_squeeze_framed_card(top_r, cx, card, c_prog, tall=False, win_glow=False):
            cw = 7 if tall else 5
            ch_h = 4 if tall else 3
            if cx + cw > w or top_r + ch_h > h - 1:
                return
            inner_w = cw - 2
            if c_prog < 0.22:
                # Full royal card back
                bg_c = (24, 34, 68)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", (95, 140, 220), shake=True, bg_override=bg_c)
                for rr in range(1, ch_h - 1):
                    put_str(top_r + rr, cx, "│" + ("░▒▓▒░"[:inner_w]) + "│", (78, 122, 198), shake=True, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", (95, 140, 220), shake=True, bg_override=bg_c)
            elif c_prog < 0.82:
                # Authentic Macau Squeeze Peel: top stays masked, bottom peels up to show edge legs!
                bg_top = (36, 44, 78)
                bg_peel = (232, 226, 206)
                pk = _peek_glyph(card)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", (235, 205, 110), shake=True, bg_override=bg_top)
                if tall:
                    put_str(top_r + 1, cx, "│" + ("▒▓▒▓▒"[:inner_w]) + "│", (130, 155, 210), shake=True, bg_override=bg_top)
                    put(top_r + 2, cx, "│", (235, 205, 110), bg_override=bg_peel)
                    put_str(top_r + 2, cx + 1, f"{pk:^{inner_w}s}"[:inner_w], (165, 55, 65), shake=True, bg_override=bg_peel)
                    put(top_r + 2, cx + cw - 1, "│", (235, 205, 110), bg_override=bg_peel)
                else:
                    put(top_r + 1, cx, "│", (235, 205, 110), bg_override=bg_peel)
                    put_str(top_r + 1, cx + 1, f"{pk:^{inner_w}s}"[:inner_w], (175, 55, 65), shake=True, bg_override=bg_peel)
                    put(top_r + 1, cx + cw - 1, "│", (235, 205, 110), bg_override=bg_peel)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", (235, 205, 110), shake=True, bg_override=bg_peel)
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                fg_c = (220, 32, 56) if is_red else (20, 26, 44)
                bdr_fg = (225, 175, 40) if win_glow else (155, 150, 140)
                bg_c = (255, 248, 204) if win_glow else (246, 244, 236)
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr_fg, shake=True, bg_override=bg_c)
                if tall:
                    l1 = f"{rk}{su}".ljust(inner_w)[:inner_w]
                    l2 = f"{su}{rk}".rjust(inner_w)[:inner_w]
                    put(top_r + 1, cx, "│", bdr_fg, bg_override=bg_c)
                    put_str(top_r + 1, cx + 1, l1, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 1, cx + cw - 1, "│", bdr_fg, bg_override=bg_c)
                    put(top_r + 2, cx, "│", bdr_fg, bg_override=bg_c)
                    put_str(top_r + 2, cx + 1, l2, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 2, cx + cw - 1, "│", bdr_fg, bg_override=bg_c)
                else:
                    tok = f"{rk}{su}"
                    mid = f"{tok:^{inner_w}s}"[:inner_w]
                    put(top_r + 1, cx, "│", bdr_fg, bg_override=bg_c)
                    put_str(top_r + 1, cx + 1, mid, fg_c, shake=True, bg_override=bg_c)
                    put(top_r + 1, cx + cw - 1, "│", bdr_fg, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr_fg, shake=True, bg_override=bg_c)

        if h < 12:
            # Compact 7..11 row layout
            road_x = max(32, w - 20)
            bx = 2
            for idx, (_, short_lbl, _, col) in enumerate(BETS):
                sel = idx == self.bet_idx
                tok = f"[{short_lbl}]" if sel else f" {short_lbl} "
                put_str(1, bx, tok, (255, 245, 140) if sel else col, bg_override=(36, 48, 72) if sel else None, max_x=road_x - 1)
                bx += len(tok) + 1

            p_str = f"{_bac_tot(self.player)}" if (self.player and p_vis) else "?"
            put_str(2, 2, f"PLAYER({p_str})", (115, 205, 255))
            draw_mini_cards(2, 13, self.player, 0.0, road_x)

            b_str = f"{_bac_tot(self.banker)}" if (self.banker and b_vis) else "?"
            put_str(3, 2, f"BANKER({b_str})", (255, 115, 130))
            draw_mini_cards(3, 13, self.banker, 0.14, road_x)

            put_str(4, 2, f"BET {self._current_bet_amt():3d} ON {BETS[self.bet_idx][0]}", (255, 225, 105), max_x=road_x - 1)
            put_str(5, 2, self.rule_note[: max(1, road_x - 3)], (145, 200, 215), max_x=road_x - 1)

            for r in range(1, h - 1):
                put(r, road_x - 1, "│", (46, 66, 86), shake=False)
            avail_cols = max(4, (w - 1 - road_x) // 2)
            put_str(1, road_x, "BIG ROAD", (185, 215, 245), max_x=w - 1)
            for ci, col_data in enumerate(self.big_road[-avail_cols:]):
                gx = road_x + ci * 2
                for ri in range(2):
                    if ri < len(col_data):
                        win_c, ties = col_data[ri]
                        col_rgb = (110, 200, 255) if win_c == "P" else (255, 95, 115)
                        put(2 + ri, gx, "◎" if ties > 0 else "◉", col_rgb, shake=False)
                        if ties > 0:
                            put(2 + ri, gx + 1, "/", (110, 245, 160), shake=False)
                    else:
                        put(2 + ri, gx, "·", (40, 56, 74), shake=False)
            put_str(4, road_x, "BEAD PLATE", (185, 215, 245), max_x=w - 1)
            for bi, (bw, bs6) in enumerate(self.bead[-avail_cols:]):
                bx_i = road_x + bi * 2
                if bw == "P":
                    put(5, bx_i, "P", (110, 200, 255), shake=False, bg_override=(16, 34, 58))
                elif bw == "B":
                    put(5, bx_i, "6" if bs6 else "B", (255, 230, 105) if bs6 else (255, 100, 120), shake=False, bg_override=(58, 20, 28))
                else:
                    put(5, bx_i, "T", (110, 245, 160), shake=False, bg_override=(18, 48, 32))
        else:
            # Spacious Macau VIP Layout (h in 12..22, w in 56..112)!
            tall_cards = (h >= 17 and w >= 88)
            cw = 7 if tall_cards else 5
            ch_h = 4 if tall_cards else 3
            cgap = 2 if w >= 78 else 1
            left_w = max(34, min(int(w * 0.56), w - 24))
            road_x = left_w + 1

            # Bet Selector Felt Strip (Row 1)
            bx = 2
            use_long = left_w >= 54
            for idx, (_, short_lbl, long_lbl, col) in enumerate(BETS):
                sel = idx == self.bet_idx
                lbl = long_lbl if use_long else short_lbl
                tok = f"[{lbl}]" if sel else f" {lbl} "
                put_str(1, bx, tok, (255, 248, 150) if sel else col, bg_override=(42, 56, 86) if sel else None, max_x=left_w - 1)
                bx += len(tok) + 1

            pt = _bac_tot(self.player) if self.player else 0
            bt = _bac_tot(self.banker) if self.banker else 0
            p_won = self.phase == "DONE" and pt > bt
            b_won = self.phase == "DONE" and bt > pt

            # PLAYER Hand Framed Cards
            p_top = 3
            p_str = f"{pt}" if (self.player and p_vis) else "?"
            put_str(p_top, 2, f"PLAYER", (115, 205, 255))
            put_str(p_top + 1, 2, f"PTS: {p_str}", (255, 240, 110) if p_won else (155, 215, 250))
            if p_won:
                put_str(p_top + 2, 2, "★ WIN", (120, 255, 170))
            for idx, card in enumerate(self.player):
                c_prog = (prog - idx * 0.16) / 0.34
                draw_squeeze_framed_card(p_top, 12 + idx * (cw + cgap), card, c_prog, tall=tall_cards, win_glow=p_won)

            # BANKER Hand Framed Cards
            b_top = min(h - 3 - ch_h, p_top + ch_h + 1)
            b_str = f"{bt}" if (self.banker and b_vis) else "?"
            put_str(b_top, 2, f"BANKER", (255, 115, 130))
            put_str(b_top + 1, 2, f"PTS: {b_str}", (255, 240, 110) if b_won else (245, 155, 165))
            if b_won:
                put_str(b_top + 2, 2, "★6WIN" if bt == 6 else "★ WIN", (255, 235, 95) if bt == 6 else (120, 255, 170))
            for idx, card in enumerate(self.banker):
                c_prog = (prog - 0.14 - idx * 0.16) / 0.34
                draw_squeeze_framed_card(b_top, 12 + idx * (cw + cgap), card, c_prog, tall=tall_cards, win_glow=b_won)

            # Wager & 3rd-Card Tableau Rule Box below Banker
            info_r = min(h - 3, b_top + ch_h + 1)
            put_str(info_r, 2, f"WAGER: {self._current_bet_amt():3d} CR ON {BETS[self.bet_idx][0]} ([↑] SIZE)", (255, 225, 105), max_x=left_w - 1)
            if info_r + 1 < h - 1:
                put_str(info_r + 1, 2, self.rule_note[: max(1, left_w - 3)], (145, 205, 225), max_x=left_w - 1)

            # RIGHT PANEL: 3 Authentic Macau Scoreboards (Big Road + Bead Plate + Big Eye Boy)!
            for rr in range(1, h - 1):
                put(rr, road_x - 1, "│", (46, 72, 96), shake=False)

            avail_cols = max(5, (w - 1 - road_x) // 2)
            # Allocate vertical rows cleanly between Big Road, Bead Plate, and Big Eye Boy
            if h >= 18:
                br_rows, bp_rows, be_rows = 5, 4, 4
            elif h >= 15:
                br_rows, bp_rows, be_rows = 4, 3, 3
            else:
                br_rows, bp_rows, be_rows = 3, 3, 2

            # 1. BIG ROAD
            cur_r = 1
            put_str(cur_r, road_x, "BIG ROAD (P/B STREAKS)", (185, 220, 255), max_x=w - 1)
            cur_r += 1
            for ci, col_data in enumerate(self.big_road[-avail_cols:]):
                gx = road_x + ci * 2
                for ri in range(br_rows):
                    if cur_r + ri >= h - 1:
                        break
                    if ri < len(col_data):
                        win_c, ties = col_data[ri]
                        col_rgb = (110, 200, 255) if win_c == "P" else (255, 95, 115)
                        put(cur_r + ri, gx, "◎" if ties > 0 else "◉", col_rgb, shake=False)
                        if ties > 0:
                            put(cur_r + ri, gx + 1, "/", (110, 245, 160), shake=False)
                    else:
                        put(cur_r + ri, gx, "·", (36, 52, 70), shake=False)
                if len(col_data) > br_rows and cur_r + br_rows - 1 < h - 1:
                    put(cur_r + br_rows - 1, gx + 1, str(min(9, len(col_data))), (255, 225, 105), shake=False)
            cur_r += br_rows

            # 2. BEAD PLATE (column-major chronological history)
            if cur_r + 1 < h - 1:
                put_str(cur_r, road_x, "BEAD PLATE (CHRONO)", (185, 220, 255), max_x=w - 1)
                cur_r += 1
                max_beads = avail_cols * bp_rows
                vis_beads = self.bead[-max_beads:]
                for idx_b, (bw, bs6) in enumerate(vis_beads):
                    bc = idx_b // bp_rows
                    br_ = idx_b % bp_rows
                    if cur_r + br_ >= h - 1 or road_x + bc * 2 >= w - 1:
                        continue
                    bx_i = road_x + bc * 2
                    if bw == "P":
                        put(cur_r + br_, bx_i, "P", (110, 200, 255), shake=False, bg_override=(16, 34, 58))
                    elif bw == "B":
                        put(cur_r + br_, bx_i, "6" if bs6 else "B", (255, 230, 105) if bs6 else (255, 100, 120), shake=False, bg_override=(58, 20, 28))
                    else:
                        put(cur_r + br_, bx_i, "T", (110, 245, 160), shake=False, bg_override=(18, 48, 32))
                cur_r += bp_rows

            # 3. BIG EYE BOY (derived symmetry road!)
            if cur_r + 1 < h - 1:
                put_str(cur_r, road_x, "BIG EYE BOY (DERIVED)", (245, 205, 135), max_x=w - 1)
                cur_r += 1
                for ci, col_e in enumerate(self.big_eye[-avail_cols:]):
                    gx = road_x + ci * 2
                    for ri in range(be_rows):
                        if cur_r + ri >= h - 1:
                            break
                        if ri < len(col_e):
                            ev = col_e[ri]
                            put(cur_r + ri, gx, "◆" if ev == "R" else "◇", (255, 95, 115) if ev == "R" else (110, 200, 255), shake=False)
                        else:
                            put(cur_r + ri, gx, "·", (34, 48, 66), shake=False)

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
        left_h = f"PUNTO BANCO · 8D SHOE ({len(self.shoe)})" if not self.auto_mode else "AUTO DEMO · MACAU TABLEAU"
        put_str(0, 1, left_h, (130, 215, 255))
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

        p_cnt = sum(1 for bw, _ in self.bead if bw == "P")
        b_cnt = sum(1 for bw, _ in self.bead if bw == "B")
        t_cnt = sum(1 for bw, _ in self.bead if bw == "T")
        rail_txt = f" MACAU ROADS: P {p_cnt} · B {b_cnt} · T {t_cnt} "
        if not use_color:
            rows.append(rail_txt.center(w, "═")[:w])
            return rows
        bar = [("▀", (185, 145, 72), (24, 18, 14)) for _ in range(w)]
        st = max(1, (w - len(rail_txt)) // 2)
        for i, ch in enumerate(rail_txt):
            if st + i < w:
                bar[st + i] = (ch, (245, 225, 155), (24, 18, 14))
        out, cfg, cbg = [], None, None
        for ch, fg, bg in bar:
            if fg != cfg or bg != cbg:
                out.append(f"\x1b[38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])};48;2;{_clamp(bg[0])};{_clamp(bg[1])};{_clamp(bg[2])}m")
                cfg, cbg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
