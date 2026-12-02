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
SUITS = ["♠", "♥", "♦", "♣"]
BET_TIERS = [50, 100, 250, 500]
SIDE_TIERS = [0, 25, 50]


def _card_num(rank):
    if rank == "A":
        return 11
    if rank in ("K", "Q", "J", "10"):
        return 10
    return int(rank)


def _hand_eval(cards):
    """Returns (total, is_soft)."""
    tot = 0
    aces = 0
    for r, _ in cards:
        if r == "A":
            tot += 11
            aces += 1
        elif r in ("K", "Q", "J", "10"):
            tot += 10
        else:
            tot += int(r)
    while tot > 21 and aces > 0:
        tot -= 10
        aces -= 1
    return tot, aces > 0


def _hand_val(cards):
    return _hand_eval(cards)[0]


def _hilo_delta(rank):
    if rank in ("2", "3", "4", "5", "6"):
        return 1
    if rank in ("10", "J", "Q", "K", "A"):
        return -1
    return 0


def _basic_strategy(cards, dealer_up_rank, can_dbl, can_split, can_surr):
    """Exact 6-Deck S17 Vegas Basic Strategy Coach."""
    d = _card_num(dealer_up_rank)
    tot, soft = _hand_eval(cards)
    is_pair = len(cards) == 2 and _card_num(cards[0][0]) == _card_num(cards[1][0])

    if can_surr and not soft and not (is_pair and cards[0][0] == "8"):
        if tot == 16 and d in (9, 10, 11):
            return "SURR"
        if tot == 15 and d == 10:
            return "SURR"

    if can_split and is_pair:
        pv = _card_num(cards[0][0])
        if pv in (11, 8):
            return "SPLIT"
        if pv == 9 and d not in (7, 10, 11):
            return "SPLIT"
        if pv == 7 and d <= 7:
            return "SPLIT"
        if pv == 6 and d <= 6:
            return "SPLIT"
        if pv == 4 and d in (5, 6):
            return "SPLIT"
        if pv in (2, 3) and d <= 7:
            return "SPLIT"

    if soft:
        if tot >= 19:
            return "STAND"
        if tot == 18:
            if d in (3, 4, 5, 6) and can_dbl:
                return "DBL"
            if d in (2, 7, 8):
                return "STAND"
            return "HIT"
        if tot == 17:
            return "DBL" if (d in (3, 4, 5, 6) and can_dbl) else "HIT"
        if tot in (15, 16):
            return "DBL" if (d in (4, 5, 6) and can_dbl) else "HIT"
        if tot in (13, 14):
            return "DBL" if (d in (5, 6) and can_dbl) else "HIT"
        return "HIT"

    if tot >= 17:
        return "STAND"
    if 13 <= tot <= 16:
        return "STAND" if d <= 6 else "HIT"
    if tot == 12:
        return "STAND" if 4 <= d <= 6 else "HIT"
    if tot == 11:
        return "DBL" if can_dbl else "HIT"
    if tot == 10:
        return "DBL" if (can_dbl and d <= 9) else "HIT"
    if tot == 9:
        return "DBL" if (can_dbl and 3 <= d <= 6) else "HIT"
    return "HIT"


def _eval_perfect_pair(cards):
    if len(cards) < 2:
        return None, 0
    (r1, s1), (r2, s2) = cards[0], cards[1]
    if r1 != r2:
        return None, 0
    if s1 == s2:
        return "PERFECT PAIR 25:1", 25
    red1 = s1 in ("♥", "♦")
    red2 = s2 in ("♥", "♦")
    if red1 == red2:
        return "COLORED PAIR 12:1", 12
    return "MIXED PAIR 6:1", 6


