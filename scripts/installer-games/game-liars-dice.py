import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        int(c1[0] + (c2[0] - c1[0]) * t),
        int(c1[1] + (c2[1] - c1[1]) * t),
        int(c1[2] + (c2[2] - c1[2]) * t),
    )


DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}


def _binom_tail(u, k_need, p):
    """Exact binomial tail probability P(X >= k_need) for X ~ Binomial(u, p)."""
    if k_need <= 0:
        return 1.0
    if k_need > u:
        return 0.0
    q = 1.0 - p
    tot = 0.0
    for j in range(k_need, u + 1):
        tot += math.comb(u, j) * (p ** j) * (q ** (u - j))
    return min(1.0, max(0.0, tot))


def _count_matches(dice, face, palifico):
    if palifico or face == 1:
        return sum(1 for d in dice if d == face)
    return sum(1 for d in dice if d == face or d == 1)


def _min_qty_for_face(face, cur_bid, palifico):
    if cur_bid is None:
        return 1
    cq, cf = cur_bid
    if palifico:
        return cq if face > cf else cq + 1
    if cf == 1 and face == 1:
        return cq + 1
    if cf != 1 and face == 1:
        return (cq + 1) // 2
    if cf == 1 and face != 1:
        return cq * 2 + 1
    return cq if face > cf else cq + 1


def _is_legal_bid(qty, face, cur_bid, palifico, total_dice):
    if qty < 1 or qty > total_dice or face < 1 or face > 6:
        return False
    return qty >= _min_qty_for_face(face, cur_bid, palifico)


