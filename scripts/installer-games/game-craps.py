import hashlib
import hmac
import math
import random
import secrets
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


# Compact 5x3 width-1 safe rounded pip dice
DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

# Lush 9x5 multi-row dot-pip casino dice for tall windows
DIE_9x5 = {
    1: ("┌───────┐", "│       │", "│   ●   │", "│       │", "└───────┘"),
    2: ("┌───────┐", "│ ●     │", "│       │", "│     ● │", "└───────┘"),
    3: ("┌───────┐", "│ ●     │", "│   ●   │", "│     ● │", "└───────┘"),
    4: ("┌───────┐", "│ ●   ● │", "│       │", "│ ●   ● │", "└───────┘"),
    5: ("┌───────┐", "│ ●   ● │", "│   ●   │", "│ ●   ● │", "└───────┘"),
    6: ("┌───────┐", "│ ●   ● │", "│ ●   ● │", "│ ●   ● │", "└───────┘"),
}

POINTS = (4, 5, 6, 8, 9, 10)
BETS = (
    ("PASS", "PASS LINE", "PASS", 1.41),
    ("DONT", "DON'T PASS", "DON'T", 1.36),
    ("FIELD", "FIELD 1-ROLL", "FIELD", 2.78),
    ("PLACE68", "PLACE 6/8", "PL 6/8", 1.52),
)
# Multiples of 60 so 2:1, 3:2, 6:5, 1:2, 2:3, 5:6, 7:6 all pay exact integers!
BET_SIZES = (60, 120, 240, 300)

# Vegas 3x-4x-5x Free Odds limits & exact 0.00% House Edge payout ratios
ODDS_INFO = {
    4: (3, "2:1", "1:2"),
    5: (4, "3:2", "2:3"),
    6: (5, "6:5", "5:6"),
    8: (5, "6:5", "5:6"),
    9: (4, "3:2", "2:3"),
    10: (3, "2:1", "1:2"),
}