class Game:
    TITLE = "BLACKJACK 21"
    CONTROLS = "[Space/↑] Hit · [↓] Stand · [→] Dbl · [←] Split/Ставка · [c] Surr/PP"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7..20 rows
        self.sfx = sfx
        self.bankroll = 1000
        self.bet_idx = 1
        self.bet = BET_TIERS[self.bet_idx]
        self.side_idx = 1  # Default 25 CR Perfect Pairs side bet!
        self.side_bet = SIDE_TIERS[self.side_idx]
        self.best = 1000
        self.score = 1000.0

        self.shoe = []
        self.running_count = 0
        self.heat = 10.0  # 0..100 -> 4-stage Pit-Boss progression
        self.hands = []
        self.active_idx = 0
        self.dealer = []
        self.phase = "PLAY"  # PLAY | DONE | BACKED_OFF
        self.result_txt = ""
        self.result_rgb = (255, 235, 110)
        self.pp_txt = ""
        self.pp_rgb = (255, 225, 95)
        self.wins = 0
        self.losses = 0
        self.pushes = 0
        self.wait_t = 0.0
        self.auto_cd = 0.68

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
        # Precompute radial-shaded emerald casino felt background once for 3x faster render
        cx_f, cy_f = width * 0.40, height * 0.50
        self._felt_bg = []
        for r in range(height):
            row_bg = []
            for c in range(width):
                if r == 0:
                    row_bg.append((8, 15, 16))
                else:
                    dx = (c - cx_f) / max(1.0, width * 0.55)
                    dy = (r - cy_f) / max(1.0, height * 0.60)
                    vig = max(0.0, 1.0 - 0.55 * (dx * dx + dy * dy))
                    row_bg.append((
                        _clamp(5 + 6 * vig),
                        _clamp(16 + 22 * vig),
                        _clamp(13 + 15 * vig),
                    ))
            self._felt_bg.append(row_bg)
        self._build_shoe()
        self._deal()

    def _heat_stage(self):
        if self.heat >= 95.0:
            return 3, "BACKED OFF!", "[X_X]", 135, (255, 65, 90)
        if self.heat >= 65.0:
            return 2, "FLAT-BET ONLY", "(>_<)", 130, (255, 145, 72)
        if self.heat >= 35.0:
            return 1, "TIGHT CUT", "(-_-)", 115, (255, 215, 85)
        return 0, "CALM", "(o_o)", 65, (105, 238, 165)

    def _build_shoe(self):
        self.shoe = [(r, s) for _ in range(6) for r in RANKS for s in SUITS]
        random.shuffle(self.shoe)
        self.running_count = 0

    def _draw(self, count_visible=True):
        _, _, _, cut_cards, _ = self._heat_stage()
        if len(self.shoe) < cut_cards:
            self._build_shoe()
        c = self.shoe.pop()
        if count_visible:
            self.running_count += _hilo_delta(c[0])
        return c

    def _true_count(self):
        decks_left = max(0.5, round((len(self.shoe) / 52.0) * 2.0) / 2.0)
        return self.running_count / decks_left

    def _cur_hand(self):
        return self.hands[min(self.active_idx, len(self.hands) - 1)]

    def _can_double(self, hand):
        return len(hand["cards"]) == 2 and self.bankroll >= hand["bet"]

    def _can_split(self, hand):
        return (
            len(self.hands) == 1
            and len(hand["cards"]) == 2
            and _card_num(hand["cards"][0][0]) == _card_num(hand["cards"][1][0])
            and self.bankroll >= hand["bet"]
        )

    def _can_surrender(self, hand):
        return len(self.hands) == 1 and len(hand["cards"]) == 2

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.52)
            self.particles.append([
                x + random.uniform(-1.2, 1.2),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _reset_backed_off(self, from_user=False):
        bribe = 150 if self.bankroll >= 250 else 0
        self.bankroll -= bribe
        self.heat = 10.0
        self._build_shoe()
        self.border_flash = 0.25
        self.border_flash_col = 51
        if from_user:
            self.sfx.play("deflect")
        self._deal()
        if bribe > 0:
            self.pp_txt = f"NEW TABLE · BRIBED PIT BOSS -{bribe} CR"
            self.pp_rgb = (120, 225, 250)

    def _deal(self):
        st_idx, _, _, _, _ = self._heat_stage()
        if st_idx >= 3:
            self.phase = "BACKED_OFF"
            self.result_txt = "PIT BOSS BACKED YOU OFF! [c] NEW TABLE / BRIBE"
            self.result_rgb = (255, 72, 96)
            self.wait_t = 0.0
            return

        if self.bankroll < BET_TIERS[0]:
            self.bankroll = 1000

        tc = self._true_count()
        if self.auto_mode:
            target_bet = 250 if (tc >= 2.0 and st_idx < 2) else 100
        else:
            target_bet = BET_TIERS[self.bet_idx]
        if st_idx >= 2:
            target_bet = min(target_bet, 100)  # Flat-Bet Warning cap!
        self.bet = min(self.bankroll, target_bet)
        self.bankroll -= self.bet

        # Pit-Boss Heat dynamics based on spread vs True Count
        if tc >= 1.5 and self.bet >= 200:
            self.heat = min(100.0, self.heat + 14.0)
        elif tc >= 1.0 and self.bet >= 150:
            self.heat = min(100.0, self.heat + 7.0)
        else:
            self.heat = max(5.0, self.heat - 4.0)

        # Perfect Pairs Side Bet
        self.side_bet = SIDE_TIERS[self.side_idx]
        paid_side = 0
        if self.side_bet > 0 and self.bankroll >= self.side_bet:
            self.bankroll -= self.side_bet
            paid_side = self.side_bet

        p_cards = [self._draw(True), self._draw(True)]
        self.dealer = [self._draw(True), self._draw(False)]
        self.hands = [{
            "cards": p_cards,
            "bet": self.bet,
            "stood": False,
            "busted": False,
            "surrendered": False,
            "doubled": False,
            "split_hand": False,
            "res": "",
        }]
        self.active_idx = 0
        self.phase = "PLAY"
        self.pp_txt = ""
        self.pp_rgb = (175, 205, 195)

        if paid_side > 0:
            pp_lbl, pp_mult = _eval_perfect_pair(p_cards)
            if pp_mult > 0:
                pp_win = paid_side * (pp_mult + 1)
                self.bankroll += pp_win
                self.pp_txt = f"{pp_lbl}! +{pp_win - paid_side} CR!"
                self.pp_rgb = (255, 235, 95)
                self.border_flash = 0.30
                self.border_flash_col = 226
                self._sparks(self.w * 0.36, max(4.0, self.h * 0.65), 18, (255, 245, 150), (95, 245, 165))
                if not self.auto_mode:
                    self.sfx.play("win")
            else:
                self.pp_txt = f"PP SIDE {paid_side} CR · NO PAIR"
                self.pp_rgb = (118, 155, 145)

        self._refresh_prompt()
        if _hand_val(p_cards) == 21:
            self._finish_dealer(from_user=not self.auto_mode)

    def _refresh_prompt(self):
        if self.phase != "PLAY":
            return
        hand = self._cur_hand()
        parts = ["[Space] HIT", "[↓] STAND"]
        if self._can_double(hand):
            parts.append("[→] DBL")
        if self._can_split(hand):
            parts.append("[←] SPLIT")
        if self._can_surrender(hand):
            parts.append("[c] SURR")
        self.result_txt = " · ".join(parts)
        self.result_rgb = (135, 220, 245)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.heat = 10.0
            self.wins = 0
            self.losses = 0
            self.pushes = 0
            self._deal()

    def on_key(self, action):
        self._take_control()
        if self.phase == "BACKED_OFF":
            if action in ("slow", "action"):
                self._reset_backed_off(from_user=True)
            return
        if self.phase == "DONE":
            if action == "left":
                self.bet_idx = max(0, self.bet_idx - 1)
                self.bet = BET_TIERS[self.bet_idx]
                self.sfx.play("select")
            elif action == "right":
                self.bet_idx = min(len(BET_TIERS) - 1, self.bet_idx + 1)
                self.bet = BET_TIERS[self.bet_idx]
                self.sfx.play("select")
            elif action == "slow":
                self.side_idx = (self.side_idx + 1) % len(SIDE_TIERS)
                self.side_bet = SIDE_TIERS[self.side_idx]
                self.pp_txt = f"PERFECT PAIRS SIDE BET: {self.side_bet} CR" if self.side_bet else "PERFECT PAIRS SIDE BET: OFF"
                self.pp_rgb = (255, 225, 95) if self.side_bet else (130, 165, 155)
                self.sfx.play("select")
            elif action in ("action", "jump", "down"):
                self._deal()
                self.sfx.play("select")
            return

        hand = self._cur_hand()
        if action in ("action", "jump"):
            self._hit(from_user=True)
        elif action == "down":
            self._stand(from_user=True)
        elif action == "right":
            self._double(from_user=True)
        elif action == "left":
            if self._can_split(hand):
                self._split(from_user=True)
            else:
                self.sfx.play("select")
        elif action == "slow":
            if self._can_surrender(hand):
                self._surrender(from_user=True)
            else:
                self._stand(from_user=True)

    def _advance_hand(self, from_user=False):
        if self.active_idx + 1 < len(self.hands):
            self.active_idx += 1
            nxt = self._cur_hand()
            self._refresh_prompt()
            if _hand_val(nxt["cards"]) == 21:
                nxt["stood"] = True
                self._finish_dealer(from_user=from_user)
        else:
            self._finish_dealer(from_user=from_user)

    def _hit(self, from_user=False):
        hand = self._cur_hand()
        hand["cards"].append(self._draw(True))
        if from_user:
            self.sfx.play("select")
        val = _hand_val(hand["cards"])
        if val > 21:
            hand["busted"] = True
            hand["res"] = "BUST"
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.border_flash = 0.24
            self.border_flash_col = 196
            self._sparks(self.w * 0.35, max(4.0, self.h * 0.65), 14, (255, 225, 155), (245, 35, 70))
            if from_user:
                self.sfx.play("crash")
            self._advance_hand(from_user=from_user)
        elif val == 21:
            hand["stood"] = True
            self._advance_hand(from_user=from_user)
        else:
            self._refresh_prompt()

    def _stand(self, from_user=False):
        hand = self._cur_hand()
        hand["stood"] = True
        if from_user:
            self.sfx.play("select")
        self._advance_hand(from_user=from_user)

    def _double(self, from_user=False):
        hand = self._cur_hand()
        if not self._can_double(hand):
            return
        self.bankroll -= hand["bet"]
        hand["bet"] *= 2
        hand["doubled"] = True
        if self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + 8.0)
        if from_user:
            self.sfx.play("boost")
        hand["cards"].append(self._draw(True))
        if _hand_val(hand["cards"]) > 21:
            hand["busted"] = True
            hand["res"] = "BUST"
            self.shake_t = 0.22
            self.shake_mag = 1.2
            if from_user:
                self.sfx.play("crash")
        else:
            hand["stood"] = True
        self._advance_hand(from_user=from_user)

    def _split(self, from_user=False):
        hand = self._cur_hand()
        if not self._can_split(hand):
            return
        self.bankroll -= hand["bet"]
        c1, c2 = hand["cards"][0], hand["cards"][1]
        h1 = {"cards": [c1, self._draw(True)], "bet": hand["bet"], "stood": False, "busted": False, "surrendered": False, "doubled": False, "split_hand": True, "res": ""}
        h2 = {"cards": [c2, self._draw(True)], "bet": hand["bet"], "stood": False, "busted": False, "surrendered": False, "doubled": False, "split_hand": True, "res": ""}
        self.hands = [h1, h2]
        self.active_idx = 0
        if self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + 7.0)
        if from_user:
            self.sfx.play("boost")
        self._refresh_prompt()
        if _hand_val(h1["cards"]) == 21:
            h1["stood"] = True
            self._advance_hand(from_user=from_user)

    def _surrender(self, from_user=False):
        hand = self._cur_hand()
        if not self._can_surrender(hand):
            return
        hand["surrendered"] = True
        hand["res"] = "SURR"
        refund = hand["bet"] // 2
        self.bankroll += refund
        self.heat = max(5.0, self.heat - 6.0)
        self.losses += 1
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        self.phase = "DONE"
        self.wait_t = 0.0
        self.result_txt = f"SURRENDERED · RETURNED {refund} CR (-{hand['bet'] - refund}) · [Space] DEAL"
        self.result_rgb = (225, 195, 110)
        if from_user:
            self.sfx.play("select")

    def _finish_dealer(self, from_user=False):
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        any_live = any(not h_obj["busted"] and not h_obj["surrendered"] for h_obj in self.hands)
        if any_live:
            while _hand_val(self.dealer) < 17:
                self.dealer.append(self._draw(True))
        dv = _hand_val(self.dealer)
        self.phase = "DONE"
        self.wait_t = 0.0

        net = 0
        won_any = False
        bj_hit = False
        for hand in self.hands:
            pv = _hand_val(hand["cards"])
            if hand["busted"]:
                net -= hand["bet"]
                self.losses += 1
                hand["res"] = "BUST"
                continue
            is_bj = pv == 21 and len(hand["cards"]) == 2 and not hand["split_hand"]
            if is_bj and not (dv == 21 and len(self.dealer) == 2):
                win = int(round(hand["bet"] * 2.5))
                self.bankroll += win
                net += win - hand["bet"]
                self.wins += 1
                won_any = True
                bj_hit = True
                hand["res"] = "BJ 3:2!"
            elif dv > 21 or pv > dv:
                self.bankroll += hand["bet"] * 2
                net += hand["bet"]
                self.wins += 1
                won_any = True
                hand["res"] = "WIN"
            elif pv == dv:
                self.bankroll += hand["bet"]
                self.pushes += 1
                hand["res"] = "PUSH"
            else:
                net -= hand["bet"]
                self.losses += 1
                hand["res"] = "LOSE"

        if won_any and self._true_count() >= 1.0:
            self.heat = min(100.0, self.heat + (8.0 if bj_hit else 4.0))
        elif net < 0:
            self.heat = max(5.0, self.heat - 3.0)

        if bj_hit:
            self.border_flash = 0.32
            self.border_flash_col = 226
            self.result_txt = f"BLACKJACK 3:2! +{net} CR · [Space] DEAL"
            self.result_rgb = (255, 235, 95)
            self._sparks(self.w * 0.4, max(4.0, self.h * 0.55), 20, (255, 250, 175), (95, 245, 165))
            if from_user:
                self.sfx.play("win")
        elif net > 0:
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.result_txt = f"WIN (+{net} CR · DLR {dv}) · [Space] DEAL · [←/→] BET"
            self.result_rgb = (120, 255, 165)
            self._sparks(self.w * 0.4, max(4.0, self.h * 0.55), 14, (145, 255, 185), (45, 195, 125))
            if from_user:
                self.sfx.play("coin")
        elif net == 0:
            self.result_txt = f"PUSH (DLR {dv}) · [Space] DEAL · [c] PP SIDE"
            self.result_rgb = (175, 205, 235)
            if from_user:
                self.sfx.play("select")
        else:
            self.shake_t = 0.22
            self.shake_mag = 1.2
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.result_txt = f"DEALER {dv} WINS ({net} CR) · [Space] DEAL"
            self.result_rgb = (255, 85, 105)
            if from_user:
                self.sfx.play("crash")

        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]

        if self.phase == "BACKED_OFF":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.6:
                self._reset_backed_off(from_user=False)
            return

        if self.phase == "DONE":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.45:
                self._deal()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.68
                hand = self._cur_hand()
                mv = _basic_strategy(
                    hand["cards"],
                    self.dealer[0][0],
                    self._can_double(hand),
                    self._can_split(hand),
                    self._can_surrender(hand),
                )
                if mv == "SPLIT":
                    self._split(False)
                elif mv == "DBL":
                    self._double(False)
                elif mv == "SURR":
                    self._surrender(False)
                elif mv == "HIT":
                    self._hit(False)
                else:
                    self._stand(False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[list(rgb) for rgb in row] for row in self._felt_bg]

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

        panel_w = 22 if w >= 80 else (18 if w >= 66 else 15)
        px0 = max(36, w - panel_w)
        table_r = px0 - 2

        # Draw celebratory felt sparks first so cards & HUD stay razor-crisp on top!
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            cx_p = int(round(px))
            if 1 <= cx_p < table_r:
                put(int(round(py)), cx_p, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        hide_hole = self.phase == "PLAY"
        cur_hand = self._cur_hand()
        opt_move = (
            _basic_strategy(
                cur_hand["cards"],
                self.dealer[0][0],
                self._can_double(cur_hand),
                self._can_split(cur_hand),
                self._can_surrender(cur_hand),
            )
            if self.phase == "PLAY"
            else "--"
        )
        st_idx, st_name, boss_face, cut_cards, st_col = self._heat_stage()

        def draw_card_4row(top_r, cx, card, face_down=False, highlight=False):
            if cx + 6 > table_r:
                return
            # Subtle felt shadow right edge
            if use_color:
                for sr in range(4):
                    if 0 <= top_r + sr < h and 0 <= cx + 6 < table_r:
                        bg = bgs[top_r + sr][cx + 6]
                        bg[0] = _clamp(bg[0] * 0.55)
                        bg[1] = _clamp(bg[1] * 0.55)
                        bg[2] = _clamp(bg[2] * 0.55)
            if face_down:
                lines = ("┌────┐", "│░░░░│", "│▓▓▓▓│", "└────┘")
                for ri, ln in enumerate(lines):
                    for ci, ch in enumerate(ln):
                        fg = (115, 155, 225) if ri in (0, 3) or ci in (0, 5) else (78, 122, 205)
                        put(top_r + ri, cx + ci, ch, fg, bg_override=(20, 34, 68))
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                ink = (218, 32, 56) if is_red else (22, 28, 42)
                bdr = (255, 215, 85) if highlight else (185, 178, 162)
                card_bg = (246, 243, 234)
                tok = f"{rk}{su}"
                top_in = tok.ljust(4)[:4]
                bot_in = tok.rjust(4)[-4:]
                lines = ("┌────┐", f"│{top_in}│", f"│{bot_in}│", "└────┘")
                for ri, ln in enumerate(lines):
                    for ci, ch in enumerate(ln):
                        is_edge = ri in (0, 3) or ci in (0, 5)
                        put(top_r + ri, cx + ci, ch, bdr if is_edge else ink, bg_override=card_bg)

        def draw_card_1row(row, cx, card, face_down=False):
            if cx + 4 > table_r:
                return
            if face_down:
                put_str(row, cx, " ▓▓ ", (85, 125, 195), shake=True, bg_override=(24, 34, 62))
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                fg_c = (222, 36, 60) if is_red else (22, 28, 42)
                tok = f"{rk}{su}"
                pad_s = f"{tok:^4s}" if len(tok) <= 3 else tok[:4]
                put_str(row, cx, pad_s, fg_c, shake=True, bg_override=(244, 241, 232))

        if h >= 12:
            # --- TALL EMERALD FELT WITH REAL 4-ROW FRAMED ASCII CARDS ---
            if h >= 17:
                d_hdr_r, d_card_r = 2, 3
                mid_r = 8
                p_hdr_r, p_card_r = 11, 12
                sub_r = 17
            elif h >= 14:
                d_hdr_r, d_card_r = 1, 2
                mid_r = 6
                p_hdr_r, p_card_r = 7, 8
                sub_r = 12
            else:
                # h = 12 or 13: zero-overlap tight 4-row layout
                d_hdr_r, d_card_r = 1, 2
                mid_r = None
                p_hdr_r, p_card_r = 6, 7
                sub_r = 11 if h == 13 else None

            # Dealer Section
            d_val_s = f"{_hand_val([self.dealer[0]])}+?" if hide_hole else f"{_hand_val(self.dealer)}"
            put_str(d_hdr_r, 3, f"DEALER ({d_val_s})", (185, 220, 205), max_x=table_r)
            step_d = 7 if (len(self.dealer) * 7 + 4 <= table_r) else 5
            for idx, card in enumerate(self.dealer):
                draw_card_4row(d_card_r, 3 + idx * step_d, card, face_down=(hide_hole and idx == 1))

            # Center Felt Motto + Basic Strategy Coach + Perfect Pairs Side Bet!
            if mid_r is not None:
                if h >= 17:
                    motto = "─── BLACKJACK PAYS 3 TO 2 · DEALER STANDS ON ALL 17 ───"[: max(10, table_r - 4)]
                    put_str(mid_r, max(2, (table_r - len(motto)) // 2), motto, (148, 134, 86), max_x=table_r)
                    coach_r = mid_r + 1
                else:
                    coach_r = mid_r
                coach_s = f"COACH OPT: {opt_move}"
                put_str(coach_r, 3, coach_s, (198, 174, 104), max_x=table_r)
                pp_s = self.pp_txt if self.pp_txt else (f"PERFECT PAIRS: {self.side_bet} CR" if self.side_bet else "PERFECT PAIRS: OFF [c]")
                put_str(coach_r, min(table_r - 1, 3 + len(coach_s) + 3), pp_s, self.pp_rgb if self.pp_txt else (155, 195, 175), max_x=table_r)

            # Player Hand(s) — supports Split side-by-side!
            if len(self.hands) == 1:
                h0 = self.hands[0]
                pv, soft = _hand_eval(h0["cards"])
                p_tag = f"YOU ({'S' if soft and pv < 21 else ''}{pv}) · BET {h0['bet']} CR"
                if h0["res"]:
                    p_tag += f" [{h0['res']}]"
                put_str(p_hdr_r, 3, p_tag, (130, 255, 190), max_x=table_r)
                if mid_r is None:
                    put_str(p_hdr_r, max(24, table_r - 14), f"OPT: {opt_move}", (198, 174, 104), max_x=table_r)
                step_p = 7 if (len(h0["cards"]) * 7 + 4 <= table_r) else 5
                for idx, card in enumerate(h0["cards"]):
                    draw_card_4row(p_card_r, 3 + idx * step_p, card, highlight=(self.phase == "PLAY"))
            else:
                half_x = max(22, (table_r - 2) // 2)
                for hi, h_obj in enumerate(self.hands):
                    hx0 = 3 if hi == 0 else half_x + 2
                    is_act = self.phase == "PLAY" and hi == self.active_idx
                    pv, soft = _hand_eval(h_obj["cards"])
                    mark = "▸" if is_act else " "
                    htxt = f"{mark}H{hi + 1}({pv}) {h_obj['bet']}CR" + (f" {h_obj['res']}" if h_obj["res"] else "")
                    put_str(p_hdr_r, hx0, htxt, (255, 235, 105) if is_act else (130, 225, 180), max_x=(half_x if hi == 0 else table_r))
                    avail = (half_x - hx0) if hi == 0 else (table_r - hx0)
                    step_s = 7 if (len(h_obj["cards"]) * 7 <= avail) else 4
                    for idx, card in enumerate(h_obj["cards"]):
                        if hx0 + idx * step_s + 6 <= (half_x + 1 if hi == 0 else table_r):
                            draw_card_4row(p_card_r, hx0 + idx * step_s, card, highlight=is_act)

            if sub_r is not None and sub_r < h - 1:
                if self.phase == "BACKED_OFF":
                    put_str(sub_r, 3, "PIT BOSS: 'YOUR ACTION IS NO LONGER WELCOME HERE.'", (255, 105, 120), max_x=table_r)
                elif self.phase == "DONE":
                    put_str(sub_r, 3, f"NEXT BET: {BET_TIERS[self.bet_idx]} CR [←/→] · PP SIDE: {self.side_bet} CR [c]", (145, 198, 175), max_x=table_r)
                elif self.pp_txt:
                    put_str(sub_r, 3, self.pp_txt, self.pp_rgb, max_x=table_r)
        else:
            # --- COMPACT MODE (h = 7..11): Single-Row Crisp Cards ---
            d_val_s = f"{_hand_val([self.dealer[0]])}+?" if hide_hole else f"{_hand_val(self.dealer)}"
            put_str(2, 2, f"DEALER ({d_val_s:>3s})", (180, 205, 195), max_x=table_r)
            for idx, card in enumerate(self.dealer):
                draw_card_1row(2, 15 + idx * 5, card, face_down=(hide_hole and idx == 1))

            h_show = self._cur_hand()
            h_pref = f"H{self.active_idx + 1}    " if len(self.hands) > 1 else "YOU   "
            put_str(4, 2, f"{h_pref} ({_hand_val(h_show['cards']):>3d})", (125, 255, 190), max_x=table_r)
            for idx, card in enumerate(h_show["cards"]):
                draw_card_1row(4, 15 + idx * 5, card)
            put_str(3, 15, f"OPT:{opt_move} · PP:{self.side_bet}", (198, 174, 104), max_x=table_r)
            if self.pp_txt and h >= 8:
                put_str(5, 2, self.pp_txt, self.pp_rgb, max_x=table_r)

        # Bottom Action / Result Banner (row h-1)
        b_txt = self.result_txt[: max(1, w - 4)]
        rx_b = max(2, (w - len(b_txt)) // 2)
        put_str(h - 1, rx_b, b_txt, self.result_rgb, max_x=w - 1)

        # Right-Side Vertical Divider + Counting / Coach / 4-Stage Pit-Boss Heat Panel
        for rr in range(1, h - 1):
            put(rr, px0 - 1, "│", (28, 62, 48), shake=False)

        tc = self._true_count()
        tc_col = (120, 255, 165) if tc >= 1.5 else ((255, 95, 110) if tc <= -1.5 else (180, 205, 215))
        bar_w = 8 if panel_w >= 20 else 6
        h_fill = int(round((self.heat / 100.0) * bar_w))
        tot_bet = sum(h_o["bet"] for h_o in self.hands)
        side = [
            (f"BET  {tot_bet:4d} CR", (255, 228, 95)),
            (f"SIDE {self.side_bet:4d} CR", (225, 198, 115) if self.side_bet else (105, 145, 130)),
            (f"RC{self.running_count:+3d} TC{tc:+4.1f}", tc_col),
            (f"SHOE {len(self.shoe):3d}/312", (135, 185, 195)),
            (f"OPT: {opt_move}", (204, 178, 105)),
        ]
        if h >= 10:
            side.extend([
                ("─" * min(panel_w - 2, 18), (38, 78, 60)),
                (f"PIT BOSS {boss_face}", st_col),
                (f"{'█' * h_fill}{'░' * (bar_w - h_fill)} {int(self.heat):2d}%", st_col),
                (f"STG{st_idx}: {st_name}", st_col),
                (f"CUT CARD: {cut_cards}L", (145, 180, 175)),
            ])
        else:
            side[4] = (f"HEAT {'█' * min(6, h_fill)}{'░' * max(0, 6 - h_fill)}", st_col)
        if h >= 14:
            side.extend([
                ("─" * min(panel_w - 2, 18), (38, 78, 60)),
                (f"W:{self.wins} L:{self.losses} P:{self.pushes}", (155, 215, 185)),
                ("PP: 6x/12x/25x", (195, 175, 110)),
            ])

        for si, (stxt, scol) in enumerate(side):
            if 1 + si < h - 1:
                put_str(1 + si, px0 + 1, stxt, scol, max_x=w - 1)

        # Top HUD
        left_h = f"6D S17 · 3:2 · {st_name}" if not self.auto_mode else f"AUTO · BASIC STRATEGY · {st_name}"
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(1, w - len(right_h) - 1)
        put_str(0, 1, left_h, (120, 238, 185), max_x=max(2, rhx - 1))
        put_str(0, rhx, right_h, (255, 235, 110), max_x=w)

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

        # Bottom mahogany table rail with brass trim
        if not use_color:
            rows.append("═" * w)
            return rows
        rows.append(f"\x1b[38;2;175;122;64;48;2;24;16;12m{'▀' * w}\x1b[0m")
        return rows
