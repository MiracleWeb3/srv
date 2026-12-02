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
    "key": "tavern",
    "name": "SMUGGLER'S TAVERN",
    "bg": (15, 11, 10),
    "bg2": (24, 17, 14),
    "panel": (22, 17, 16),
    "border": (132, 98, 62),
    "text": (244, 234, 214),
    "muted": (150, 134, 118),
    "accent": (240, 184, 78),
    "accent2": (102, 224, 240),
    "good": (98, 234, 152),
    "warn": (250, 192, 74),
    "bad": (244, 78, 94),
    "gold": (255, 222, 96),
}

# Large 5-row x 10-col sculpted 3D ASCII Dice (9-col symmetric face + 1-col 3D shade!)
DIE_5x9 = {
    1: (
        "╭───────╮ ",
        "│       │▌",
        "│   ●   │▌",
        "│       │▌",
        "╰───────╯▀",
    ),
    2: (
        "╭───────╮ ",
        "│ ●     │▌",
        "│       │▌",
        "│     ● │▌",
        "╰───────╯▀",
    ),
    3: (
        "╭───────╮ ",
        "│ ●     │▌",
        "│   ●   │▌",
        "│     ● │▌",
        "╰───────╯▀",
    ),
    4: (
        "╭───────╮ ",
        "│ ●   ● │▌",
        "│       │▌",
        "│ ●   ● │▌",
        "╰───────╯▀",
    ),
    5: (
        "╭───────╮ ",
        "│ ●   ● │▌",
        "│   ●   │▌",
        "│ ●   ● │▌",
        "╰───────╯▀",
    ),
    6: (
        "╭───────╮ ",
        "│ ●   ● │▌",
        "│ ●   ● │▌",
        "│ ●   ● │▌",
        "╰───────╯▀",
    ),
}

DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}