class Game:
    TITLE = "CASINO CRAPS"
    CONTROLS = "[←/→] Ставка · [↑] Free Odds · [↓] Фишки · [Space] Бросок"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.nonce = 0

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.bet_idx = 0
        self.size_idx = 1  # 120 CR

        # Craps Table State Machine: COME_OUT (puck OFF) <-> POINT_ON (puck ON)
        self.phase = "COME_OUT"
        self.point = None
        self.line_type = None   # "PASS" | "DONT" | None
        self.line_bet = 0
        self.free_odds = 0      # 0.00% House Edge Free Odds!

        self.d1 = 4
        self.d2 = 3
        self.disp_d1 = 4
        self.disp_d2 = 3
        self.rolling = False
        self.roll_t = 0.0
        self.roll_dur = 0.65

        self.history = [7, 6, 8, 11, 4, 9, 5, 10]
        self.banner = "COME-OUT ROLL (PUCK OFF) · [Space] ROLL"
        self.banner_rgb = (255, 226, 110)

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
        self.auto_cd = 0.70
        self.particles = []

    def _pf_roll(self):
        self.nonce += 1
        dice = []
        limit = (1 << 32) - ((1 << 32) % 6)
        for idx in range(2):
            cur = 0
            while True:
                msg = f"craps:{self.nonce}:{idx}:{cur}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:4], "big")
                if v < limit:
                    dice.append((v % 6) + 1)
                    break
                cur += 1
        return dice[0], dice[1]

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.52)
            self.particles.append([
                x + random.uniform(-1.8, 1.8),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.score = 1000.0
            self.phase = "COME_OUT"
            self.point = None
            self.line_type = None
            self.line_bet = 0
            self.free_odds = 0
            self.rolling = False
            self.banner = "COME-OUT ROLL · [←/→] BET · [Space] ROLL"
            self.banner_rgb = (115, 245, 255)

    def _max_free_odds(self):
        if self.phase != "POINT_ON" or not self.line_bet or self.point not in ODDS_INFO:
            return 0
        return self.line_bet * ODDS_INFO[self.point][0]

    def _effective_he(self):
        bid, _, _, base_he = BETS[self.bet_idx]
        if self.line_type in ("PASS", "DONT") and self.line_bet > 0:
            base = 1.41 if self.line_type == "PASS" else 1.36
            if self.free_odds > 0:
                return base * self.line_bet / float(self.line_bet + self.free_odds)
            return base
        return base_he

    def _add_free_odds(self, from_user=False):
        if self.phase != "POINT_ON" or not self.line_bet:
            self.banner = "SET A POINT ON PASS/DON'T TO ADD 0.00% ODDS!"
            self.banner_rgb = (255, 210, 95)
            if from_user:
                self.sfx.play("select")
            return
        max_o = self._max_free_odds()
        if self.free_odds >= max_o:
            self.banner = f"MAX {ODDS_INFO[self.point][0]}x FREE ODDS ACTIVE (0.00% HE)!"
            self.banner_rgb = (115, 250, 175)
            if from_user:
                self.sfx.play("select")
            return
        add_amt = min(self.line_bet, max_o - self.free_odds, self.bankroll)
        if add_amt < 60:
            self.banner = "LOW BANKROLL FOR MORE ODDS!"
            self.banner_rgb = (255, 120, 110)
            return
        self.bankroll -= add_amt
        self.free_odds += add_amt
        ratio = ODDS_INFO[self.point][1] if self.line_type == "PASS" else ODDS_INFO[self.point][2]
        self.banner = f"FREE ODDS +{add_amt} ({ratio} · 0.00% HE!)"
        self.banner_rgb = (100, 255, 195)
        self.border_flash = 0.20
        self.border_flash_col = 51
        if from_user or not self.auto_mode:
            self.sfx.play("boost")

    def _start_roll(self, from_user=False):
        if self.rolling:
            return
        if self.bankroll < BET_SIZES[0] and self.line_bet == 0:
            self.bankroll = 1000
        bid = BETS[self.bet_idx][0]

        if self.line_bet == 0 and bid in ("PASS", "DONT"):
            wager = min(self.bankroll, BET_SIZES[self.size_idx])
            wager = (wager // 60) * 60
            if wager < 60:
                self.bankroll = 1000
                wager = BET_SIZES[self.size_idx]
            self.bankroll -= wager
            self.line_type = bid
            self.line_bet = wager
            self.free_odds = 0

        self.d1, self.d2 = self._pf_roll()
        self.rolling = True
        self.roll_t = 0.0
        self.roll_dur = 0.62 if from_user else 0.50
        if from_user or not self.auto_mode:
            self.sfx.play("jump")

    def _resolve_roll(self):
        self.rolling = False
        self.disp_d1, self.disp_d2 = self.d1, self.d2
        total = self.d1 + self.d2
        self.history.insert(0, total)
        if len(self.history) > 14:
            self.history.pop()

        bid = BETS[self.bet_idx][0]
        net_msg = ""
        won_flag = False
        lost_flag = False

        if self.line_bet == 0 and bid in ("FIELD", "PLACE68"):
            wager = min(self.bankroll, BET_SIZES[self.size_idx])
            wager = (wager // 60) * 60
            if wager >= 60:
                if bid == "FIELD":
                    self.bankroll -= wager
                    if total == 2:
                        self.bankroll += wager * 3
                        net_msg = f"SNAKE EYES 2! FIELD 2:1 (+{wager * 2})"
                        won_flag = True
                    elif total == 12:
                        self.bankroll += wager * 4
                        net_msg = f"MIDNIGHT 12! FIELD 3:1 (+{wager * 3})"
                        won_flag = True
                    elif total in (3, 4, 9, 10, 11):
                        self.bankroll += wager * 2
                        net_msg = f"ROLLED {total}! FIELD WIN (+{wager})"
                        won_flag = True
                    else:
                        net_msg = f"ROLLED {total} · FIELD LOST (-{wager})"
                        lost_flag = True
                elif bid == "PLACE68":
                    if total in (6, 8):
                        profit = (wager * 7) // 6
                        self.bankroll += profit
                        net_msg = f"HIT {total}! PLACE 6/8 7:6 (+{profit})"
                        won_flag = True
                    elif total == 7:
                        self.bankroll -= wager
                        net_msg = f"SEVEN OUT! PLACE 6/8 LOST (-{wager})"
                        lost_flag = True
                    else:
                        net_msg = f"ROLLED {total} · PLACE 6/8 STAYS LIVE"

        if self.phase == "COME_OUT":
            if total in (7, 11):
                if self.line_type == "PASS":
                    win = self.line_bet
                    self.bankroll += self.line_bet + win
                    net_msg = f"NATURAL {total}! PASS WINS +{win} CR!"
                    won_flag = True
                    self.line_bet = 0
                    self.line_type = None
                elif self.line_type == "DONT":
                    net_msg = f"NATURAL {total}! DON'T PASS LOSES -{self.line_bet}"
                    lost_flag = True
                    self.line_bet = 0
                    self.line_type = None
                elif not net_msg:
                    net_msg = f"NATURAL {total} ON COME-OUT!"
            elif total in (2, 3, 12):
                if self.line_type == "PASS":
                    net_msg = f"CRAPS {total}! PASS LINE LOSES -{self.line_bet}"
                    lost_flag = True
                    self.line_bet = 0
                    self.line_type = None
                elif self.line_type == "DONT":
                    if total == 12:
                        self.bankroll += self.line_bet
                        net_msg = "CRAPS 12! BAR 12 PUSH (RETURNED)"
                    else:
                        win = self.line_bet
                        self.bankroll += self.line_bet + win
                        net_msg = f"CRAPS {total}! DON'T PASS WINS +{win}!"
                        won_flag = True
                    self.line_bet = 0
                    self.line_type = None
                elif not net_msg:
                    net_msg = f"CRAPS {total} ON COME-OUT!"
            else:
                self.phase = "POINT_ON"
                self.point = total
                ratio = ODDS_INFO[total][1] if self.line_type != "DONT" else ODDS_INFO[total][2]
                if not net_msg:
                    net_msg = f"POINT IS {total}! [↑] ADD 0% ODDS ({ratio})"
        else:
            pt = self.point
            if total == pt:
                if self.line_type == "PASS":
                    line_win = self.line_bet
                    odds_win = 0
                    if self.free_odds > 0:
                        if pt in (4, 10):
                            odds_win = self.free_odds * 2
                        elif pt in (5, 9):
                            odds_win = (self.free_odds * 3) // 2
                        else:
                            odds_win = (self.free_odds * 6) // 5
                    self.bankroll += self.line_bet + line_win + self.free_odds + odds_win
                    net_msg = f"POINT {pt} HIT! +{line_win} LINE +{odds_win} ODDS!"
                    won_flag = True
                elif self.line_type == "DONT":
                    loss = self.line_bet + self.free_odds
                    net_msg = f"POINT {pt} HIT! DON'T LOSES -{loss}"
                    lost_flag = True
                elif not net_msg:
                    net_msg = f"POINT {pt} MADE! PUCK OFF"
                self.phase = "COME_OUT"
                self.point = None
                self.line_bet = 0
                self.line_type = None
                self.free_odds = 0
            elif total == 7:
                if self.line_type == "DONT":
                    line_win = self.line_bet
                    odds_win = 0
                    if self.free_odds > 0:
                        if pt in (4, 10):
                            odds_win = self.free_odds // 2
                        elif pt in (5, 9):
                            odds_win = (self.free_odds * 2) // 3
                        else:
                            odds_win = (self.free_odds * 5) // 6
                    self.bankroll += self.line_bet + line_win + self.free_odds + odds_win
                    net_msg = f"SEVEN OUT! DON'T WINS +{line_win} +{odds_win} ODDS!"
                    won_flag = True
                elif self.line_type == "PASS":
                    loss = self.line_bet + self.free_odds
                    net_msg = f"SEVEN OUT! PASS LOSES -{loss} CR"
                    lost_flag = True
                elif not net_msg:
                    net_msg = "SEVEN OUT! PUCK BACK TO OFF"
                self.phase = "COME_OUT"
                self.point = None
                self.line_bet = 0
                self.line_type = None
                self.free_odds = 0
            else:
                if not net_msg:
                    hard = " HARD!" if self.d1 == self.d2 else ""
                    net_msg = f"ROLLED {total}{hard} · POINT STAYS {pt}"

        self.best = max(self.best, int(self.bankroll))
        self.score = float(self.bankroll)
        self.banner = net_msg

        sy = 3.0 if self.h < 12 else self.h * 0.50
        if won_flag:
            self.banner_rgb = (110, 255, 160)
            self.border_flash = 0.34
            self.border_flash_col = 82
            self.shake_t = 0.16
            self.shake_mag = 1.0
            self._sparks(14.0, sy, 20, (255, 240, 115), (45, 220, 130))
            if not self.auto_mode:
                self.sfx.play("win" if self.free_odds > 0 else "coin")
        elif lost_flag:
            self.banner_rgb = (255, 95, 110)
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.shake_t = 0.20
            self.shake_mag = 1.2
            self.crash_timer = 0.26
            self._sparks(14.0, sy, 12, (255, 105, 95), (145, 20, 35))
            if not self.auto_mode:
                self.sfx.play("crash")
        else:
            self.banner_rgb = (255, 226, 110)
            if not self.auto_mode:
                self.sfx.play("deflect")

    def on_key(self, action):
        self._take_control()
        if self.rolling:
            return
        if action == "left":
            if self.line_type == "PASS" and self.phase == "POINT_ON":
                self.banner = "PASS LINE IS A CONTRACT BET UNTIL 7 OR POINT!"
                self.banner_rgb = (255, 200, 95)
            else:
                self.bet_idx = (self.bet_idx - 1) % len(BETS)
            self.sfx.play("select")
        elif action == "right":
            if self.line_type == "PASS" and self.phase == "POINT_ON":
                self.banner = "PASS LINE IS A CONTRACT BET UNTIL 7 OR POINT!"
                self.banner_rgb = (255, 200, 95)
            else:
                self.bet_idx = (self.bet_idx + 1) % len(BETS)
            self.sfx.play("select")
        elif action == "jump":
            self._add_free_odds(from_user=True)
        elif action == "down":
            self.size_idx = (self.size_idx + 1) % len(BET_SIZES)
            self.sfx.play("select")
        elif action == "action":
            self._start_roll(from_user=True)
        elif action == "slow":
            if self.free_odds > 0:
                self.bankroll += self.free_odds
                self.banner = f"TOOK DOWN +{self.free_odds} FREE ODDS"
                self.banner_rgb = (130, 225, 255)
                self.free_odds = 0
                self.sfx.play("select")
            elif self.line_type == "DONT" and self.line_bet > 0:
                self.bankroll += self.line_bet
                self.banner = f"TOOK DOWN DON'T PASS (+{self.line_bet})"
                self.banner_rgb = (130, 225, 255)
                self.line_bet = 0
                self.line_type = None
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

        if self.rolling:
            self.roll_t += dt
            if int(self.roll_t * 22) != int((self.roll_t - dt) * 22):
                self.disp_d1 = random.randint(1, 6)
                self.disp_d2 = random.randint(1, 6)
            if self.roll_t >= self.roll_dur:
                self._resolve_roll()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                if self.phase == "POINT_ON" and self.line_bet > 0 and self.free_odds == 0:
                    self._add_free_odds(from_user=False)
                    self.auto_cd = 0.65
                else:
                    if self.phase == "COME_OUT":
                        self.bet_idx = random.choice((0, 0, 1))
                    self._start_roll(from_user=False)
                    self.auto_cd = 1.05

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[10, 15, 16] if r == 0 else [6, 28 + (r == 1) * 4, 18] for _ in range(w)] for r in range(h)]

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

        eff_he = self._effective_he()

        # Row 0: HUD
        puck_s = f"PUCK:ON[{self.point}]" if self.phase == "POINT_ON" else "PUCK:OFF"
        left_h = f"{puck_s} · NET HE {eff_he:.2f}%" if not self.auto_mode else f"AUTO · {puck_s} · HE {eff_he:.2f}%"
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = f"{puck_s} HE {eff_he:.2f}%"
        put_str(0, 1, left_h, (105, 245, 210) if self.phase == "POINT_ON" else (255, 215, 95), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 238, 125), shake=False)

        if h < 12:
            # --- COMPACT MODE (7..11 rows) ---
            add_glow(3, 9, (220, 65, 65) if self.rolling else (65, 225, 140), 2, 10, 0.28)
            puck_lbl = "[OFF]" if self.phase == "COME_OUT" else "[ON] "
            put_str(1, 2, puck_lbl, (230, 230, 235) if self.phase == "COME_OUT" else (18, 22, 26),
                    bg=(32, 34, 42) if self.phase == "COME_OUT" else (245, 245, 250), shake=False)
            bx = 9
            box_gap = 1 if w < 64 else 2
            for pt in POINTS:
                lbl = {4: " 4 ", 5: " 5 ", 6: "SIX", 8: " 8 ", 9: "NIN", 10: "10 "}[pt]
                is_pt = (self.point == pt)
                tok = f"●{lbl}●" if is_pt else f"[{lbl}]"
                put_str(1, bx, tok, (15, 20, 22) if is_pt else (165, 215, 180),
                        bg=(255, 228, 90) if is_pt else (12, 46, 28), shake=False)
                bx += len(tok) + box_gap

            j1 = int(round(math.sin(self.t * 36.0) * 1.2)) if self.rolling else 0
            j2 = int(round(math.cos(self.t * 40.0) * 1.2)) if self.rolling else 0
            die_bg = (190, 28, 42) if use_color else None
            for ri in range(3):
                for i, ch in enumerate(DIE_5x3[self.disp_d1][ri]):
                    put(2 + ri, 3 + j1 + i, ch, (255, 250, 238) if ch == "●" else (255, 195, 195), bg=die_bg)
                for i, ch in enumerate(DIE_5x3[self.disp_d2][ri]):
                    put(2 + ri, 10 + j2 + i, ch, (255, 250, 238) if ch == "●" else (255, 195, 195), bg=die_bg)

            rx = 18
            avail = max(10, w - rx - 1)
            tot = self.disp_d1 + self.disp_d2
            put_str(2, rx, f"SUM [{self.disp_d1}+{self.disp_d2}={tot:2d}]  {self.banner}"[:avail], self.banner_rgb, shake=False)
            if self.line_bet > 0:
                pt_ratio = f" ({ODDS_INFO[self.point][1 if self.line_type == 'PASS' else 2]})" if self.point in ODDS_INFO else ""
                put_str(3, rx, f"{self.line_type}: {self.line_bet} + FREE ODDS: {self.free_odds}{pt_ratio}"[:avail],
                        (115, 250, 210) if self.free_odds > 0 else (235, 240, 225), shake=False)
            else:
                put_str(3, rx, f"STAGED: {BETS[self.bet_idx][1]} · {BET_SIZES[self.size_idx]} CR"[:avail], (210, 235, 215), shake=False)
            if self.phase == "POINT_ON" and self.line_bet > 0:
                r4 = f"0% ODDS -> NET HE {eff_he:.2f}% ([↑]+ODDS)"
            else:
                r4 = f"BASE HE {BETS[self.bet_idx][3]:.2f}% · ODDS 2:1 3:2 6:5"
            put_str(4, rx, r4[:avail], (255, 222, 115), shake=False)
            tab_r, ctrl_r = 5, 6
        else:
            # --- LUSH TALL VEGAS CRAPS TABLE (12..22 rows, width 56..112) ---
            # Row 1: Action / Callout Banner
            btxt = self.banner[: max(1, w - 2)]
            put_str(1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

            # Rows 2..4: Full Craps Point Boxes Apron (OFF puck + 4, 5, SIX, 8, NIN, 10 with True Odds labels!)
            pt_w = 8 if w >= 68 else 7
            apron_w = 7 + 6 * pt_w + 1
            apron_c = max(1, (w - apron_w) // 2)
            # Puck box (OFF when COME_OUT)
            off_hi = (self.phase == "COME_OUT")
            put_str(2, apron_c, "┌─────┐", (220, 225, 230) if off_hi else (95, 135, 108), shake=False)
            put_str(3, apron_c, "│ OFF │" if off_hi else "│  ·  │",
                    (255, 255, 255) if off_hi else (95, 135, 108),
                    bg=(36, 38, 48) if off_hi else (10, 36, 22), shake=False)
            put_str(4, apron_c, "└─────┘", (220, 225, 230) if off_hi else (95, 135, 108), shake=False)

            for i, pt in enumerate(POINTS):
                pc = apron_c + 7 + i * pt_w
                is_pt = (self.point == pt)
                lbl = {4: "4", 5: "5", 6: "SIX", 8: "8", 9: "NIN", 10: "10"}[pt]
                ratio = ODDS_INFO[pt][1 if self.line_type != "DONT" else 2]
                bcol = (255, 232, 85) if is_pt else (125, 185, 145)
                fill = (42, 88, 48) if is_pt else (10, 40, 24)
                top_lbl = "● ON ●" if is_pt else f" {ratio} "
                put_str(2, pc, "┌" + top_lbl.center(pt_w - 2, "─") + "┐", (255, 245, 120) if is_pt else bcol, shake=False)
                put_str(3, pc, "│" + lbl.center(pt_w - 2) + "│", (255, 248, 125) if is_pt else (225, 242, 230), bg=fill, shake=False)
                put_str(4, pc, "└" + ("─" * (pt_w - 2)) + "┘", bcol, shake=False)
                if is_pt:
                    add_glow(3, pc + pt_w // 2, (255, 228, 85), 2, 7, 0.38)

            # Center Section: Large 9x5 Multi-Row Dot-Pip Dice (left) + Felt Bet Layout (right)
            dice_r = 5 if h < 15 else 6
            use_big = (w >= 62 and h >= 13)
            dw = 9 if use_big else 5
            dh = 5 if use_big else 3
            d_art = DIE_9x5 if use_big else DIE_5x3
            j1 = int(round(math.sin(self.t * 36.0) * 1.4)) if self.rolling else 0
            j2 = int(round(math.cos(self.t * 40.0) * 1.4)) if self.rolling else 0
            d1_c = 3 + j1
            d2_c = d1_c + dw + 2 + j2 - j1
            add_glow(dice_r + dh // 2, d1_c + dw, (235, 55, 65) if self.rolling else (65, 225, 135), 3, 14, 0.30)

            die_bg = (195, 28, 44) if use_color else None
            for ri in range(dh):
                for ci, ch in enumerate(d_art[self.disp_d1][ri]):
                    put(dice_r + ri, d1_c + ci, ch, (255, 252, 240) if ch == "●" else (255, 185, 185), bg=die_bg)
                for ci, ch in enumerate(d_art[self.disp_d2][ri]):
                    put(dice_r + ri, d2_c + ci, ch, (255, 252, 240) if ch == "●" else (255, 185, 185), bg=die_bg)

            tot = self.disp_d1 + self.disp_d2
            sum_s = f"[ {self.disp_d1} + {self.disp_d2} = {tot:2d} ]"
            if dice_r + dh < h - 2:
                put_str(dice_r + dh, d1_c + max(0, (dw * 2 + 2 - len(sum_s)) // 2), sum_s, (255, 238, 115), shake=False)

            # Right Panel: Felt Bet Zones + Live Free Odds & House Edge Matrix
            rc0 = d1_c + dw * 2 + 5
            rw = max(24, w - rc0 - 2)
            box_h = min(6, max(5, h - dice_r - 3))
            if rc0 + rw <= w:
                draw_box(dice_r, rc0, rw, box_h, "TABLE ACTION & 0.00% FREE ODDS", (255, 215, 88), (10, 38, 24))
                if self.line_bet > 0:
                    ratio = ODDS_INFO[self.point][1 if self.line_type == "PASS" else 2] if self.point in ODDS_INFO else "1:1"
                    l1 = f"ACTIVE: {self.line_type} [{self.line_bet} CR] + ODDS [{self.free_odds} CR @ {ratio}]"
                    l2 = f"ODDS HOUSE EDGE: 0.00%  ->  BLENDED NET HE: {eff_he:.2f}%"
                else:
                    l1 = f"STAGED: {BETS[self.bet_idx][1]} [{BET_SIZES[self.size_idx]} CR]"
                    l2 = f"BASE HOUSE EDGE: {BETS[self.bet_idx][3]:.2f}%  (FREE ODDS = 0.00% HE)"
                put_str(dice_r + 1, rc0 + 2, l1[: rw - 4], (115, 250, 215) if self.free_odds > 0 else (255, 240, 125), bg=(10, 38, 24), shake=False)
                put_str(dice_r + 2, rc0 + 2, l2[: rw - 4], (230, 245, 225), bg=(10, 38, 24), shake=False)
                if box_h >= 5:
                    l3 = "ODDS: 4/10=2:1 · 5/9=3:2 · 6/8=6:5 (3-4-5x)"
                    put_str(dice_r + 3, rc0 + 2, l3[: rw - 4], (175, 215, 185), bg=(10, 38, 24), shake=False)
                if box_h >= 6:
                    l4 = "FIELD: 2(2:1) 12(3:1) 3,4,9,10,11(1:1) · PL6/8"
                    put_str(dice_r + 4, rc0 + 2, l4[: rw - 4], (160, 200, 175), bg=(10, 38, 24), shake=False)

            # Visual Blended House Edge Meter (when h >= 15)
            he_r = dice_r + box_h + 1
            if he_r < h - 2:
                bar_w = min(28, max(10, w - 42))
                he_frac = min(1.0, eff_he / 3.0)
                filled = int(round(he_frac * bar_w))
                m_col = (95, 250, 165) if eff_he < 0.7 else ((255, 220, 85) if eff_he < 1.6 else (255, 110, 110))
                pre = f"LIVE TABLE EDGE {eff_he:4.2f}% ["
                mx = max(2, (w - (len(pre) + bar_w + 18)) // 2)
                put_str(he_r, mx, pre, m_col, shake=False)
                for bi in range(bar_w):
                    put(he_r, mx + len(pre) + bi, "█" if bi < filled else "░", m_col if bi < filled else (45, 78, 56), shake=False)
                put_str(he_r, mx + len(pre) + bar_w, "] (LOWER=BETTER!)", (185, 220, 195), shake=False)

            # Visual Craps Felt Layout Lanes (when tall window h >= 18)
            felt_r = he_r + 2
            if felt_r + 2 < h - 2:
                fw = min(w - 6, 92)
                fc = (w - fw) // 2
                draw_box(felt_r, fc, fw, 3, "CRAPS TABLE FELT LANES", (135, 195, 155), (8, 34, 22))
                p_chip = f"[{self.line_bet}+{self.free_odds}]" if (self.line_type == "PASS" and self.line_bet) else "[ ]"
                d_chip = f"[{self.line_bet}+{self.free_odds}]" if (self.line_type == "DONT" and self.line_bet) else "[ ]"
                lanes = f"PASS LINE {p_chip}  │  DON'T PASS BAR 12 {d_chip}  │  FIELD 2·3·4·9·10·11·12  │  PLACE 6/8"
                put_str(felt_r + 1, fc + max(2, (fw - len(lanes)) // 2), lanes[: fw - 4], (235, 245, 225), bg=(8, 34, 22), shake=False)

            tab_r, ctrl_r = h - 2, h - 1

        # Bet Selector Bar
        parts = []
        for idx, (bid, bname, bshort, bhe) in enumerate(BETS):
            lbl = bshort if w < 64 else f"{bname} ({bhe:.2f}%)"
            parts.append((f"[{lbl}]" if idx == self.bet_idx else lbl, idx == self.bet_idx))
        tot_l = sum(len(t) for t, _ in parts) + len(parts) - 1
        if tot_l > w - 2:
            parts = [(f"[{b[2]}]" if i == self.bet_idx else b[2], i == self.bet_idx) for i, b in enumerate(BETS)]
            tot_l = sum(len(t) for t, _ in parts) + len(parts) - 1
        cx = max(1, (w - tot_l) // 2)
        for idx, (tok, sel) in enumerate(parts):
            put_str(tab_r, cx, tok, (15, 20, 20) if sel else (165, 208, 182), bg=(255, 218, 82) if sel else None, shake=False)
            cx += len(tok) + 1

        # Controls Row
        sz = BET_SIZES[self.size_idx]
        c_txt = f"CHIP: {sz} CR [↓] · [↑] ADD 0% ODDS · [c] TAKE DOWN · [Space] ROLL"
        if len(c_txt) > w - 2:
            c_txt = f"CHIP:{sz} [↓] · [↑]0%ODDS · [Space]ROLL"
        put_str(ctrl_r, max(1, (w - len(c_txt)) // 2), c_txt[: w - 2], (185, 228, 202), shake=False)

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

        # Bottom Rail (Row h): Recent rolls
        if not use_color:
            s = "ROLLS: " + " ".join(f"[{n}]" for n in self.history)
            rows.append(s[:w].ljust(w))
            return rows

        bar = [("─", (48, 86, 62), (8, 18, 13)) for _ in range(w)]
        pos = 1
        for ch in " ROLLS: ":
            if pos < w:
                bar[pos] = (ch, (175, 215, 190), (8, 18, 13))
                pos += 1
        for n in self.history:
            tok = f" {n} " if n < 10 else f"{n:2d} "
            if pos + len(tok) + 1 >= w:
                break
            if n == 7:
                cbg = (165, 32, 46)
            elif n in (2, 3, 12):
                cbg = (120, 48, 22)
            elif n == 11:
                cbg = (22, 128, 72)
            else:
                cbg = (24, 68, 52)
            for ch in tok:
                bar[pos] = (ch, (248, 248, 240), cbg)
                pos += 1
            bar[pos] = (" ", (90, 120, 100), (8, 18, 13))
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
