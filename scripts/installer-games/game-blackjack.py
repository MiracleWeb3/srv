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


RANKS = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"]
SUITS = ["♠", "♥", "♦", "♣"]


def _hand_val(cards):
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
    return tot


def _hilo_delta(rank):
    if rank in ("2", "3", "4", "5", "6"):
        return 1
    if rank in ("10", "J", "Q", "K", "A"):
        return -1
    return 0


class Game:
    TITLE = "BLACKJACK 21"
    CONTROLS = "[Space/↑] Hit/Deal · [↓] Stand · [→] Double · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.bankroll = 1000
        self.bet = 100
        self.best = 1000
        self.score = 1000.0

        # 6-deck casino shoe with Hi-Lo running count & Pit-Boss Heat!
        self.shoe = []
        self.running_count = 0
        self.heat = 12.0  # 0..100 Pit-Boss suspicion meter
        self.player = []
        self.dealer = []
        self.phase = "PLAY"  # PLAY | DONE
        self.result_txt = ""
        self.result_rgb = (255, 235, 110)
        self.wait_t = 0.0
        self.auto_cd = 0.75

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
        self._build_shoe()
        self._deal()

    def _build_shoe(self):
        self.shoe = [(r, s) for _ in range(6) for r in RANKS for s in SUITS]
        random.shuffle(self.shoe)
        self.running_count = 0

    def _draw(self, count_visible=True):
        if len(self.shoe) < 65:
            self._build_shoe()
        c = self.shoe.pop()
        if count_visible:
            self.running_count += _hilo_delta(c[0])
        return c

    def _true_count(self):
        decks_left = max(0.5, round((len(self.shoe) / 52.0) * 2.0) / 2.0)
        return self.running_count / decks_left

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.50)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.0, 5.0),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _deal(self):
        if self.bankroll < 100:
            self.bankroll = 1000
        tc = self._true_count()
        self.bet = min(self.bankroll, 200 if tc >= 2.0 else 100)
        if tc >= 2.0 and self.bet >= 200:
            self.heat = min(100.0, self.heat + 9.0)
        else:
            self.heat = max(5.0, self.heat - 3.0)
        self.bankroll -= self.bet
        self.player = [self._draw(True), self._draw(True)]
        self.dealer = [self._draw(True), self._draw(False)]
        self.phase = "PLAY"
        self.result_txt = "[Space] HIT  ·  [↓] STAND  ·  [→] DOUBLE"
        self.result_rgb = (135, 215, 245)

        if _hand_val(self.player) == 21:
            self._finish_dealer(from_user=not self.auto_mode)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self._deal()

    def on_key(self, action):
        self._take_control()
        if self.phase == "DONE":
            if action in ("action", "jump", "down", "right"):
                self._deal()
                self.sfx.play("select")
            return
        if action in ("action", "jump"):
            self._hit(from_user=True)
        elif action in ("down", "slow"):
            self._finish_dealer(from_user=True)
        elif action == "right":
            if len(self.player) == 2 and self.bankroll >= self.bet:
                self.bankroll -= self.bet
                self.bet *= 2
                self.heat = min(100.0, self.heat + 6.0)
                self.sfx.play("boost")
                self.player.append(self._draw(True))
                if _hand_val(self.player) > 21:
                    self._bust(from_user=True)
                else:
                    self._finish_dealer(from_user=True)

    def _hit(self, from_user=False):
        self.player.append(self._draw(True))
        if from_user:
            self.sfx.play("select")
        val = _hand_val(self.player)
        if val > 21:
            self._bust(from_user=from_user)
        elif val == 21:
            self._finish_dealer(from_user=from_user)

    def _bust(self, from_user=False):
        # Count hidden dealer card now
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        self.phase = "DONE"
        self.wait_t = 0.0
        self.shake_t = 0.24
        self.shake_mag = 1.3
        self.border_flash = 0.28
        self.border_flash_col = 196
        self.result_txt = f"BUST ({_hand_val(self.player)})! -{self.bet} CR · [Space] DEAL"
        self.result_rgb = (255, 80, 105)
        self._sparks(self.w * 0.35, 4.0, 14, (255, 225, 155), (245, 35, 70))
        if from_user:
            self.sfx.play("crash")

    def _finish_dealer(self, from_user=False):
        if len(self.dealer) >= 2:
            self.running_count += _hilo_delta(self.dealer[1][0])
        pv = _hand_val(self.player)
        is_bj = pv == 21 and len(self.player) == 2
        while _hand_val(self.dealer) < 17:
            self.dealer.append(self._draw(True))
        dv = _hand_val(self.dealer)
        self.phase = "DONE"
        self.wait_t = 0.0

        if is_bj and dv != 21:
            win = int(round(self.bet * 2.5))
            self.bankroll += win
            self.border_flash = 0.30
            self.border_flash_col = 226
            self.result_txt = f"BLACKJACK 3:2! +{win - self.bet} CR · [Space] DEAL"
            self.result_rgb = (255, 235, 95)
            self._sparks(self.w * 0.4, 3.0, 18, (255, 250, 175), (95, 245, 165))
            if from_user:
                self.sfx.play("win")
        elif dv > 21 or pv > dv:
            self.bankroll += self.bet * 2
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.result_txt = f"WIN ({pv} vs {dv})! +{self.bet} CR · [Space] DEAL"
            self.result_rgb = (120, 255, 165)
            self._sparks(self.w * 0.4, 3.5, 12, (145, 255, 185), (45, 195, 125))
            if from_user:
                self.sfx.play("coin")
        elif pv == dv:
            self.bankroll += self.bet
            self.result_txt = f"PUSH ({pv} = {dv}) · [Space] DEAL"
            self.result_rgb = (175, 200, 235)
            if from_user:
                self.sfx.play("select")
        else:
            self.shake_t = 0.20
            self.shake_mag = 1.1
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.result_txt = f"DEALER WINS ({dv} vs {pv}) · [Space] DEAL"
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

        if self.phase == "DONE":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.4:
                self._deal()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.72
                # Basic strategy autopilot
                if _hand_val(self.player) < 17:
                    self._hit(False)
                else:
                    self._finish_dealer(False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        # Deep emerald velvet casino felt background!
        bgs = [[[8, 14, 16] if r == 0 else [7, 17 + r, 15 + r] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        def draw_cards(row, x0, cards, hide_second=False):
            cx = x0
            for idx, (rk, su) in enumerate(cards):
                if cx + 5 >= w - 16:
                    break
                if hide_second and idx == 1:
                    card_s = " ▓▓ "
                    for i, ch in enumerate(card_s):
                        put(row, cx + i, ch, (85, 125, 195), bg_override=(24, 34, 62))
                else:
                    is_red = su in ("♥", "♦")
                    fg_c = (225, 38, 62) if is_red else (22, 28, 42)
                    tok = f"{rk}{su}"
                    pad_s = f"{tok:^4s}" if len(tok) <= 3 else tok[:4]
                    for i, ch in enumerate(pad_s):
                        put(row, cx + i, ch, fg_c, bg_override=(242, 240, 232))
                cx += 5

        # Dealer row (row 2) & Player row (row 4)
        hide_hole = self.phase == "PLAY"
        d_val_s = f"{_hand_val([self.dealer[0]])}+?" if hide_hole else f"{_hand_val(self.dealer)}"
        d_lbl = f"DEALER ({d_val_s:>3s})"
        for i, ch in enumerate(d_lbl):
            put(2, 2 + i, ch, (180, 205, 195), shake=False)
        draw_cards(2, 16, self.dealer, hide_second=hide_hole)

        p_lbl = f"YOU    ({_hand_val(self.player):>3d})"
        for i, ch in enumerate(p_lbl):
            put(4, 2 + i, ch, (125, 255, 190), shake=False)
        draw_cards(4, 16, self.player, hide_second=False)

        # Result / action prompt banner (row 6)
        rx_b = max(2, (w - len(self.result_txt)) // 2)
        for i, ch in enumerate(self.result_txt):
            put(6, rx_b + i, ch, self.result_rgb, shake=False)

        # Right side Card-Counting & Pit-Boss Heat Panel
        px0 = max(36, w - 16)
        tc = self._true_count()
        tc_col = (120, 255, 165) if tc >= 1.5 else ((255, 95, 110) if tc <= -1.5 else (180, 195, 215))
        h_fill = int(round((self.heat / 100.0) * 6))
        h_col = (255, 70, 90) if self.heat >= 70 else ((255, 195, 65) if self.heat >= 40 else (95, 235, 155))
        side = [
            (f"BET  {self.bet:4d} CR", (255, 225, 95)),
            (f"RC {self.running_count:+3d} TC {tc:+4.1f}", tc_col),
            (f"SHOE {len(self.shoe):3d}/312", (135, 175, 195)),
            (f"HEAT {'█' * h_fill}{'░' * (6 - h_fill)}", h_col),
        ]
        for si, (stxt, scol) in enumerate(side):
            for i, ch in enumerate(stxt):
                if px0 + i < w - 1:
                    put(1 + si, px0 + i, ch, scol, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        left_h = "6D SHOE · S17 · 3:2 BJ" if not self.auto_mode else "AUTO DEMO · BASIC STRATEGY"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (120, 235, 185), shake=False)
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rhx + i, ch, (255, 235, 110), shake=False)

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

        # Bottom mahogany table rail
        if not use_color:
            rows.append("═" * w)
            return rows
        rows.append(f"\x1b[38;2;165;115;62;48;2;24;16;12m{'▀' * w}\x1b[0m")
        return rows