def _binom_tail(u, k_need, p):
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
    V2_KEYS = True
    TITLE = "LIAR'S DICE"
    CONTROLS = "[↑/↓] Кол-во · [←/→ или 1-6] Грань · [Space/Enter] Ставка · [c/x/e] ЛЖЕЦ! · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.match_wins = 0

        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        # Players: 0=YOU, 1=CAPT. VEX (aggro), 2=QM KAI (calculated)
        self.names = ["YOU", "VEX", "KAI"]
        self.roles = ["SMUGGLER", "AGGRO PIRATE", "CALC SHARK"]
        self.bot_thresh = {0: 0.30, 1: 0.28, 2: 0.35}
        self.bot_bluff = {0: 0.12, 1: 0.20, 2: 0.09}
        self.bluff_seen = [0, 0, 0]
        self.calls_seen = [0, 0, 0]
        self.bot_nervous = [0.0, 0.0, 0.0]  # 0..1 visual tell intensity when bluffing!

        self.dice_counts = [4, 4, 4]
        self.hands = [[], [], []]
        self.palifico_used = [False, False, False]
        self.is_palifico = False
        self.round_num = 0

        self.turn = 0
        self.cur_bid = None
        self.last_bidder = None
        self.bid_history = []  # list of (actor, qty, face)
        self.prop_qty = 2
        self.prop_face = 3

        self.phase = "PLAY"  # PLAY | REVEAL | MATCH_END
        self.wait_t = 0.0
        self.reveal_caller = None
        self.reveal_loser = None
        self.reveal_actual = 0
        self.last_actions = ["READY", "READY", "READY"]

        self.banner = "SMUGGLER'S TAVERN · 1s ARE WILD! PLACE OPENING BID"
        self.banner_key = "gold"
        self.delta_text = ""
        self.delta_key = "gold"
        self.delta_t = 0.0

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.t = 0.0
        self.particles = []

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._ansi_fg = {}
        self._ansi_bg = {}
        self._pal = {}
        self._rebuild_bg()
        self._new_match()

    def _log(self, msg, key="text"):
        self.log_lines.append((msg, key))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_delta(self, msg, key):
        self.delta_text = msg
        self.delta_key = key
        self.delta_t = 1.85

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

        oak_dark = _mix(bg, (10, 6, 4), 0.30)
        oak_mid = _mix(bg2, accent, 0.14)
        cup_bg = _mix(panel, bg, 0.35)
        cup_active = _mix(panel, accent, 0.22)
        pal_bg = _mix(bg, bad, 0.38)
        wild_bg = _mix(bg, gold, 0.26)
        die_ivory = (238, 228, 208)
        die_wild = (255, 224, 96)
        die_match = (118, 242, 158)
        die_shade = _mix(bg, (0, 0, 0), 0.45)
        pip_blk = (22, 18, 24)
        pip_red = (198, 26, 42)
        plank_fg = _mix(oak_mid, border, 0.22)

        self._pal = {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "oak_dark": oak_dark, "oak_mid": oak_mid,
            "cup_bg": cup_bg, "cup_active": cup_active,
            "pal_bg": pal_bg, "wild_bg": wild_bg,
            "die_ivory": die_ivory, "die_wild": die_wild, "die_match": die_match,
            "die_shade": die_shade, "pip_blk": pip_blk, "pip_red": pip_red,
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

        # Precompute Smuggler's Oak Tavern table spotlight + wooden plank seam lines ONCE!
        cx = stage_w * 0.50
        cy = h * 0.50
        rx = max(1.0, stage_w * 0.54)
        ry = max(1.0, h * 0.56)
        for r in range(h):
            for c in range(stage_w):
                if r == 0:
                    bg_m[r][c] = bg2
                    continue
                dx = (c - cx) / rx
                dy = (r - cy) / ry
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.82)
                bg_m[r][c] = _mix(oak_dark, oak_mid, glow * 0.78)
                if r >= 2 and r % 5 == 0 and (c + r) % 7 != 0:
                    ch[r][c] = "─"
                    fg[r][c] = plank_fg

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

    def _sparks(self, x, y, count, c0, c1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-20.0, 20.0),
                random.uniform(-6.5, 6.5),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                c0,
                c1,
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

    def _new_match(self, reset_bank=False):
        if reset_bank:
            self.bankroll = 1000
            self.score = 1000.0
            self.match_wins = 0
            self.log_lines = []
            self.delta_t = 0.0
            self.particles = []
        self.dice_counts = [4, 4, 4]
        self.palifico_used = [False, False, False]
        self.round_num = 0
        self.bluff_seen = [0, 0, 0]
        self.calls_seen = [0, 0, 0]
        self._log("NEW TAVERN MATCH · 12 DICE IN PLAY", "gold")
        self._start_round(starter=0)

    def _start_round(self, starter):
        self.round_num += 1
        if self.dice_counts[starter] <= 0:
            starter = self._next_alive(starter)
        self.turn = starter
        self.cur_bid = None
        self.last_bidder = None
        self.bid_history = []
        self.phase = "PLAY"
        self.reveal_caller = None
        self.reveal_loser = None
        self.last_actions = ["READY" if self.dice_counts[i] > 0 else "OUT" for i in range(3)]
        self.bot_nervous = [0.0, 0.0, 0.0]

        self.is_palifico = False
        if self.dice_counts[starter] == 1 and not self.palifico_used[starter]:
            self.palifico_used[starter] = True
            self.is_palifico = True

        for i in range(3):
            self.hands[i] = sorted(random.randint(1, 6) for _ in range(self.dice_counts[i]))

        self._reset_proposal()
        if self.is_palifico:
            self.banner = f"PALIFICO ROUND #{self.round_num}! 1s NOT WILD · {self.names[starter]} OPENS"
            self.banner_key = "bad"
            self._log(f"PALIFICO ROUND #{self.round_num}! (1s NOT WILD)", "bad")
        else:
            self.banner = f"ROUND #{self.round_num} ({self._total_dice()} DICE) · {self.names[starter]} OPENS"
            self.banner_key = "gold"
            self._log(f"ROUND #{self.round_num} ({self._total_dice()}D) · {self.names[starter]} OPENS", "accent")
        self.wait_t = 0.65 if starter != 0 else 0.0

    def _reset_proposal(self):
        tot = max(1, self._total_dice())
        if self.cur_bid is None:
            if self.hands[0]:
                counts = [(self.hands[0].count(f) + (0 if self.is_palifico or f == 1 else self.hands[0].count(1)), f) for f in range(2, 7)]
                _, best_f = max(counts)
                self.prop_face = best_f
                self.prop_qty = min(tot, max(2, _count_matches(self.hands[0], best_f, self.is_palifico)))
            else:
                self.prop_qty, self.prop_face = 1, 2
            return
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
        if bid is None:
            return 1.0
        qty, face = bid
        own = _count_matches(self.hands[observer_idx], face, self.is_palifico)
        u = self._total_dice() - len(self.hands[observer_idx])
        p = (1.0 / 6.0) if (self.is_palifico or face == 1) else (1.0 / 3.0)
        return _binom_tail(u, max(0, qty - own), p)

    def _submit_bid(self, actor, qty, face, was_bluff=False):
        self.cur_bid = (qty, face)
        self.last_bidder = actor
        self.bid_history.append((actor, qty, face))
        if len(self.bid_history) > 5:
            self.bid_history = self.bid_history[-5:]
        self.last_actions[actor] = f"BID {qty}x[{face}]"
        if actor != 0:
            # Subtle probabilistic tell: nervous if bluffing, calm if strong!
            p_self = self._bid_prob_for(actor, (qty, face))
            self.bot_nervous[actor] = 0.85 if (was_bluff or p_self < 0.32) else (0.35 if p_self < 0.55 else 0.08)
        self.turn = self._next_alive(actor)
        self._reset_proposal()
        p_you = self._bid_prob_for(0, self.cur_bid) * 100.0
        self.banner = f"{self.names[actor]} BIDS {qty} x [{face}]  (P={p_you:.0f}%)"
        self.banner_key = "accent2" if actor == 0 else "gold"
        self._log(f"{self.names[actor]} BID {qty}×[{face}] (P={p_you:.0f}%)", "accent2" if actor == 0 else "text")
        self.sfx.play("select")
        self.wait_t = 0.78 if self.turn != 0 else 0.14

    def _call_liar(self, caller):
        if self.cur_bid is None or self.last_bidder is None:
            return
        bidder = self.last_bidder
        qty, face = self.cur_bid
        actual = sum(_count_matches(self.hands[i], face, self.is_palifico) for i in range(3))
        self.reveal_caller = caller
        self.reveal_actual = actual
        self.last_actions[caller] = "LIAR!!"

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
        self.wait_t = 2.60
        self.shake_t = 0.30
        self.shake_mag = 1.6
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w

        if loser == 0:
            self.border_flash = 0.34
            self.border_flash_col = 196
            self.crash_timer = 0.25
            self.banner = f"CUPS UP! {actual}×[{face}] vs {qty} · YOU LOSE 1 DIE! ([Space] NEXT)"
            self.banner_key = "bad"
            self._flash_delta("YOU -1 DIE!", "bad")
            self._log(f"{self.names[caller]} CALLED LIAR! {actual}×[{face}] -> YOU -1 DIE", "bad")
            self._sparks(stage_w * 0.5, self.h * 0.68, 20, self._pal["bad"], self._pal["warn"])
            self.sfx.play("crash")
        else:
            bonus = 75 if caller == 0 else 40
            self.bankroll += bonus
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            self.border_flash = 0.34
            self.border_flash_col = 82
            self.banner = f"CUPS UP! {actual}×[{face}] vs {qty} · {self.names[loser]} -1 DIE! (+{bonus} CR)"
            self.banner_key = "good"
            self._flash_delta(f"{self.names[loser]} -1D (+{bonus})", "good")
            self._log(f"{self.names[caller]} CALLED LIAR! {actual}×[{face}] -> {self.names[loser]} -1D (+{bonus})", "good")
            self._sparks(stage_w * 0.5, self.h * 0.30, 24, self._pal["gold"], self._pal["good"])
            self.sfx.play("boost" if caller == 0 else "coin")

    def _bot_decide(self, bot_idx):
        tot = self._total_dice()
        if self.cur_bid is not None:
            p_bin = self._bid_prob_for(bot_idx, self.cur_bid)
            bidder = self.last_bidder
            bluff_rate = (self.bluff_seen[bidder] + 0.5) / (self.calls_seen[bidder] + 2.0)
            trust_mult = 1.08 - 0.55 * bluff_rate
            p_post = min(1.0, p_bin * trust_mult)
            if p_post < self.bot_thresh[bot_idx]:
                self._call_liar(bot_idx)
                return

        cands = []
        for f in range(1, 7):
            mq = _min_qty_for_face(f, self.cur_bid, self.is_palifico)
            if mq <= tot:
                for q in range(mq, min(tot, mq + 1) + 1):
                    pb = self._bid_prob_for(bot_idx, (q, f))
                    cands.append((pb, q, f))

        if not cands:
            self._call_liar(bot_idx)
            return

        cands.sort(key=lambda x: (-x[0], x[1]))
        if self.cur_bid is not None and cands[0][0] < 0.16:
            self._call_liar(bot_idx)
            return

        if len(cands) >= 3 and random.random() < self.bot_bluff[bot_idx]:
            _, q, f = random.choice(cands[1 : min(4, len(cands))])
            self._submit_bid(bot_idx, q, f, was_bluff=True)
        else:
            _, q, f = cands[0]
            self._submit_bid(bot_idx, q, f, was_bluff=False)

    def _advance_from_reveal(self):
        alive = self._alive_players()
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w
        if self.dice_counts[0] <= 0:
            self.bankroll = max(200, self.bankroll - 200)
            self.score = float(self.bankroll)
            self.phase = "MATCH_END"
            self.banner = "OUT OF DICE (-200 CR)! PRESS [Space/Enter] FOR NEW MATCH"
            self.banner_key = "bad"
            self._flash_delta("BUSTED -200 CR", "bad")
            self._log("ELIMINATED FROM TABLE (-200 CR)", "bad")
            return
        if len(alive) == 1 and alive[0] == 0:
            self.match_wins += 1
            self.bankroll += 500
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            self.phase = "MATCH_END"
            self.border_flash = 0.45
            self.border_flash_col = 226
            self.banner = f"TAVERN CHAMPION! +500 CR (WINS: {self.match_wins}) · [Space/Enter] NEW MATCH"
            self.banner_key = "gold"
            self._flash_delta("+500 CR CHAMPION!", "gold")
            self._log(f"MATCH WON! +500 CR (TOTAL WINS: {self.match_wins})", "gold")
            self._sparks(stage_w * 0.5, self.h * 0.45, 30, self._pal["gold"], self._pal["good"])
            self.sfx.play("win")
            return
        self._start_round(starter=self.reveal_loser)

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
            self._new_match(reset_bank=True)
            self.sfx.play("select")
            return

        if self.phase == "REVEAL":
            if action in ("space", "enter", "action", "slow"):
                self.wait_t = 0.0
                self._advance_from_reveal()
                self.sfx.play("select")
            return

        if self.phase == "MATCH_END":
            if action in ("space", "enter", "action"):
                self._new_match(reset_bank=False)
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
        elif action in ("1", "2", "3", "4", "5", "6"):
            self.prop_face = int(action)
            mq = _min_qty_for_face(self.prop_face, self.cur_bid, self.is_palifico)
            self.prop_qty = min(tot, max(mq, 1))
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.prop_qty = min(tot, self.prop_qty + 1)
            self.sfx.play("select")
        elif action == "down":
            mq = _min_qty_for_face(self.prop_face, self.cur_bid, self.is_palifico)
            self.prop_qty = max(min(tot, mq), self.prop_qty - 1)
            self.sfx.play("select")
        elif action in ("space", "enter"):
            if _is_legal_bid(self.prop_qty, self.prop_face, self.cur_bid, self.is_palifico, tot):
                self._submit_bid(0, self.prop_qty, self.prop_face)
            else:
                self.banner = "BID TOO LOW! RAISE QTY/FACE OR SHOUT [c/x] LIAR!"
                self.banner_key = "bad"
                self.sfx.play("crash")
        elif action in ("slow", "action"):
            if self.cur_bid is not None:
                self._call_liar(0)
            else:
                self.banner = "OPEN THE ROUND FIRST WITH [Space/Enter] BID!"
                self.banner_key = "warn"
                self.sfx.play("select")

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.particles:
            w, h = self.w, self.h
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 0 <= p[1] < h
            ]

        if self.wait_t > 0:
            self.wait_t = max(0.0, self.wait_t - dt)
            return

        if self.phase == "REVEAL":
            self._advance_from_reveal()
            return

        if self.phase == "PLAY" and self.turn != 0:
            self._bot_decide(self.turn)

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

    def _rival_portrait(self, bi):
        """Returns 5-row expressive pirate/smuggler portrait with dynamic bluff tells!"""
        nerv = self.bot_nervous[bi]
        dart = int(self.t * 4.5) % 3
        sweat = "'" if (nerv >= 0.70 and int(self.t * 4.0) % 2 == 0) else " "
        if self.dice_counts[bi] == 0:
            return (
                "  ╭─────╮  ",
                "  │ x x │  ",
                "  │  ─  │  ",
                "  ╰─────╯  ",
                "  BUSTED!  ",
            )
        if bi == 1:
            # Captain Vex (Tricorn hat + eyepatch)
            eye = "■  o" if nerv < 0.65 else ("■ o " if dart == 0 else "■  O")
            mouth = "╰══╯" if nerv < 0.5 else "~~~~"
            tell = "SHIFTY!" if nerv >= 0.7 else ("SMIRK" if nerv < 0.25 else "CAGEY")
            return (
                " ◢███████◣ ",
                f" │ {eye} │{sweat}",
                f" │ {mouth} │ ",
                " ╱╲█████╱╲ ",
                f"  {tell:^7s}  ",
            )
        # Quartermaster Kai (Bandana + pipe smoke)
        eye = "o  o" if nerv < 0.65 else ("o  O" if dart != 1 else "O  o")
        smoke = "~" if (nerv < 0.5 and int(self.t * 2.5) % 2 == 0) else " "
        tell = "SWEATS!" if nerv >= 0.7 else ("CALM" if nerv < 0.25 else "TENSE")
        return (
            " ▄███████▄ ",
            f" │ {eye} │{sweat}",
            f" │ ──╤═{smoke}│ ",
            " ╱╲▓▓▓▓▓╱╲ ",
            f"  {tell:^7s}  ",
        )

    def render(self, use_color):
        w, h = self.w, self.h
        pal = self._pal
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_buf[r][c] = ch
                fg_buf[r][c] = fg
                if bg is not None:
                    bg_buf[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                r += sh_y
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
        revealed = (self.phase == "REVEAL")
        bid_face = self.cur_bid[1] if self.cur_bid else None
        p_true = self._bid_prob_for(0, self.cur_bid) if self.cur_bid else 1.0

        def fmt_die_tok(d, is_rev):
            is_wild = (d == 1 and not self.is_palifico)
            matched = (bid_face is not None) and (d == bid_face or (is_wild and bid_face != 1))
            tok = f"[{d}*]" if is_wild else f"[{d}]"
            if is_rev and matched:
                return tok, pal["pip_blk"], pal["die_match"]
            if is_wild:
                return tok, pal["gold"], pal["wild_bg"]
            return tok, pal["text"], pal["cup_bg"]

        # Row 0: Smuggler's Tavern Header
        rule_tag = "★ PALIFICO: 1s NOT WILD ★" if self.is_palifico else "✦ WILD ACES: 1s = ANY FACE ✦"
        put_str(0, 2, f"SMUGGLER'S TAVERN · ROUND #{self.round_num} · {self._total_dice()} DICE IN PLAY"[: stage_w - 32], pal["accent"], pal["bg2"])
        put_str(0, max(2, stage_w - len(rule_tag) - 2), rule_tag, pal["text"] if self.is_palifico else pal["gold"], pal["pal_bg"] if self.is_palifico else pal["wild_bg"], max_x=stage_w - 1)

        # Row 1: Action / Reveal Banner
        btxt = self.banner[: max(1, stage_w - 4)]
        put_str(1, max(1, mid - len(btxt) // 2), btxt, pal.get(self.banner_key, pal["gold"]), max_x=stage_w - 2)

        if h >= 26:
            # --- FULL-SCREEN SMUGGLER'S TAVERN DICE TABLE (160x40 / 240x56) ---
            # 1. Twin Rival Smuggler Portrait + Cup Cards across upper table (Rows 3..11)
            card_w = min(50, (stage_w - 8) // 2)
            for bi, cx0 in ((1, 3), (2, stage_w - card_w - 3)):
                active = (self.turn == bi and self.phase == "PLAY")
                b_fg = pal["gold"] if active else (pal["bad"] if (revealed and self.reveal_loser == bi) else pal["border"])
                fill = pal["cup_active"] if active else pal["cup_bg"]
                pips = "●" * self.dice_counts[bi] + "○" * (4 - self.dice_counts[bi])
                draw_box(3, cx0, card_w, 8, f"{self.names[bi]} · {self.roles[bi]} [{pips}]", b_fg, fill, pal["gold"] if active else pal["accent"])

                # 5-row Pirate/Smuggler Portrait on left of card
                port = self._rival_portrait(bi)
                for ri, pl in enumerate(port):
                    pcol = pal["bad"] if (self.bot_nervous[bi] >= 0.70 and ri == 4) else (pal["gold"] if ri == 0 else pal["text"])
                    put_str(4 + ri, cx0 + 2, pl, pcol, fill)

                # Right side of Rival Card: Cup Contents + Last Action + Bluff Rep!
                rx_i = cx0 + 15
                rw_i = max(12, card_w - 17)
                put_str(4, rx_i, f"ACTION: {self.last_actions[bi]}"[:rw_i], pal["gold"] if active else pal["accent2"], fill)
                # Cup Dice
                px = rx_i
                if self.dice_counts[bi] == 0:
                    put_str(6, px, "ELIMINATED", pal["bad"], fill)
                elif revealed:
                    for d in self.hands[bi]:
                        tok, fg_d, bg_d = fmt_die_tok(d, True)
                        put_str(6, px, tok, fg_d, bg_d)
                        px += len(tok) + 1
                else:
                    for _ in range(self.dice_counts[bi]):
                        put_str(6, px, "[?]", pal["muted"], pal["bg2"])
                        px += 4
                b_rep = int(round(100.0 * (self.bluff_seen[bi] + 0.5) / (self.calls_seen[bi] + 2.0)))
                put_str(8, rx_i, f"BLUFF REP: ~{b_rep}% · CUPS: {self.dice_counts[bi]}D"[:rw_i], pal["warn"] if b_rep >= 40 else pal["muted"], fill)
                put_str(9, rx_i, ("▸ THINKING..." if active else ("✕ LOST 1 DIE!" if revealed and self.reveal_loser == bi else "WATCHING TABLE"))[:rw_i], pal["gold"] if active else (pal["bad"] if revealed and self.reveal_loser == bi else pal["muted"]), fill)

            # 2. Center Pedestal: BID LADDER + CURRENT TABLE BID + BAYESIAN ODDS (Rows 12..19)
            ped_w = min(stage_w - 6, 94)
            ped_x = mid - ped_w // 2
            ped_h = 8
            p_bdr = pal["bad"] if self.is_palifico else pal["gold"]
            draw_box(12, ped_x, ped_w, ped_h, "CURRENT BID LADDER & BAYESIAN PROBABILITY", p_bdr, pal["bg2"], pal["gold"])

            # Row 13: Escalating Bid Ladder Trail!
            if self.bid_history:
                ladder = "  ▶  ".join(f"{self.names[a]}:{q}×[{f}]" for a, q, f in self.bid_history[-4:])
                put_str(13, ped_x + 2, f"LADDER: {ladder}"[: ped_w - 4], pal["muted"], pal["bg2"])
            else:
                put_str(13, ped_x + 2, "LADDER: [ NO BIDS YET — OPENING CALL ]"[: ped_w - 4], pal["accent2"], pal["bg2"])

            # Rows 15..18: Big Current Bid + Exact Binomial Gauge
            if self.cur_bid:
                cq, cf = self.cur_bid
                own_m = _count_matches(self.hands[0], cf, self.is_palifico)
                need = max(0, cq - own_m)
                hidden = self._total_dice() - len(self.hands[0])
                p_single = "1/6" if (self.is_palifico or cf == 1) else "1/3"
                p_col = pal["good"] if p_true >= 0.45 else (pal["warn"] if p_true >= 0.25 else pal["bad"])
                b_big = f"TABLE BID:  {cq} × [{cf}]   BY {self.names[self.last_bidder]}   │   YOU HOLD {own_m} -> NEED {need}/{hidden} HIDDEN (p={p_single})"
                put_str(15, ped_x + 2, b_big[: ped_w - 4], pal["gold"], pal["bg2"])

                bar_w = min(38, max(12, ped_w - 38))
                fill_n = int(round(p_true * bar_w))
                verdict = "SAFE CALL" if p_true >= 0.45 else ("RISKY RAISE" if p_true >= 0.25 else "SHOUT LIAR!")
                gl = f"P(BID TRUE): {p_true * 100:5.1f}% ["
                put_str(17, ped_x + 2, gl, p_col, pal["bg2"])
                put_str(17, ped_x + 2 + len(gl), ("█" * fill_n) + ("░" * (bar_w - fill_n)), p_col, pal["bg2"])
                put_str(17, ped_x + 2 + len(gl) + bar_w, f"]  {verdict}"[: max(0, ped_w - 4 - len(gl) - bar_w)], p_col, pal["bg2"])
                if revealed:
                    rev_s = f"★ REVEALED ON TABLE: {self.reveal_actual} × [{cf}]  ->  {self.names[self.reveal_loser]} LOSES 1 DIE! ★"
                    put_str(18, ped_x + 2, rev_s[: ped_w - 4], pal["good"] if self.reveal_loser != 0 else pal["bad"], pal["bg2"])
            else:
                put_str(15, ped_x + 2, f"{self.names[self.turn]} OPENS ROUND #{self.round_num} · {self._total_dice()} DICE UNDER CUPS"[: ped_w - 4], pal["accent2"], pal["bg2"])
                tip = "PALIFICO ACTIVE: 1s ARE NOT WILD THIS ROUND!" if self.is_palifico else "RULE: 1s ARE WILD! YOU CAN DROP TO HALF QUANTITY WHEN SWITCHING TO [1]."
                put_str(17, ped_x + 2, tip[: ped_w - 4], pal["bad"] if self.is_palifico else pal["warn"], pal["bg2"])

            # 3. Lower Table: YOUR LEATHER CUP WITH LARGE 5x10 3D PIPPED DICE + BID BUILDER!
            cup_top = max(21, h - 12)
            cup_w = min(50, max(44, len(self.hands[0]) * 11 + 5))
            draw_box(cup_top, 3, cup_w, 8, f"YOUR LEATHER CUP ({self.dice_counts[0]} DICE)", pal["accent2"] if self.turn == 0 else pal["border"], pal["cup_bg"], pal["accent2"])
            if self.hands[0]:
                for idx, d in enumerate(self.hands[0]):
                    dx = 5 + idx * 11
                    if dx + 10 >= 3 + cup_w:
                        break
                    is_wild = (d == 1 and not self.is_palifico)
                    matched = (bid_face is not None) and (d == bid_face or (is_wild and bid_face != 1))
                    d_bg = pal["die_match"] if (revealed and matched) else (pal["die_wild"] if is_wild else pal["die_ivory"])
                    pip_fg = pal["pip_red"] if d in (1, 4) else pal["pip_blk"]
                    edge_fg = pal["border"] if is_wild else pal["muted"]
                    for ri, line in enumerate(DIE_5x9[d]):
                        for ci, ch in enumerate(line):
                            if ch == " ":
                                if ci < 9:
                                    put(cup_top + 2 + ri, dx + ci, " ", pip_fg, d_bg, shake=True)
                            elif ch in ("▌", "▀"):
                                put(cup_top + 2 + ri, dx + ci, ch, pal["die_shade"], pal["cup_bg"], shake=True)
                            elif ch == "●":
                                put(cup_top + 2 + ri, dx + ci, ch, pip_fg, d_bg, shake=True)
                            else:
                                put(cup_top + 2 + ri, dx + ci, ch, edge_fg, d_bg, shake=True)
            else:
                put_str(cup_top + 4, 12, "CUP EMPTY — OUT OF DICE", pal["bad"], pal["cup_bg"])

            # Bid Builder Console right beside your dice cup!
            bx = 3 + cup_w + 2
            bw = max(28, stage_w - bx - 3)
            draw_box(cup_top, bx, bw, 8, "YOUR MOVE · BID BUILDER", pal["gold"] if self.turn == 0 else pal["border"], pal["cup_active"] if self.turn == 0 else pal["cup_bg"], pal["gold"])
            if self.phase == "PLAY" and self.turn == 0:
                tot = self._total_dice()
                ok = _is_legal_bid(self.prop_qty, self.prop_face, self.cur_bid, self.is_palifico, tot)
                p_prop = self._bid_prob_for(0, (self.prop_qty, self.prop_face)) * 100.0
                put_str(cup_top + 2, bx + 2, f"PROPOSE:  [↑/↓] {self.prop_qty:2d}  ×  [{self.prop_face}] [←/→ or 1-6]"[: bw - 4], pal["gold"] if ok else pal["bad"], pal["cup_active"])
                put_str(cup_top + 3, bx + 2, f"ESTIMATED ODDS P(TRUE) = {p_prop:5.1f}%  ({'LEGAL' if ok else 'TOO LOW!'})"[: bw - 4], pal["good"] if (ok and p_prop >= 40) else (pal["warn"] if ok else pal["bad"]), pal["cup_active"])
                put_str(cup_top + 5, bx + 2, "[Space / Enter]  SUBMIT BID TO TABLE"[: bw - 4], pal["accent2"], pal["cup_active"])
                put_str(cup_top + 6, bx + 2, ("[c / x / e]      SHOUT LIAR! (OPEN CUPS)" if self.cur_bid else "OPEN ROUND FIRST BEFORE CALLING LIAR")[: bw - 4], pal["bad"] if self.cur_bid else pal["muted"], pal["cup_active"])
            elif revealed:
                put_str(cup_top + 2, bx + 2, f"CUPS OPENED! ACTUAL: {self.reveal_actual} × [{bid_face}]"[: bw - 4], pal["gold"], pal["cup_bg"])
                put_str(cup_top + 4, bx + 2, f"LOSER: {self.names[self.reveal_loser]} (-1 DIE)"[: bw - 4], pal["bad"] if self.reveal_loser == 0 else pal["good"], pal["cup_bg"])
                put_str(cup_top + 6, bx + 2, "[Space / Enter]  CONTINUE TO NEXT ROUND"[: bw - 4], pal["accent2"], pal["cup_bg"])
            elif self.phase == "MATCH_END":
                put_str(cup_top + 2, bx + 2, ("★ YOU WON THE TAVERN POT! +500 CR ★" if self.dice_counts[0] > 0 else "✕ ALL YOUR DICE LOST (-200 CR)")[: bw - 4], pal["gold"] if self.dice_counts[0] > 0 else pal["bad"], pal["cup_bg"])
                put_str(cup_top + 5, bx + 2, "[Space / Enter]  DEAL A FRESH MATCH"[: bw - 4], pal["accent2"], pal["cup_bg"])
            else:
                put_str(cup_top + 3, bx + 2, f"{self.names[self.turn]} IS WEIGHING THE ODDS..."[: bw - 4], pal["accent"], pal["cup_bg"])
                put_str(cup_top + 5, bx + 2, "BAYESIAN BLUFF ENGINE ACTIVE"[: bw - 4], pal["muted"], pal["cup_bg"])

            # Bottom hint strip
            foot = "[↑/↓] QTY · [←/→ or 1-6] FACE · [Space/Enter] BID · [c/x/e] SHOUT LIAR! · [r] RESTART · [?] RULES"
            put_str(h - 1, max(2, mid - len(foot) // 2), foot[: stage_w - 4], pal["accent"], max_x=stage_w - 2)
        else:
            # --- COMPACT MODE (80x20 .. 109x25) ---
            bw = min(36, (stage_w - 6) // 2)
            for bi, c0 in ((1, 2), (2, stage_w - bw - 2)):
                active = (self.turn == bi and self.phase == "PLAY")
                draw_box(2, c0, bw, 4, f"{self.names[bi]} ({self.dice_counts[bi]}D)", pal["gold"] if active else pal["border"], pal["cup_active"] if active else pal["cup_bg"])
                px = c0 + 2
                if self.dice_counts[bi] == 0:
                    put_str(3, px, "OUT", pal["bad"], pal["cup_bg"])
                elif revealed:
                    for d in self.hands[bi]:
                        tok, fg_d, bg_d = fmt_die_tok(d, True)
                        put_str(3, px, tok, fg_d, bg_d)
                        px += len(tok) + 1
                else:
                    put_str(3, px, "[?] " * self.dice_counts[bi], pal["muted"], pal["cup_bg"])
                put_str(4, c0 + 2, self.last_actions[bi][: bw - 4], pal["accent2"], pal["cup_active"] if active else pal["cup_bg"])

            draw_box(7, 2, stage_w - 4, 4, "TABLE BID & ODDS", pal["gold"], pal["bg2"])
            if self.cur_bid:
                cq, cf = self.cur_bid
                put_str(8, 4, f"BID: {cq}×[{cf}] BY {self.names[self.last_bidder]} · P(TRUE)={p_true*100:.0f}%", pal["gold"], pal["bg2"])
                put_str(9, 4, f"YOU HAVE {_count_matches(self.hands[0], cf, self.is_palifico)} MATCH(ES) · {'PALIFICO!' if self.is_palifico else '1s ARE WILD'}", pal["accent2"], pal["bg2"])
            else:
                put_str(8, 4, f"{self.names[self.turn]} OPENS ROUND #{self.round_num} ({self._total_dice()} DICE)", pal["accent2"], pal["bg2"])

            # Your 5x3 dice on rows 12..14
            put_str(12, 2, f"YOUR CUP ({self.dice_counts[0]}):", pal["accent2"])
            for idx, d in enumerate(self.hands[0]):
                dx = 2 + idx * 6
                is_wild = (d == 1 and not self.is_palifico)
                d_bg = pal["die_wild"] if is_wild else pal["die_ivory"]
                for ri in range(3):
                    put_str(13 + ri, dx, DIE_5x3[d][ri], pal["pip_red"] if d in (1, 4) else pal["pip_blk"], d_bg)

            bx = 28
            if self.phase == "PLAY" and self.turn == 0:
                p_prop = self._bid_prob_for(0, (self.prop_qty, self.prop_face)) * 100.0
                put_str(13, bx, f"BID: {self.prop_qty}×[{self.prop_face}] (P={p_prop:.0f}%)", pal["gold"])
                put_str(14, bx, "[Space] BID · [c] LIAR!", pal["accent2"])
            else:
                put_str(13, bx, f"TURN: {self.names[self.turn]}", pal["accent"])

            for li, (ltxt, lkey) in enumerate(self.log_lines[-2:]):
                if 17 + li < h - 1:
                    put_str(17 + li, 2, f"› {ltxt}"[: stage_w - 4], pal.get(lkey, pal["muted"]))
            put_str(h - 1, 2, "[↑/↓]QTY [←/→/1-6]FACE [Space]BID [c]LIAR [?]HELP"[: stage_w - 4], pal["accent"])

        # --- RIGHT COMMAND HUD & PERSISTENT TAVERN EVENT LOG (wide >= 110) ---
        if wide:
            hx = stage_w + 2
            hw = w - hx - 1
            put_str(0, hx, "TAVERN LEDGER"[:hw], pal["gold"], pal["bg2"])
            put_str(1, hx, f"ROUND #{self.round_num} · {'PALIFICO' if self.is_palifico else '1s WILD'}"[:hw], pal["bad"] if self.is_palifico else pal["accent"], pal["panel"])

            if self.delta_t > 0:
                put_str(3, hx, f"★ {self.delta_text}"[:hw].ljust(hw), pal.get(self.delta_key, pal["gold"]), pal["cup_active"])
            else:
                put_str(3, hx, f"ACTIVE: {self.names[self.turn]}"[:hw], pal["accent2"] if self.turn == 0 else pal["gold"], pal["panel"])

            put_str(5, hx, f"BANKROLL   {self.bankroll:>7d} CR"[:hw], pal["gold"], pal["panel"])
            put_str(6, hx, f"BEST PEAK  {self.best:>7d} CR"[:hw], pal["text"], pal["panel"])
            put_str(7, hx, f"MATCH WINS {self.match_wins:>7d}"[:hw], pal["good"], pal["panel"])
            put_str(8, hx, f"TABLE DICE {self._total_dice():>5d} / 12"[:hw], pal["accent2"], pal["panel"])

            # Table Roster & Bluff Reputation
            put_str(10, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(11, hx, "TABLE CUPS & BLUFF REP"[:hw], pal["accent"], pal["panel"])
            for i in range(3):
                pips = "●" * self.dice_counts[i] + "○" * (4 - self.dice_counts[i])
                brep = int(round(100.0 * (self.bluff_seen[i] + 0.5) / (self.calls_seen[i] + 2.0)))
                col_p = pal["accent2"] if i == 0 else (pal["warn"] if i == 1 else pal["good"])
                if self.dice_counts[i] == 0:
                    col_p = pal["muted"]
                put_str(12 + i, hx, f"{'▸' if self.turn == i else ' '}{self.names[i]:<4s} [{pips}] BLF~{brep:2d}%"[:hw], col_p, pal["panel"])

            # Rules Quick Badge
            put_str(16, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(17, hx, "RAISE RULES"[:hw], pal["gold"], pal["panel"])
            put_str(18, hx, "· Higher Qty OR higher Face"[:hw], pal["muted"], pal["panel"])
            put_str(19, hx, "· Switch to [1]: half Qty"[:hw], pal["muted"], pal["panel"])
            put_str(20, hx, "· Leave [1]: 2x Qty + 1"[:hw], pal["muted"], pal["panel"])

            # Persistent Event Log (8 lines!)
            log_r = min(h - 11, 22)
            if log_r + 3 < h:
                put_str(log_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(log_r + 1, hx, "TAVERN EVENT LOG"[:hw], pal["accent"], pal["panel"])
                max_ev = min(8, h - log_r - 3)
                for i, (ltxt, lkey) in enumerate(self.log_lines[-max_ev:]):
                    put_str(log_r + 2 + i, hx, f"› {ltxt}"[:hw], pal.get(lkey, pal["text"]), pal["panel"])

        # Particles
        for px, py, _, _, ch, ttl, mttl, c0, c1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _mix(c0, c1, 1.0 - ttl / max(0.01, mttl)))

        # Centered Help & Symbol Legend Overlay
        if self.show_help:
            ow = min(w - 4, 70)
            oh = min(h - 2, 18)
            ox = (w - ow) // 2
            oy = (h - oh) // 2
            draw_box(oy, ox, ow, oh, "LIAR'S DICE · SMUGGLER'S PERUDO RULES", pal["gold"], pal["panel"], pal["gold"])
            lines = [
                ("GOAL: Be the last smuggler with dice left under your cup (+500 CR)!", pal["text"]),
                ("CORE RULES:", pal["accent"]),
                ("  · Everyone hides 4 dice. Bid how many of a face exist across ALL cups.", pal["text"]),
                ("  · Each bid must raise Quantity or raise Face at the same Quantity.", pal["text"]),
                ("  · WILD ACES: [1*] counts as ANY face! Switch to [1] at half Qty.", pal["gold"]),
                ("  · PALIFICO: When a player first drops to 1 die, 1s are NOT wild!", pal["bad"]),
                ("  · CALLING LIAR!: All cups open! If actual < bid, bidder loses 1 die;", pal["good"]),
                ("    otherwise the caller loses 1 die!", pal["warn"]),
                ("WATCH RIVAL TELLS:", pal["accent"]),
                ("  VEX (Aggro) bluffs often; KAI (Shark) calculates carefully.", pal["accent2"]),
                ("CONTROLS:", pal["accent"]),
                ("  [↑/↓] Adjust Quantity      [←/→] or [1-6] Pick Die Face", pal["text"]),
                ("  [Space/Enter] Submit Bid   [c/x/e] SHOUT LIAR!", pal["text"]),
                ("  [r] Instant New Match      [?] Close Guide", pal["text"]),
                ("Press [?], [Esc], or [Space] to return to the tavern table.", pal["gold"]),
            ]
            for i, (txt, col) in enumerate(lines):
                if oy + 1 + i < oy + oh - 1:
                    put_str(oy + 1 + i, ox + 2, txt[: ow - 4], col, pal["panel"])

        return self._encode_rows(ch_buf, fg_buf, bg_buf, use_color)
