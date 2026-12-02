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
CAT_NAMES = [
    "HIGH CARD",
    "ONE PAIR",
    "TWO PAIR",
    "THREE OF A KIND",
    "STRAIGHT",
    "FLUSH",
    "FULL HOUSE",
    "FOUR OF A KIND",
    "STRAIGHT FLUSH",
    "ROYAL FLUSH",
]


def _eval_5(cards):
    vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
    suits = [s for _, s in cards]
    is_flush = len(set(suits)) == 1
    uniq = sorted(set(vals), reverse=True)
    is_straight = False
    st_high = 0
    if len(uniq) == 5:
        if uniq[0] - uniq[4] == 4:
            is_straight = True
            st_high = uniq[0]
        elif uniq == [14, 5, 4, 3, 2]:
            is_straight = True
            st_high = 5

    if is_straight and is_flush:
        return (9 if st_high == 14 else 8, (st_high,))

    counts = {}
    for v in vals:
        counts[v] = counts.get(v, 0) + 1
    groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)

    if groups[0][0] == 4:
        return (7, (groups[0][1], groups[1][1]))
    if groups[0][0] == 3 and groups[1][0] == 2:
        return (6, (groups[0][1], groups[1][1]))
    if is_flush:
        return (5, tuple(vals))
    if is_straight:
        return (4, (st_high,))
    if groups[0][0] == 3:
        kickers = tuple(v for _, v in groups[1:])
        return (3, (groups[0][1],) + kickers)
    if groups[0][0] == 2 and groups[1][0] == 2:
        return (2, (groups[0][1], groups[1][1], groups[2][1]))
    if groups[0][0] == 2:
        kickers = tuple(v for _, v in groups[1:])
        return (1, (groups[0][1],) + kickers)
    return (0, tuple(vals))


def _eval_hand(cards):
    if len(cards) < 5:
        vals = sorted((RANK_VAL[r] for r, _ in cards), reverse=True)
        counts = {}
        for v in vals:
            counts[v] = counts.get(v, 0) + 1
        groups = sorted(((cnt, v) for v, cnt in counts.items()), reverse=True)
        if groups and groups[0][0] == 4:
            return (7, tuple(v for _, v in groups))
        if len(groups) >= 2 and groups[0][0] == 3 and groups[1][0] == 2:
            return (6, (groups[0][1], groups[1][1]))
        if groups and groups[0][0] == 3:
            return (3, tuple(v for _, v in groups))
        if len(groups) >= 2 and groups[0][0] == 2 and groups[1][0] == 2:
            return (2, tuple(v for _, v in groups))
        if groups and groups[0][0] == 2:
            return (1, tuple(v for _, v in groups))
        return (0, tuple(vals))
    best = (-1, ())
    for comb in itertools.combinations(cards, 5):
        sc = _eval_5(comb)
        if sc > best:
            best = sc
    return best


def _best_five_set(cards):
    if len(cards) < 5:
        return set()
    best = (-1, ())
    best_comb = ()
    for comb in itertools.combinations(cards, 5):
        sc = _eval_5(comb)
        if sc > best:
            best = sc
            best_comb = comb
    return set(best_comb)


def _preflop_strength(hole):
    v1, v2 = sorted((RANK_VAL[hole[0][0]], RANK_VAL[hole[1][0]]), reverse=True)
    suited = hole[0][1] == hole[1][1]
    if v1 == v2:
        return min(0.95, 0.52 + (v1 - 2) * 0.036)
    score = (v1 + v2) / 28.0
    if suited:
        score += 0.08
    gap = v1 - v2
    if gap == 1:
        score += 0.05
    elif gap == 2:
        score += 0.025
    elif gap >= 5:
        score -= 0.07
    if v1 == 14:
        score += 0.11
    elif v1 == 13:
        score += 0.05
    return max(0.12, min(0.86, score))


def _estimate_equity(hole, board, trials=64):
    """Fast Monte-Carlo equity estimate against a random opponent hand."""
    if not hole:
        return 50
    if not board:
        return int(round(_preflop_strength(hole) * 100))
    known = set(hole) | set(board)
    rem = [(r, s) for r in RANKS for s in SUITS if (r, s) not in known]
    need = 5 - len(board)
    wins = 0.0
    for _ in range(trials):
        draw = random.sample(rem, 2 + need)
        opp = draw[:2]
        full_b = board + draw[2:]
        ps = _eval_hand(hole + full_b)
        os_ = _eval_hand(opp + full_b)
        if ps > os_:
            wins += 1.0
        elif ps == os_:
            wins += 0.5
    return int(round(100.0 * wins / trials))