class Game:
    TITLE = "LIAR'S DICE"
    CONTROLS = "[↑/↓] Кол-во · [←/→] Грань · [Space] Ставка · [c/x] ЛЖЕЦ!"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22
        self.sfx = sfx

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.match_wins = 0

        # Players: 0=YOU, 1=VEX (aggressive Bayesian), 2=KAI (cautious Bayesian)
        self.names = ["YOU", "VEX", "KAI"]
        self.bot_thresh = {0: 0.30, 1: 0.28, 2: 0.35}
        self.bot_bluff = {0: 0.12, 1: 0.18, 2: 0.09}
        self.bluff_seen = [0, 0, 0]
        self.calls_seen = [0, 0, 0]

        self.dice_counts = [4, 4, 4]
        self.hands = [[], [], []]
        self.palifico_used = [False, False, False]
        self.is_palifico = False
        self.round_num = 0

        self.turn = 0
        self.cur_bid = None       # (qty, face) or None
        self.last_bidder = None
        self.prop_qty = 2
        self.prop_face = 3

        self.phase = "PLAY"       # PLAY | REVEAL | MATCH_END
        self.wait_t = 0.0
        self.reveal_caller = None
        self.reveal_loser = None
        self.reveal_actual = 0
        self.last_actions = ["", "", ""]

        self.banner = "PERUDO BLUFF DUEL · 1s ARE WILD!"
        self.banner_rgb = (255, 224, 115)

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.particles = []

        self._new_match()

    def _sparks(self, x, y, count, rgb0, rgb1=(165, 35, 45)):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _total_dice(self):
        return sum(self.dice_counts)

    def _alive_players(self):
        return [i for i in range(3) if self.dice_counts[i] > 0]

    def _next_alive(self, idx):
        for step in range(1, 4):
            cand = (idx + step) % 3
            if self.dice_counts[cand] > 0:
                return cand
        return idx

    def _new_match(self):
        self.dice_counts = [4, 4, 4]
        self.palifico_used = [False, False, False]
        self.round_num = 0
        self._start_round(starter=0)

    def _start_round(self, starter):
        self.round_num += 1
        if self.dice_counts[starter] <= 0:
            starter = self._next_alive(starter)
        self.turn = starter
        self.cur_bid = None
        self.last_bidder = None
        self.phase = "PLAY"
        self.reveal_caller = None
        self.reveal_loser = None
        self.last_actions = ["READY", "READY", "READY"]

        # Trigger Palifico when starter just dropped to 1 die (1s cease to be wild!)
        self.is_palifico = False
        if self.dice_counts[starter] == 1 and not self.palifico_used[starter]:
            self.palifico_used[starter] = True
            self.is_palifico = True

        for i in range(3):
            self.hands[i] = sorted(random.randint(1, 6) for _ in range(self.dice_counts[i]))

        self._reset_proposal()
        if self.is_palifico:
            self.banner = f"PALIFICO ROUND #{self.round_num}! 1s NOT WILD · {self.names[starter]} OPENS"
            self.banner_rgb = (255, 130, 95)
        else:
            self.banner = f"ROUND #{self.round_num} ({self._total_dice()} DICE) · {self.names[starter]} OPENS"
            self.banner_rgb = (255, 224, 115)
        self.wait_t = 0.65 if starter != 0 else 0.0

    def _reset_proposal(self):
        tot = max(1, self._total_dice())
        if self.cur_bid is None:
            # Default to a friendly opening bid based on player's own cup
            if self.hands[0]:
                counts = [(self.hands[0].count(f) + (0 if self.is_palifico or f == 1 else self.hands[0].count(1)), f) for f in range(2, 7)]
                _, best_f = max(counts)
                self.prop_face = best_f
                self.prop_qty = min(tot, max(2, _count_matches(self.hands[0], best_f, self.is_palifico)))
            else:
                self.prop_qty, self.prop_face = 1, 2
            return

        # Pick lowest legal raise above cur_bid
        cq, cf = self.cur_bid
        cands = []
        for f in range(1, 7):
            mq = _min_qty_for_face(f, self.cur_bid, self.is_palifico)
            if mq <= tot:
                cands.append((mq, f))
        if cands:
            cands.sort(key=lambda x: (x[0] * 10 + (15 if x[1] == 1 else x[1])))
            self.prop_qty, self.prop_face = cands[0]
        else:
            self.prop_qty, self.prop_face = cq, cf

    def _bid_prob_for(self, observer_idx, bid):
        """Exact binomial probability of `bid` being true given observer's hand."""
        if bid is None:
            return 1.0
        qty, face = bid
        own = _count_matches(self.hands[observer_idx], face, self.is_palifico)
        u = self._total_dice() - len(self.hands[observer_idx])
        p = (1.0 / 6.0) if (self.is_palifico or face == 1) else (1.0 / 3.0)
        return _binom_tail(u, max(0, qty - own), p)

    def _submit_bid(self, actor, qty, face, from_user=False):
        self.cur_bid = (qty, face)
        self.last_bidder = actor
        self.last_actions[actor] = f"BID {qty}x[{face}]"
        self.turn = self._next_alive(actor)
        self._reset_proposal()
        p_you = self._bid_prob_for(0, self.cur_bid) * 100.0
        self.banner = f"{self.names[actor]} BIDS {qty} x [{face}]  (P={p_you:.0f}%)"
        self.banner_rgb = (115, 240, 255) if actor == 0 else (255, 215, 110)
        if from_user or not self.auto_mode:
            self.sfx.play("select")
        self.wait_t = 0.75 if self.turn != 0 else 0.15

    def _call_liar(self, caller, from_user=False):
        if self.cur_bid is None or self.last_bidder is None:
            return
        bidder = self.last_bidder
        qty, face = self.cur_bid
        actual = sum(_count_matches(self.hands[i], face, self.is_palifico) for i in range(3))
        self.reveal_caller = caller
        self.reveal_actual = actual
        self.last_actions[caller] = "LIAR!!"

        # Update Bayesian bluff tracking on bidder
        self.calls_seen[bidder] += 1
        bid_was_bluff = actual < qty
        if bid_was_bluff:
            self.bluff_seen[bidder] += 1
            loser = bidder
        else:
            loser = caller

        self.reveal_loser = loser
        self.dice_counts[loser] = max(0, self.dice_counts[loser] - 1)
        self.phase = "REVEAL"
        self.wait_t = 2.15 if not self.auto_mode else 1.45

        self.shake_t = 0.28
        self.shake_mag = 1.5
        if loser == 0:
            self.border_flash = 0.32
            self.border_flash_col = 196
            self.crash_timer = 0.30
            self.banner = f"REVEAL: {actual}x[{face}] vs {qty} · YOU LOSE 1 DIE!"
            self.banner_rgb = (255, 85, 105)
            self._sparks(self.w * 0.5, self.h * 0.65, 18, (255, 100, 95), (155, 20, 35))
            if from_user or not self.auto_mode:
                self.sfx.play("crash")
        else:
            bonus = 75 if caller == 0 else 40
            self.bankroll += bonus
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            self.border_flash = 0.34
            self.border_flash_col = 82
            self.banner = f"REVEAL: {actual}x[{face}] vs {qty} · {self.names[loser]} -1 DIE! (+{bonus})"
            self.banner_rgb = (110, 255, 165)
            self._sparks(self.w * 0.5, self.h * 0.35, 22, (255, 238, 105), (45, 225, 135))
            if from_user or not self.auto_mode:
                self.sfx.play("boost" if caller == 0 else "coin")

    def _bot_decide(self, bot_idx):
        tot = self._total_dice()
        # 1) Evaluate whether to call LIAR! using exact binomial tail + Bayesian trust
        if self.cur_bid is not None:
            p_bin = self._bid_prob_for(bot_idx, self.cur_bid)
            bidder = self.last_bidder
            bluff_rate = (self.bluff_seen[bidder] + 0.5) / (self.calls_seen[bidder] + 2.0)
            trust_mult = 1.08 - 0.55 * bluff_rate
            p_post = min(1.0, p_bin * trust_mult)
            if p_post < self.bot_thresh[bot_idx]:
                self._call_liar(bot_idx, from_user=False)
                return

        # 2) Build legal raise candidates and score by Bayesian probability
        cands = []
        for f in range(1, 7):
            mq = _min_qty_for_face(f, self.cur_bid, self.is_palifico)
            if mq <= tot:
                for q in range(mq, min(tot, mq + 1) + 1):
                    pb = self._bid_prob_for(bot_idx, (q, f))
                    cands.append((pb, q, f))

        if not cands:
            self._call_liar(bot_idx, from_user=False)
            return

        cands.sort(key=lambda x: (-x[0], x[1]))
        # If even the safest raise is hopeless, call LIAR! instead of suicide raise
        if self.cur_bid is not None and cands[0][0] < 0.16:
            self._call_liar(bot_idx, from_user=False)
            return

        # Pick strongest honest raise, or occasionally a plausible bluff
        if len(cands) >= 3 and random.random() < self.bot_bluff[bot_idx]:
            _, q, f = random.choice(cands[1 : min(4, len(cands))])
        else:
            _, q, f = cands[0]
        self._submit_bid(bot_idx, q, f, from_user=False)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.score = 1000.0
            self._new_match()

    def on_key(self, action):
        self._take_control()
        if self.phase == "REVEAL":
            if action in ("action", "slow"):
                self.wait_t = 0.0
            return
        if self.phase == "MATCH_END":
            if action in ("action", "jump", "slow"):
                self._new_match()
                self.sfx.play("boost")
            return
        if self.turn != 0 or self.wait_t > 0:
            return

        tot = max(1, self._total_dice())
        if action == "left":
            self.prop_face = 6 if self.prop_face == 1 else self.prop_face - 1
            mq = _min_qty_for_face(self.prop_face, self.cur_bid, self.is_palifico)
            if self.prop_qty < mq:
                self.prop_qty = min(tot, mq)
            self.sfx.play("select")
        elif action == "right":
            self.prop_face = 1 if self.prop_face == 6 else self.prop_face + 1
            mq = _min_qty_for_face(self.prop_face, self.cur_bid, self.is_palifico)
            if self.prop_qty < mq:
                self.prop_qty = min(tot, mq)
            self.sfx.play("select")
        elif action == "jump":
            self.prop_qty = min(tot, self.prop_qty + 1)
            self.sfx.play("select")
        elif action == "down":
            mq = _min_qty_for_face(self.prop_face, self.cur_bid, self.is_palifico)
            self.prop_qty = max(min(tot, mq), self.prop_qty - 1)
            self.sfx.play("select")
        elif action == "action":
            if _is_legal_bid(self.prop_qty, self.prop_face, self.cur_bid, self.is_palifico, tot):
                self._submit_bid(0, self.prop_qty, self.prop_face, from_user=True)
            else:
                self.banner = "BID TOO LOW! RAISE QTY/FACE OR PRESS [c] LIAR!"
                self.banner_rgb = (255, 115, 110)
                self.sfx.play("crash")
        elif action == "slow":
            if self.cur_bid is not None:
                self._call_liar(0, from_user=True)
            else:
                self.banner = "OPEN THE ROUND FIRST WITH [Space] BID!"
                self.banner_rgb = (255, 215, 100)
                self.sfx.play("select")

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]

        if self.wait_t > 0:
            self.wait_t = max(0.0, self.wait_t - dt)
            return

        if self.phase == "REVEAL":
            alive = self._alive_players()
            if self.dice_counts[0] <= 0:
                self.bankroll = max(200, self.bankroll - 200)
                self.score = float(self.bankroll)
                self.phase = "MATCH_END"
                self.banner = "OUT OF DICE! -200 CR · [Space] NEW MATCH"
                self.banner_rgb = (255, 90, 105)
                self.wait_t = 1.4 if self.auto_mode else 0.25
                return
            if len(alive) == 1 and alive[0] == 0:
                self.match_wins += 1
                self.bankroll += 500
                self.best = max(self.best, int(self.bankroll))
                self.score = float(self.bankroll)
                self.phase = "MATCH_END"
                self.border_flash = 0.45
                self.border_flash_col = 226
                self.banner = f"TABLE CHAMPION! +500 CR (WINS: {self.match_wins}) · [Space] NEW"
                self.banner_rgb = (255, 240, 95)
                self._sparks(self.w * 0.5, self.h * 0.5, 28, (255, 245, 115), (75, 240, 185))
                if not self.auto_mode:
                    self.sfx.play("win")
                self.wait_t = 1.6 if self.auto_mode else 0.25
                return
            self._start_round(starter=self.reveal_loser)
            return

        if self.phase == "MATCH_END":
            if self.auto_mode:
                self._new_match()
            return

        # PLAY phase
        if self.turn != 0:
            self._bot_decide(self.turn)
        elif self.auto_mode:
            # Smart Bayesian autopilot preview for player
            self._bot_decide(0)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        # Warm smoky tavern mahogany-obsidian felt
        bgs = [[[15, 11, 13] if r == 0 else [16 + (r % 2), 12, 14] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min, r_max = max(1, r0 - rad_r), min(h - 1, r0 + rad_r)
            c_min, c_max = max(0, c0 - rad_c), min(w - 1, c0 + rad_c)
            rr_s, rc_s = max(1.0, float(rad_r)), max(1.0, float(rad_c))
            for rr in range(r_min, r_max + 1):
                dr = (rr - r0) / rr_s
                for cc in range(c_min, c_max + 1):
                    dc = (cc - c0) / rc_s
                    d = math.sqrt(dr * dr + dc * dc)
                    if d < 1.0:
                        f = (1.0 - d) * (1.0 - d) * strength
                        bg = bgs[rr][cc]
                        bg[0] = _clamp(bg[0] + rgb[0] * f)
                        bg[1] = _clamp(bg[1] + rgb[1] * f)
                        bg[2] = _clamp(bg[2] + rgb[2] * f)

        def put(r, c, ch, fg, bg=None, shake=True):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg is not None:
                    bgs[r][c] = [_clamp(bg[0]), _clamp(bg[1]), _clamp(bg[2])]

        def put_str(r, c, txt, fg, bg=None, shake=True):
            for i, ch in enumerate(txt):
                put(r, c + i, ch, fg, bg=bg, shake=shake)

        def draw_box(r0, c0, bw, bh, title, border_fg, fill_bg):
            for cc in range(c0, min(w, c0 + bw)):
                put(r0, cc, "─", border_fg, bg=fill_bg, shake=False)
                put(r0 + bh - 1, cc, "─", border_fg, bg=fill_bg, shake=False)
            for rr in range(r0 + 1, min(h, r0 + bh - 1)):
                put(rr, c0, "│", border_fg, bg=fill_bg, shake=False)
                put(rr, c0 + bw - 1, "│", border_fg, bg=fill_bg, shake=False)
                for cc in range(c0 + 1, min(w - 1, c0 + bw - 1)):
                    put(rr, cc, " ", border_fg, bg=fill_bg, shake=False)
            put(r0, c0, "╭", border_fg, bg=fill_bg, shake=False)
            put(r0, c0 + bw - 1, "╮", border_fg, bg=fill_bg, shake=False)
            put(r0 + bh - 1, c0, "╰", border_fg, bg=fill_bg, shake=False)
            put(r0 + bh - 1, c0 + bw - 1, "╯", border_fg, bg=fill_bg, shake=False)
            if title:
                t_s = f" {title} "[: max(0, bw - 4)]
                put_str(r0, c0 + 2, t_s, border_fg, bg=fill_bg, shake=False)

        mid = w // 2
        revealed = (self.phase == "REVEAL")
        bid_face = self.cur_bid[1] if self.cur_bid else None
        p_true = self._bid_prob_for(0, self.cur_bid) if self.cur_bid else 1.0

        # Row 0: HUD
        rule_s = "PALIFICO (NO WILD)" if self.is_palifico else "1s WILD"
        left_h = f"R#{self.round_num} · {rule_s} · {self._total_dice()} DICE" if not self.auto_mode else f"AUTO BAYESIAN AI · {rule_s}"
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = f"R#{self.round_num} {rule_s}"
        put_str(0, 1, left_h, (255, 145, 90) if self.is_palifico else (255, 215, 105), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 240, 130), shake=False)

        # Row 1: Action / Reveal Banner
        btxt = self.banner[: max(1, w - 2)]
        put_str(1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

        def fmt_die_tok(d, is_rev):
            is_wild = (d == 1 and not self.is_palifico)
            matched = (bid_face is not None) and (d == bid_face or (is_wild and bid_face != 1))
            tok = f"[{d}*]" if is_wild else f"[{d}]"
            if is_rev and matched:
                return tok, (18, 22, 18), (110, 245, 155)
            if is_wild:
                return tok, (255, 228, 90), (46, 36, 18)
            return tok, (240, 232, 220), (34, 28, 34)

        if h < 12:
            # --- COMPACT MODE (7..11 rows) ---
            add_glow(3, mid, (245, 170, 55) if not revealed else (255, 75, 95), 2, 14, 0.28)
            # Row 2: Bot cups VEX (left) and KAI (right)
            for bi, bx in ((1, 2), (2, max(28, w // 2 + 1))):
                active = (self.turn == bi and self.phase == "PLAY")
                hdr = f"{self.names[bi]}({self.dice_counts[bi]}):"
                put_str(2, bx, hdr, (255, 225, 95) if active else (185, 160, 150), shake=False)
                px = bx + len(hdr) + 1
                if self.dice_counts[bi] == 0:
                    put_str(2, px, "OUT", (115, 90, 95), shake=False)
                elif revealed:
                    for d in self.hands[bi]:
                        tok, fg, bg = fmt_die_tok(d, True)
                        put_str(2, px, tok, fg, bg=bg)
                        px += len(tok)
                else:
                    for _ in range(self.dice_counts[bi]):
                        put_str(2, px, "[?]", (160, 145, 165), bg=(32, 24, 34))
                        px += 3

            # Row 3: Table Bid + Bayesian P(True)
            if self.cur_bid:
                cq, cf = self.cur_bid
                bid_s = f"TABLE BID: {cq} x [{cf}]  (BY {self.names[self.last_bidder]})  ·  P={p_true*100:.0f}%"
                b_col = (115, 250, 175) if p_true >= 0.45 else ((255, 215, 90) if p_true >= 0.25 else (255, 95, 110))
            else:
                bid_s = "OPENING BID — PLACE FIRST CALL WITH [Space]!"
                b_col = (115, 245, 255)
            put_str(3, max(1, (w - len(bid_s)) // 2), bid_s[: w - 2], b_col, shake=False)

            # Row 4: Your Cup
            y_hdr = f"YOUR CUP ({self.dice_counts[0]}): "
            put_str(4, 2, y_hdr, (115, 245, 255) if self.turn == 0 else (180, 195, 210), shake=False)
            px = 2 + len(y_hdr)
            for d in self.hands[0]:
                tok, fg, bg = fmt_die_tok(d, revealed)
                put_str(4, px, tok, fg, bg=bg)
                px += len(tok) + 1
            if bid_face is not None and px + 14 < w:
                own_m = _count_matches(self.hands[0], bid_face, self.is_palifico)
                put_str(4, px + 1, f"(MATCHES:{own_m})", (210, 200, 175), shake=False)

            # Row 5: Interactive Bid Builder
            if self.phase == "PLAY" and self.turn == 0:
                tot = self._total_dice()
                ok = _is_legal_bid(self.prop_qty, self.prop_face, self.cur_bid, self.is_palifico, tot)
                p_prop = self._bid_prob_for(0, (self.prop_qty, self.prop_face)) * 100.0
                bld = f"YOUR BID: {self.prop_qty} x [{self.prop_face}] (P={p_prop:.0f}%) · [Space] BID · [c] LIAR!"
                if len(bld) > w - 2:
                    bld = f"BID: {self.prop_qty}x[{self.prop_face}] ({p_prop:.0f}%) [Space]BID [c]LIAR"
                put_str(5, max(1, (w - len(bld)) // 2), bld[: w - 2], (255, 238, 105) if ok else (255, 105, 110), shake=False)
            elif revealed:
                res_s = f"CUPS OPENED! ACTUAL {self.reveal_actual}x[{bid_face}] · {self.names[self.reveal_loser]} LOSES 1 DIE!"
                put_str(5, max(1, (w - len(res_s)) // 2), res_s[: w - 2], (255, 235, 110), shake=False)
            else:
                wait_s = f"{self.names[self.turn]} CALCULATING BINOMIAL ODDS..."
                put_str(5, max(1, (w - len(wait_s)) // 2), wait_s[: w - 2], (195, 180, 215), shake=False)

            # Row 6: Controls
            c_txt = "[↑/↓] QTY · [←/→] FACE · [Space] BID · [c/x] CALL LIAR!"
            put_str(6, max(1, (w - len(c_txt)) // 2), c_txt[: w - 2], (195, 185, 175), shake=False)
        else:
            # --- LUSH TALL MODE (12..22 rows, width 56..112) ---
            add_glow(h // 2, mid, (235, 165, 55) if not revealed else (255, 65, 95), 4, 22, 0.30)

            # Rows 2..5: Two Framed AI Bot Leather Cups (VEX left, KAI right)
            box_w = min(46, (w - 6) // 2)
            box_h = 4
            for bi, c0 in ((1, 2), (2, w - box_w - 2)):
                active = (self.turn == bi and self.phase == "PLAY")
                role = "AGGRO AI" if bi == 1 else "CALC AI"
                b_fg = (255, 225, 85) if active else ((255, 90, 105) if self.reveal_loser == bi and revealed else (145, 118, 108))
                fill = (32, 22, 24) if active else (22, 16, 19)
                draw_box(2, c0, box_w, box_h, f"{self.names[bi]} · {role} ({self.dice_counts[bi]}D)", b_fg, fill)
                # Row 3 inside box: Dice tokens
                px = c0 + 2
                if self.dice_counts[bi] == 0:
                    put_str(3, px, "ELIMINATED", (125, 95, 100), bg=fill, shake=False)
                elif revealed:
                    for d in self.hands[bi]:
                        tok, fg, bg = fmt_die_tok(d, True)
                        put_str(3, px, tok, fg, bg=bg)
                        px += len(tok) + 1
                else:
                    for _ in range(self.dice_counts[bi]):
                        put_str(3, px, "[?]", (185, 165, 195), bg=(42, 30, 44))
                        px += 4
                # Row 4 inside box: Last action & Bayesian bluff rep
                b_rep = int(round(100.0 * (self.bluff_seen[bi] + 0.5) / (self.calls_seen[bi] + 2.0)))
                act_s = f"{self.last_actions[bi]} · BLF~{b_rep}%" if box_w < 30 else f"ACT: {self.last_actions[bi]:<12} BLUFF~{b_rep}%"
                put_str(4, c0 + 2, act_s[: max(1, box_w - 4)], (215, 200, 185), bg=fill, shake=False)

            # Middle Pedestal: Current Table Bid + Exact Binomial Probability Gauge
            ped_r = 6 if h < 16 else 7
            ped_w = min(w - 4, 86)
            ped_c = (w - ped_w) // 2
            ped_h = 4 if h >= 15 else 3
            draw_box(ped_r, ped_c, ped_w, ped_h, "TABLE BID & BAYESIAN ODDS", (255, 205, 88), (26, 18, 22))
            if self.cur_bid:
                cq, cf = self.cur_bid
                own_m = _count_matches(self.hands[0], cf, self.is_palifico)
                need = max(0, cq - own_m)
                hidden = self._total_dice() - len(self.hands[0])
                p_single = "1/6" if (self.is_palifico or cf == 1) else "1/3"
                p_col = (105, 245, 160) if p_true >= 0.45 else ((255, 215, 85) if p_true >= 0.25 else (255, 88, 105))
                if ped_h >= 4:
                    b_line = f"BID: {cq} x [{cf}] BY {self.names[self.last_bidder]}   |   YOU HAVE {own_m} -> NEED {need}/{hidden} (p={p_single})"
                    put_str(ped_r + 1, ped_c + 2, b_line[: ped_w - 4], (255, 240, 125), bg=(26, 18, 22), shake=False)
                    bar_w = min(28, max(10, ped_w - 34))
                    fill_n = int(round(p_true * bar_w))
                    g_lbl = f"P(BID TRUE): {p_true*100:5.1f}% ["
                    put_str(ped_r + 2, ped_c + 2, g_lbl, p_col, bg=(26, 18, 22), shake=False)
                    gx = ped_c + 2 + len(g_lbl)
                    for i in range(bar_w):
                        put(ped_r + 2, gx + i, "█" if i < fill_n else "░", p_col if i < fill_n else (78, 65, 72), bg=(26, 18, 22), shake=False)
                    verdict = "] SAFE" if p_true >= 0.45 else ("] RISKY" if p_true >= 0.25 else "] CALL LIAR!")
                    put_str(ped_r + 2, gx + bar_w, verdict[: max(0, ped_c + ped_w - 2 - (gx + bar_w))], p_col, bg=(26, 18, 22), shake=False)
                else:
                    verdict = "SAFE" if p_true >= 0.45 else ("RISKY" if p_true >= 0.25 else "LIAR!")
                    b_line = f"BID:{cq}x[{cf}]({self.names[self.last_bidder]}) NEED {need}/{hidden}({p_single}) P={p_true*100:.0f}%[{verdict}]"
                    if ped_w >= 64:
                        b_line = f"BID: {cq}x[{cf}] ({self.names[self.last_bidder]}) · NEED {need}/{hidden} (p={p_single}) · P={p_true*100:4.1f}% [{verdict}]"
                    put_str(ped_r + 1, ped_c + 2, b_line[: ped_w - 4], p_col, bg=(26, 18, 22), shake=False)
            else:
                o_line = f"{self.names[self.turn]} TO OPEN ROUND #{self.round_num} · {self._total_dice()} DICE IN PLAY"
                put_str(ped_r + 1, ped_c + 2, o_line[: ped_w - 4], (115, 245, 255), bg=(26, 18, 22), shake=False)
                if ped_h >= 4:
                    tip = "WILD 1s COUNT AS ANY FACE! SWITCH TO 1s AT HALF QTY." if not self.is_palifico else "PALIFICO ROUND: 1s ARE NOT WILD!"
                    put_str(ped_r + 2, ped_c + 2, tip[: ped_w - 4], (205, 190, 175), bg=(26, 18, 22), shake=False)

            # Lower Section: Your Cup with 5x3 Pip Dice (left) + Bid Builder Box (right)
            you_r = max(ped_r + ped_h, h - 6)
            if you_r + 4 > h:
                you_r = max(ped_r + ped_h, h - 4)
            rem_y = h - you_r
            show_cup_hdr = (rem_y >= 4)
            dice_r0 = you_r + 1 if show_cup_hdr else you_r
            if show_cup_hdr:
                put_str(you_r, 2, f"YOUR CUP ({self.dice_counts[0]} DICE):", (110, 245, 255), shake=False)
            for idx, d in enumerate(self.hands[0]):
                dx = 2 + idx * 6
                is_wild = (d == 1 and not self.is_palifico)
                matched = (bid_face is not None) and (d == bid_face or (is_wild and bid_face != 1))
                d_bg = (255, 222, 85) if is_wild else ((95, 225, 145) if (revealed and matched) else (230, 222, 206))
                pip_fg = (180, 24, 36) if d in (1, 4) else (22, 20, 28)
                edge_fg = (145, 120, 75) if is_wild else (140, 130, 118)
                for ri in range(3):
                    for ci, ch in enumerate(DIE_5x3[d][ri]):
                        put(dice_r0 + ri, dx + ci, ch, pip_fg if ch == "●" else edge_fg, bg=d_bg if use_color else None)

            # Bid Builder Panel on the right of your dice
            bx = 28
            bw = max(24, w - bx - 2)
            mb_h = 4 if rem_y >= 4 else 3
            if bx + bw <= w:
                draw_box(you_r, bx, bw, mb_h, "YOUR MOVE", (115, 245, 255) if self.turn == 0 else (120, 115, 130), (20, 18, 28))
                if self.phase == "PLAY" and self.turn == 0:
                    p_prop = self._bid_prob_for(0, (self.prop_qty, self.prop_face)) * 100.0
                    l1 = f"PROPOSE: [↑/↓] {self.prop_qty} x [{self.prop_face}] [←/→] (P={p_prop:.0f}%)"
                    l2 = "[Space] PLACE BID   |   [c/x] SHOUT LIAR!"
                    put_str(you_r + 1, bx + 2, l1[: bw - 4], (255, 238, 105), bg=(20, 18, 28), shake=False)
                    if mb_h >= 4:
                        put_str(you_r + 2, bx + 2, l2[: bw - 4], (145, 240, 210), bg=(20, 18, 28), shake=False)
                elif revealed:
                    l1 = f"ACTUAL: {self.reveal_actual}x[{bid_face}] · {self.names[self.reveal_loser]} -1 DIE"
                    l2 = "[Space] CONTINUE NEXT ROUND"
                    put_str(you_r + 1, bx + 2, l1[: bw - 4], (255, 235, 95), bg=(20, 18, 28), shake=False)
                    if mb_h >= 4:
                        put_str(you_r + 2, bx + 2, l2[: bw - 4], (255, 145, 130), bg=(20, 18, 28), shake=False)
                else:
                    l1 = f"{self.names[self.turn]} IS THINKING..."
                    l2 = "EXACT BINOMIAL + BAYESIAN TRUST ENGINE"
                    put_str(you_r + 1, bx + 2, l1[: bw - 4], (215, 195, 240), bg=(20, 18, 28), shake=False)
                    if mb_h >= 4:
                        put_str(you_r + 2, bx + 2, l2[: bw - 4], (155, 145, 175), bg=(20, 18, 28), shake=False)

            # Bottom hint row (h - 1) if space
            if h - 1 >= you_r + mb_h:
                y_rep = int(round(100.0 * (self.bluff_seen[0] + 0.5) / (self.calls_seen[0] + 2.0)))
                foot = f"YOUR BLUFF REP: {y_rep}% · [↑/↓] QTY · [←/→] FACE · [Space] BID · [c/x] LIAR!"
                put_str(h - 1, max(1, (w - len(foot)) // 2), foot[: w - 2], (190, 180, 175), shake=False)

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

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
                        codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                        cur_bg = bg
                    if fg != cur_fg:
                        codes.append("39" if fg is None else f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        # Bottom Rail (Row h): Cup count pips for all 3 players
        if not use_color:
            parts = []
            for i in range(3):
                pips = "●" * self.dice_counts[i] + "○" * (4 - self.dice_counts[i])
                parts.append(f"{self.names[i]}:{pips}")
            rail = "CUPS: " + "  ".join(parts) + ("  | PALIFICO" if self.is_palifico else "  | 1s=WILD")
            rows.append(rail[:w].ljust(w))
            return rows

        bar = [("─", (72, 58, 62), (14, 10, 12)) for _ in range(w)]
        pos = 1
        for ch in " CUPS: ":
            if pos < w:
                bar[pos] = (ch, (205, 190, 180), (14, 10, 12))
                pos += 1
        p_cols = ((95, 240, 255), (255, 180, 90), (225, 130, 245))
        for i in range(3):
            lbl = f"{self.names[i]}:"
            for ch in lbl:
                if pos < w:
                    bar[pos] = (ch, p_cols[i], (14, 10, 12))
                    pos += 1
            for k in range(4):
                if pos < w:
                    alive_d = k < self.dice_counts[i]
                    bar[pos] = ("●" if alive_d else "○", p_cols[i] if alive_d else (75, 62, 68), (14, 10, 12))
                    pos += 1
            if pos + 1 < w:
                bar[pos] = (" ", (90, 75, 80), (14, 10, 12))
                bar[pos + 1] = (" ", (90, 75, 80), (14, 10, 12))
                pos += 2
        tag = " PALIFICO " if self.is_palifico else " 1s=WILD "
        if pos + len(tag) < w:
            tbg = (165, 48, 35) if self.is_palifico else (138, 102, 22)
            for ch in tag:
                bar[pos] = (ch, (255, 250, 235), tbg)
                pos += 1
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in bar:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