class Game:
    TITLE = "TEXAS HOLD'EM NLH"
    CONTROLS = "[Space] Call/Check · [↑] Raise · [→] All-In · [↓] Fold · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.bankroll = 1000
        self.ai_stack = 1000
        self.best = 1000
        self.score = 1000.0
        self.sb = 10
        self.bb = 20

        self.deck = []
        self.player = []
        self.ai = []
        self.board = []
        self.pot = 0
        self.p_street = 0
        self.a_street = 0
        self.player_btn = True
        self.street = "PREFLOP"  # PREFLOP | FLOP | TURN | RIVER | RUNOUT | DONE
        self.turn = "player"     # player | ai | runout | done
        self.ai_act_txt = "WAITING"
        self.banner = ""
        self.banner_rgb = (145, 225, 250)
        self.acted_this_street = 0
        self.win_cards = set()
        self.cached_eq = 50
        self.action_log = []

        # Adaptive Shark telemetry
        self.hands_played = 0
        self.p_folds = 0
        self.p_raises = 0
        self.p_calls = 0

        self.wait_t = 0.0
        self.ai_think_t = 0.0
        self.runout_t = 0.0
        self.auto_cd = 0.72
        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.bloom_rgb = (255, 235, 110)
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
        self._new_hand()

    def _log(self, msg):
        self.action_log.append(msg)
        if len(self.action_log) > 6:
            self.action_log = self.action_log[-6:]

    def _popup(self, x, y, text, rgb):
        self.popups.append([x, y, text, rgb, 1.15, 1.15])

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.56)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _new_hand(self):
        if self.bankroll < self.bb:
            self.bankroll = 1000
        if self.ai_stack < self.bb:
            self.ai_stack = 1000
        self.deck = [(r, s) for r in RANKS for s in SUITS]
        random.shuffle(self.deck)
        self.player = [self.deck.pop(), self.deck.pop()]
        self.ai = [self.deck.pop(), self.deck.pop()]
        self.board = []
        self.win_cards = set()
        self.pot = 0
        self.p_street = 0
        self.a_street = 0
        self.player_btn = not self.player_btn
        self.street = "PREFLOP"
        self.acted_this_street = 0
        self.hands_played += 1
        self.action_log = []

        if self.player_btn:
            psb = min(self.sb, self.bankroll)
            abb = min(self.bb, self.ai_stack)
            self.bankroll -= psb
            self.ai_stack -= abb
            self.p_street = psb
            self.a_street = abb
            self.pot = psb + abb
            self.turn = "player"
            self.ai_act_txt = f"BB {abb}"
            self._log(f"H#{self.hands_played}: YOU SB {psb}, AI BB {abb}")
        else:
            asb = min(self.sb, self.ai_stack)
            pbb = min(self.bb, self.bankroll)
            self.ai_stack -= asb
            self.bankroll -= pbb
            self.a_street = asb
            self.p_street = pbb
            self.pot = asb + pbb
            self.turn = "ai"
            self.ai_think_t = 0.42
            self.ai_act_txt = f"SB {asb}"
            self._log(f"H#{self.hands_played}: AI SB {asb}, YOU BB {pbb}")

        self.cached_eq = _estimate_equity(self.player, self.board)
        self._refresh_prompt()

    def _to_call(self):
        return max(0, self.a_street - self.p_street)

    def _refresh_prompt(self):
        if self.street in ("DONE", "RUNOUT"):
            return
        if self.turn == "ai":
            self.banner = "SHARK IS READING YOUR RANGE..."
            self.banner_rgb = (255, 205, 95)
            return
        tc = self._to_call()
        if tc > 0:
            self.banner = f"[Space] CALL {tc} · [↑] RAISE · [→] ALL-IN · [↓] FOLD"
        else:
            self.banner = "[Space] CHECK · [↑] BET · [→] ALL-IN · [↓] FOLD"
        self.banner_rgb = (135, 225, 250)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.ai_stack = 1000
            self.best = 1000
            self.score = 1000.0
            self.hands_played = 0
            self.p_folds = 0
            self.p_raises = 0
            self.p_calls = 0
            self._new_hand()

    def _advance_street(self):
        self.p_street = 0
        self.a_street = 0
        self.acted_this_street = 0
        if self.bankroll == 0 or self.ai_stack == 0:
            if len(self.board) < 5:
                self.street = "RUNOUT"
                self.turn = "runout"
                self.runout_t = 0.36
                self.banner = "ALL-IN SHOWDOWN! RUNNING OUT THE BOARD..."
                self.banner_rgb = (255, 225, 95)
                self._log("ALL-IN! RUNOUT")
                return
            self._showdown()
            return

        if self.street == "PREFLOP":
            self.board.extend([self.deck.pop(), self.deck.pop(), self.deck.pop()])
            self.street = "FLOP"
            self._log("DEALT FLOP")
        elif self.street == "FLOP":
            self.board.append(self.deck.pop())
            self.street = "TURN"
            self._log("DEALT TURN")
        elif self.street == "TURN":
            self.board.append(self.deck.pop())
            self.street = "RIVER"
            self._log("DEALT RIVER")
        else:
            self._showdown()
            return

        self.cached_eq = _estimate_equity(self.player, self.board)
        if self.player_btn:
            self.turn = "ai"
            self.ai_think_t = 0.44
            self.ai_act_txt = "THINKING"
        else:
            self.turn = "player"
            self.ai_act_txt = "WAITING"
        self._refresh_prompt()

    def _showdown(self):
        self.street = "DONE"
        self.turn = "done"
        self.wait_t = 0.0
        ps = _eval_hand(self.player + self.board)
        as_ = _eval_hand(self.ai + self.board)
        p_name = CAT_NAMES[ps[0]]
        a_name = CAT_NAMES[as_[0]]
        from_user = not self.auto_mode

        if ps > as_:
            self.bankroll += self.pot
            self.win_cards = _best_five_set(self.player + self.board)
            big = ps[0] >= 4 or self.pot >= 400
            self.hitstop_t = 0.09 if big else 0.04
            self.bloom_t = 0.55 if big else 0.30
            self.bloom_rgb = (255, 235, 95) if big else (95, 255, 165)
            self.border_flash = 0.34 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.banner = f"WIN +{self.pot} CR ({p_name} > {a_name}) · [Space] NEXT"
            self.banner_rgb = (120, 255, 165)
            self.ai_act_txt = a_name
            self._log(f"WIN +{self.pot} ({p_name})")
            self._popup(self.w * 0.40, self.h * 0.55, f"+{self.pot} CR!", (255, 240, 105))
            self._sparks(self.w * 0.40, self.h * 0.52, 22 if big else 12, (255, 240, 120), (85, 245, 155))
            if from_user:
                self.sfx.play("win" if big else "coin")
        elif as_ > ps:
            self.ai_stack += self.pot
            self.win_cards = _best_five_set(self.ai + self.board)
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self.bloom_t = 0.32
            self.bloom_rgb = (255, 65, 85)
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.banner = f"SHARK WINS ({a_name} > {p_name}) · [Space] NEXT"
            self.banner_rgb = (255, 85, 105)
            self.ai_act_txt = a_name
            self._log(f"LOST ({a_name})")
            self._sparks(self.w * 0.40, self.h * 0.30, 14, (255, 120, 110), (220, 35, 65))
            if from_user:
                self.sfx.play("crash")
        else:
            half = self.pot // 2
            self.bankroll += half + (self.pot % 2)
            self.ai_stack += half
            self.win_cards = _best_five_set(self.player + self.board)
            self.banner = f"SPLIT POT ({p_name}) · [Space] NEXT"
            self.banner_rgb = (175, 210, 245)
            self.ai_act_txt = a_name
            self._log(f"SPLIT ({p_name})")
            if from_user:
                self.sfx.play("select")

        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def _end_by_fold(self, folder):
        self.street = "DONE"
        self.turn = "done"
        self.wait_t = 0.0
        from_user = not self.auto_mode
        if folder == "ai":
            self.bankroll += self.pot
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.bloom_t = 0.28
            self.bloom_rgb = (95, 255, 165)
            self.ai_act_txt = "FOLDED"
            self.banner = f"SHARK FOLDS! +{self.pot} CR · [Space] NEXT"
            self.banner_rgb = (125, 255, 175)
            self._log(f"SHARK FOLDS +{self.pot}")
            self._popup(self.w * 0.40, self.h * 0.55, f"+{self.pot} CR", (125, 255, 175))
            self._sparks(self.w * 0.40, self.h * 0.50, 12, (145, 255, 185), (45, 195, 125))
            if from_user:
                self.sfx.play("coin")
        else:
            self.ai_stack += self.pot
            self.ai_act_txt = "COLLECTS"
            self.banner = f"YOU FOLDED · [Space] NEXT HAND"
            self.banner_rgb = (245, 130, 125)
            self._log("YOU FOLDED")
            if from_user:
                self.sfx.play("deflect")
        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def _player_act(self, move, from_user=True):
        if self.street in ("DONE", "RUNOUT") or self.turn != "player":
            return
        tc = self._to_call()
        if move == "fold":
            self.p_folds += 1
            self._end_by_fold("player")
            return

        if move == "call":
            pay = min(tc, self.bankroll)
            self.bankroll -= pay
            self.p_street += pay
            self.pot += pay
            if tc > 0:
                self.p_calls += 1
                self._log(f"YOU CALL {pay}")
            else:
                self._log("YOU CHECK")
            self.acted_this_street += 1
            if from_user:
                self.sfx.play("select")
            if self.acted_this_street >= 2 or (tc > 0 and (self.bankroll == 0 or self.ai_stack == 0)):
                self._advance_street()
            else:
                self.turn = "ai"
                self.ai_think_t = 0.40
                self._refresh_prompt()
            return

        if move in ("raise", "allin"):
            if move == "allin":
                extra = self.bankroll
            else:
                target_raise = max(self.bb * 2, int(self.pot * 0.65))
                extra = min(self.bankroll, tc + target_raise)
            if extra <= tc:
                self._player_act("call", from_user=from_user)
                return
            max_useful = tc + self.ai_stack
            pay = min(extra, max_useful)
            if pay <= tc:
                self._player_act("call", from_user=from_user)
                return
            self.bankroll -= pay
            self.p_street += pay
            self.pot += pay
            self.p_raises += 1
            self.acted_this_street = 1
            self._log(f"YOU ALL-IN {pay}" if move == "allin" else f"YOU RAISE +{pay - tc}")
            if from_user:
                self.sfx.play("boost" if move == "allin" else "jump")
            self.turn = "ai"
            self.ai_think_t = 0.45
            self._refresh_prompt()

    def _ai_strength(self):
        if not self.board:
            return _preflop_strength(self.ai)
        sc = _eval_hand(self.ai + self.board)
        cat = sc[0]
        base = {
            0: 0.24 + (sc[1][0] - 2) * 0.014 if sc[1] else 0.25,
            1: 0.46 + (sc[1][0] - 2) * 0.018,
            2: 0.72,
            3: 0.80,
            4: 0.86,
            5: 0.89,
            6: 0.94,
            7: 0.98,
            8: 0.99,
            9: 1.00,
        }[cat]
        if len(self.board) < 5 and cat < 4:
            all_c = self.ai + self.board
            suit_cnt = {}
            for _, s in all_c:
                suit_cnt[s] = suit_cnt.get(s, 0) + 1
            if max(suit_cnt.values()) == 4:
                base += 0.14
        return min(0.99, base)

    def _ai_step(self):
        if self.street in ("DONE", "RUNOUT") or self.turn != "ai":
            return
        tc = max(0, self.p_street - self.a_street)
        strength = self._ai_strength()
        fold_rate = self.p_folds / max(3, self.hands_played)
        bluff_prob = 0.28 if fold_rate > 0.48 else 0.14
        is_bluff = random.random() < bluff_prob
        pot_odds = tc / max(1, self.pot + tc)

        if tc > 0:
            if strength < pot_odds + 0.14 and not (is_bluff and tc <= self.pot * 0.6):
                self._end_by_fold("ai")
                return
            if (strength > 0.78 or (is_bluff and strength > 0.42)) and self.ai_stack > tc + self.bb and self.acted_this_street < 2 and self.bankroll > 0:
                raise_amt = min(self.ai_stack, tc + max(self.bb * 2, int(self.pot * 0.6)), tc + self.bankroll)
                if raise_amt > tc:
                    self.ai_stack -= raise_amt
                    self.a_street += raise_amt
                    self.pot += raise_amt
                    self.acted_this_street = 1
                    self.ai_act_txt = f"RAISE +{raise_amt - tc}"
                    self._log(f"AI RAISE +{raise_amt - tc}")
                    self.turn = "player"
                    self._refresh_prompt()
                    return
            pay = min(tc, self.ai_stack)
            self.ai_stack -= pay
            self.a_street += pay
            self.pot += pay
            self.ai_act_txt = f"CALL {pay}"
            self._log(f"AI CALL {pay}")
            self.acted_this_street += 1
            self._advance_street()
        else:
            if (strength > 0.62 or is_bluff) and self.ai_stack >= self.bb and self.bankroll > 0:
                bet = min(self.ai_stack, self.bankroll, max(self.bb, int(self.pot * random.choice([0.5, 0.75]))))
                self.ai_stack -= bet
                self.a_street += bet
                self.pot += bet
                self.acted_this_street = 1
                self.ai_act_txt = f"BET {bet}"
                self._log(f"AI BET {bet}")
                self.turn = "player"
                self._refresh_prompt()
            else:
                self.ai_act_txt = "CHECK"
                self._log("AI CHECK")
                self.acted_this_street += 1
                if self.acted_this_street >= 2:
                    self._advance_street()
                else:
                    self.turn = "player"
                    self._refresh_prompt()

    def on_key(self, action):
        self._take_control()
        if self.street == "RUNOUT":
            if action == "action":
                while len(self.board) < 5:
                    self.board.append(self.deck.pop())
                self._showdown()
            return
        if self.street == "DONE":
            if action in ("action", "jump", "down", "right", "left", "slow"):
                self._new_hand()
                self.sfx.play("select")
            return
        if self.turn != "player":
            return
        if action == "action":
            self._player_act("call", from_user=True)
        elif action == "jump":
            self._player_act("raise", from_user=True)
        elif action == "right":
            self._player_act("allin", from_user=True)
        elif action in ("down", "slow"):
            self._player_act("fold", from_user=True)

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

        if self.street == "RUNOUT":
            self.runout_t -= dt
            if self.runout_t <= 0:
                if len(self.board) == 0:
                    self.board.extend([self.deck.pop(), self.deck.pop(), self.deck.pop()])
                    self.runout_t = 0.42
                elif len(self.board) < 5:
                    self.board.append(self.deck.pop())
                    self.runout_t = 0.42
                else:
                    self._showdown()
                    return
                self.cached_eq = _estimate_equity(self.player, self.board)
                if not self.auto_mode:
                    self.sfx.play("select")
            return

        if self.street == "DONE":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.55:
                self._new_hand()
            return

        if self.turn == "ai":
            self.ai_think_t -= dt
            if self.ai_think_t <= 0:
                self._ai_step()
            return

        if self.auto_mode and self.turn == "player":
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.72
                strength = self.cached_eq / 100.0
                tc = self._to_call()
                if tc > 0 and strength < 0.34 and tc > self.bb * 2:
                    self._player_act("fold", from_user=False)
                elif strength > 0.70 and random.random() < 0.55:
                    self._player_act("raise", from_user=False)
                else:
                    self._player_act("call", from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Rich radial emerald casino felt with table spotlight + win bloom
        bgs = []
        cx_l, cy_l = w * 0.38, h * 0.50
        bm = min(1.0, self.bloom_t / 0.45) * 0.24 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([8, 14, 14])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.55)
                dy = (r - cy_l) / max(1.0, h * 0.60)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 5 + glow * 8
                bg_ = 16 + glow * 20
                bb = 12 + glow * 13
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

        def draw_mini_card(row, cx, card, face_down=False, glow=False):
            if cx + 4 > w:
                return
            if face_down:
                for i, ch in enumerate(" ▓▓ "):
                    put(row, cx + i, ch, (95, 135, 205), bg_override=(22, 34, 64))
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                fg_c = (220, 35, 58) if is_red else (20, 26, 40)
                bg_c = (255, 248, 198) if glow else (244, 242, 234)
                tok = f"{rk}{su}"
                pad_s = f"{tok:^4s}" if len(tok) <= 3 else tok[:4]
                for i, ch in enumerate(pad_s):
                    put(row, cx + i, ch, fg_c, bg_override=bg_c)

        def draw_framed_card(top_r, cx, card, face_down=False, glow=False, tall=False):
            cw = 6 if tall else 5
            ch_h = 4 if tall else 3
            if cx + cw > w or top_r + ch_h > h - 1:
                return
            # Subtle felt shadow
            for sr in range(top_r + 1, min(h - 1, top_r + ch_h + 1)):
                if 0 <= cx + cw < w:
                    bgs[sr][cx + cw] = [_clamp(bgs[sr][cx + cw][0] - 5), _clamp(bgs[sr][cx + cw][1] - 9), _clamp(bgs[sr][cx + cw][2] - 6)]
            if face_down:
                bdr_fg = (95, 145, 225)
                bg_c = (22, 36, 72)
                inner_w = cw - 2
                put_str(top_r, cx, "┌" + "─" * inner_w + "┐", bdr_fg, shake=True, bg_override=bg_c)
                for rr in range(1, ch_h - 1):
                    pat = ("░▒▓" * 3)[:inner_w]
                    put_str(top_r + rr, cx, "│" + pat + "│", (75, 118, 195), shake=True, bg_override=bg_c)
                put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", bdr_fg, shake=True, bg_override=bg_c)
            else:
                rk, su = card
                is_red = su in ("♥", "♦")
                fg_c = (218, 30, 56) if is_red else (20, 26, 44)
                bdr_fg = (215, 165, 35) if glow else (155, 150, 140)
                bg_c = (255, 248, 204) if glow else (246, 244, 236)
                inner_w = cw - 2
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

        def draw_framed_slot(top_r, cx, tall=False):
            cw = 6 if tall else 5
            ch_h = 4 if tall else 3
            if cx + cw > w or top_r + ch_h > h - 1:
                return
            inner_w = cw - 2
            fg_s = (45, 88, 66)
            bg_s = (10, 30, 22)
            put_str(top_r, cx, "┌" + "─" * inner_w + "┐", fg_s, shake=False, bg_override=bg_s)
            for rr in range(1, ch_h - 1):
                put_str(top_r + rr, cx, "│" + "·" * inner_w + "│", (38, 74, 56), shake=False, bg_override=bg_s)
            put_str(top_r + ch_h - 1, cx, "└" + "─" * inner_w + "┘", fg_s, shake=False, bg_override=bg_s)

        tc = self._to_call()
        odds_pct = int(round((tc / max(1, self.pot + tc)) * 100)) if tc > 0 else 0
        reveal_ai = (self.street in ("DONE", "RUNOUT")) and self.ai_act_txt not in ("FOLDED", "COLLECTS")
        p_eval = _eval_hand(self.player + self.board)
        p_rank_str = CAT_NAMES[p_eval[0]]
        fold_pct = int(round(100 * self.p_folds / max(1, self.hands_played)))
        shark_mode = "BLUFF+" if fold_pct >= 45 else ("VALUE+" if self.p_calls > self.p_folds + 2 else "BALANCED")

        if h < 12:
            # Compact 7..11 row fallback
            panel_x = max(36, w - 18)
            sh_btn = "◉" if not self.player_btn else " "
            put_str(1, 2, f"{sh_btn}SHARK({self.ai_stack:4d})", (235, 175, 165))
            for i, card in enumerate(self.ai):
                draw_mini_card(1, 15 + i * 5, card, face_down=not reveal_ai, glow=(card in self.win_cards))
            put_str(1, 26, self.ai_act_txt[: max(1, panel_x - 27)], (255, 205, 110), max_x=panel_x - 1)

            pot_bar = f"POT {self.pot} · EQ {self.cached_eq}%" + (f" vs ODDS {odds_pct}%" if tc > 0 else "")
            put_str(2, 10, pot_bar, (255, 225, 105), max_x=panel_x - 1)

            put_str(3, 2, f"{self.street[:7]:<7s}", (125, 220, 170))
            for i in range(5):
                if i < len(self.board):
                    draw_mini_card(3, 10 + i * 5, self.board[i], glow=(self.board[i] in self.win_cards))
                else:
                    put_str(3, 10 + i * 5, " ·· ", (48, 86, 66), bg_override=(10, 30, 22))

            if self.p_street > 0 or self.a_street > 0:
                put_str(4, 10, f"BETS: YOU {self.p_street} · SHARK {self.a_street}", (135, 195, 170), max_x=panel_x - 1)

            pl_btn = "◉" if self.player_btn else " "
            put_str(5, 2, f"{pl_btn}YOU  ({self.bankroll:4d})", (125, 255, 190))
            for i, card in enumerate(self.player):
                draw_mini_card(5, 15 + i * 5, card, glow=(card in self.win_cards))
            put_str(5, 26, p_rank_str[: max(1, panel_x - 27)], (255, 235, 120), max_x=panel_x - 1)

            side = [
                (f"POT  {self.pot:5d} CR", (255, 230, 95)),
                (f"CALL {tc:5d} CR", (125, 230, 255) if tc > 0 else (120, 170, 155)),
                (f"EQ {self.cached_eq:2d}% OD {odds_pct:2d}%", (120, 255, 165) if self.cached_eq >= odds_pct else (255, 130, 130)),
                (f"AI: {shark_mode}", (245, 145, 155)),
                (f"HAND #{self.hands_played:<4d}", (145, 205, 185)),
            ]
            for idx, (stxt, scol) in enumerate(side):
                if 1 + idx < h - 1:
                    put_str(1 + idx, panel_x, stxt, scol, max_x=w - 1)
        else:
            # Spacious dynamic multi-row mode (h in 12..22, w in 56..112)!
            tall_cards = (h >= 18 and w >= 86)
            cw = 6 if tall_cards else 5
            ch_h = 4 if tall_cards else 3
            gap = 2 if w >= 78 else 1
            show_panel = w >= 74
            table_w = (w - 25) if show_panel else w
            panel_x = table_w + 1

            # Vertical layout anchors scaled to h
            ai_r = 1
            board_r = max(ai_r + ch_h + 1, (h - ch_h) // 2)
            you_r = min(h - 1 - ch_h, max(board_r + ch_h + 1, h - ch_h - 1))
            if you_r < board_r + ch_h:
                board_r = max(ai_r + ch_h, (h - ch_h) // 2 - 1)
                you_r = min(h - 1 - ch_h, board_r + ch_h)

            # Shark AI section (top)
            ai_cards_w = 2 * cw + gap
            ax0 = max(18, (table_w - ai_cards_w) // 2)
            btn_ai = "[D]" if not self.player_btn else "   "
            put_str(ai_r, 2, f"SHARK AI {btn_ai}", (245, 165, 160), max_x=ax0 - 1)
            put_str(ai_r + 1, 2, f"STACK: {self.ai_stack:4d} CR", (220, 200, 175), max_x=ax0 - 1)
            put_str(ai_r + 2, 2, f"ACT: {self.ai_act_txt}", (255, 210, 105), max_x=ax0 - 1)
            for i, card in enumerate(self.ai):
                draw_framed_card(ai_r, ax0 + i * (cw + gap), card, face_down=not reveal_ai, glow=(card in self.win_cards), tall=tall_cards)
            if self.a_street > 0 and ax0 + ai_cards_w + 2 < table_w - 6:
                put_str(ai_r + 1, ax0 + ai_cards_w + 2, f"◉ BET {self.a_street}", (255, 195, 110), max_x=table_w - 1)

            # Pot & street ribbon above board if space allows
            if board_r - (ai_r + ch_h) >= 1:
                rib_r = board_r - 1
                st_str = " · ".join(f"[{s}]" if s == self.street else s for s in ("PREFLOP", "FLOP", "TURN", "RIVER"))
                pot_lbl = f"◉ POT {self.pot} CR ◉"
                if table_w >= len(st_str) + len(pot_lbl) + 6:
                    put_str(rib_r, 2, st_str, (120, 215, 165), max_x=table_w - len(pot_lbl) - 3)
                    put_str(rib_r, table_w - len(pot_lbl) - 2, pot_lbl, (255, 232, 95), bg_override=(48, 38, 14))
                else:
                    px = max(2, (table_w - len(pot_lbl)) // 2)
                    put_str(rib_r, px, pot_lbl, (255, 232, 95), bg_override=(48, 38, 14))

            # Community Board (5 framed cards centered in table area)
            b_cards_w = 5 * cw + 4 * gap
            bx0 = max(2, (table_w - b_cards_w) // 2)
            for i in range(5):
                cx = bx0 + i * (cw + gap)
                if i < len(self.board):
                    draw_framed_card(board_r, cx, self.board[i], glow=(self.board[i] in self.win_cards), tall=tall_cards)
                else:
                    draw_framed_slot(board_r, cx, tall=tall_cards)

            # Player Equity vs Pot Odds ribbon between board and player if room
            if you_r - (board_r + ch_h) >= 1:
                eq_r = board_r + ch_h
                ev_tag = " +EV CALL" if (tc > 0 and self.cached_eq >= odds_pct) else (" -EV CALL" if tc > 0 else " FREE CHECK")
                eq_txt = f"HAND: {p_rank_str} · WIN EQ {self.cached_eq}%" + (f" vs ODDS {odds_pct}%{ev_tag}" if tc > 0 else "")
                eq_col = (120, 255, 170) if self.cached_eq >= odds_pct else (255, 165, 110)
                ex = max(2, (table_w - min(len(eq_txt), table_w - 4)) // 2)
                put_str(eq_r, ex, eq_txt, eq_col, max_x=table_w - 1)

            # Player section (bottom)
            btn_pl = "[D]" if self.player_btn else "   "
            put_str(you_r, 2, f"YOU      {btn_pl}", (125, 255, 190), max_x=ax0 - 1)
            put_str(you_r + 1, 2, f"STACK: {self.bankroll:4d} CR", (255, 235, 110), max_x=ax0 - 1)
            put_str(you_r + 2, 2, p_rank_str[: max(1, ax0 - 3)], (145, 240, 210), max_x=ax0 - 1)
            for i, card in enumerate(self.player):
                draw_framed_card(you_r, ax0 + i * (cw + gap), card, glow=(card in self.win_cards), tall=tall_cards)
            if self.p_street > 0 and ax0 + ai_cards_w + 2 < table_w - 6:
                put_str(you_r + 1, ax0 + ai_cards_w + 2, f"◉ IN {self.p_street}", (125, 240, 255), max_x=table_w - 1)

            # Right-hand Telemetry & Action Log Panel
            if show_panel:
                for rr in range(1, h - 1):
                    put(rr, panel_x - 1, "│", (42, 82, 62), shake=False)
                pw = w - panel_x - 1
                put_str(1, panel_x, "TABLE TELEMETRY", (255, 225, 105), max_x=w - 1)
                put_str(2, panel_x, f"POT    : {self.pot:5d} CR", (255, 235, 115), max_x=w - 1)
                put_str(3, panel_x, f"TO CALL: {tc:5d} CR", (125, 230, 255) if tc > 0 else (120, 170, 155), max_x=w - 1)
                put_str(4, panel_x, f"POT ODD: {odds_pct:4d}%", (255, 195, 115), max_x=w - 1)
                eq_col = (120, 255, 165) if self.cached_eq >= odds_pct else (255, 120, 120)
                put_str(5, panel_x, f"WIN EQ : {self.cached_eq:4d}%", eq_col, max_x=w - 1)
                # Mini equity bar
                bw = max(6, min(14, pw - 2))
                bf = int(round(bw * self.cached_eq / 100.0))
                put_str(6, panel_x, "█" * bf + "░" * (bw - bf), eq_col, max_x=w - 1)
                put_str(7, panel_x, f"SHARK  : {shark_mode}", (245, 145, 155), max_x=w - 1)
                if h >= 13:
                    put_str(8, panel_x, "─" * min(pw, 22), (42, 82, 62), max_x=w - 1)
                    put_str(9, panel_x, "ACTION LOG", (155, 215, 185), max_x=w - 1)
                    max_lines = max(1, h - 11)
                    for li, ltxt in enumerate(self.action_log[-max_lines:]):
                        if 10 + li < h - 1:
                            put_str(10 + li, panel_x, ltxt[:pw], (175, 210, 195), max_x=w - 1)

        # Row h-1: Action / Result banner
        btxt = self.banner[: w - 2]
        put_str(h - 1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb)

        # Particles & Floating Popups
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
        left_h = f"NLH HU · {self.sb}/{self.bb} · HAND #{self.hands_played}" if not self.auto_mode else "AUTO DEMO · ADAPTIVE SHARK AI"
        put_str(0, 1, left_h, (125, 240, 185))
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
        rows.append(f"\x1b[38;2;175;120;65;48;2;24;16;12m{'▀' * w}\x1b[0m")
        return rows
