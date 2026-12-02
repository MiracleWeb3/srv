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


# Authentic European single-zero wheel sequence (37 pockets)
WHEEL = (
    0, 32, 15, 19, 4, 21, 2, 25, 17, 34, 6, 27, 13, 36, 11, 30, 8, 23, 10,
    5, 24, 16, 33, 1, 20, 14, 31, 9, 22, 18, 29, 7, 28, 12, 35, 3, 26,
)
RED_NUMS = frozenset((
    1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36
))
VOISINS_TRIO = frozenset((0, 2, 3))
VOISINS_OTHER = frozenset((4, 7, 12, 15, 18, 19, 21, 22, 25, 26, 28, 29, 32, 35))
VOISINS_ALL = VOISINS_TRIO | VOISINS_OTHER

# (id, label, short_lbl, pay_str, he_str, is_even_money)
BETS = (
    ("RED", "RED 1:1", "RED", "1:1", "1.35% LP", True),
    ("BLACK", "BLACK 1:1", "BLK", "1:1", "1.35% LP", True),
    ("ODD", "ODD 1:1", "ODD", "1:1", "1.35% LP", True),
    ("EVEN", "EVEN 1:1", "EVN", "1:1", "1.35% LP", True),
    ("1ST12", "1ST 12 2:1", "1-12", "2:1", "2.70%", False),
    ("VOISINS", "VOISINS 17#", "VOIS", "2-2.7x", "2.70%", False),
    ("ZERO", "ZERO 35:1", "0", "35:1", "2.70%", False),
)
BET_SIZES = (25, 50, 100, 250, 500)


def _pocket_color_name(n):
    if n == 0:
        return "GRN"
    return "RED" if n in RED_NUMS else "BLK"


def _pocket_bg(n, highlight=False):
    if n == 0:
        return (28, 185, 88) if highlight else (14, 118, 54)
    if n in RED_NUMS:
        return (220, 44, 60) if highlight else (150, 24, 38)
    return (62, 68, 92) if highlight else (24, 26, 38)


def _bet_covers(bet_id, n):
    if bet_id == "RED":
        return n in RED_NUMS
    if bet_id == "BLACK":
        return n != 0 and n not in RED_NUMS
    if bet_id == "ODD":
        return n > 0 and n % 2 == 1
    if bet_id == "EVEN":
        return n > 0 and n % 2 == 0
    if bet_id == "1ST12":
        return 1 <= n <= 12
    if bet_id == "VOISINS":
        return n in VOISINS_ALL
    if bet_id == "ZERO":
        return n == 0
    return False


class Game:
    TITLE = "EUROPEAN ROULETTE"
    CONTROLS = "[←/→] Ставка · [↑/↓] Фишки · [Space] Спин · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22
        self.sfx = sfx

        # Zero-Rigging Provably Fair RNG (HMAC-SHA256 + rejection sampling)
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "eu-roulette"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.bet_idx = 0
        self.size_idx = 2  # 100 CR
        self.active_bet_id = "RED"
        self.active_wager = 0

        self.state = "READY"  # READY | SPINNING | SETTLED
        self.wheel_pos = 0.0
        self.spin_start_pos = 0.0
        self.spin_end_pos = 0.0
        self.spin_t = 0.0
        self.spin_dur = 2.45
        self.target_idx = 0
        self.last_tick_slot = 0
        self.settle_t = 0.0

        self.history = [17, 32, 0, 25, 8, 19, 17, 3, 28, 12]
        self.hit_counts = {n: 0 for n in range(37)}
        for n in self.history:
            self.hit_counts[n] += 1

        self.banner = "LA PARTAGE: 50% BACK ON ZERO · [Space] SPIN"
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
        self.auto_cd = 0.55
        self.particles = []

    def _pf_pocket_index(self):
        """Unbiased HMAC-SHA256 selection in [0, 36] using rejection sampling."""
        self.nonce += 1
        n = 37
        limit = (1 << 64) - ((1 << 64) % n)
        cursor = 0
        while True:
            msg = f"{self.client_seed}:{self.nonce}:{cursor}".encode()
            digest = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            v = int.from_bytes(digest[:8], "big")
            if v < limit:
                return v % n
            cursor += 1

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-20.0, 20.0),
                random.uniform(-6.5, 6.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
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
            self.state = "READY"
            self.active_wager = 0
            self.banner = "PICK BET [←/→] · SIZE [↑/↓] · [Space] SPIN"
            self.banner_rgb = (115, 240, 255)

    def _start_spin(self, from_user=False):
        if self.state == "SPINNING":
            return
        if self.bankroll < BET_SIZES[0]:
            self.bankroll = 1000
        wager = min(self.bankroll, BET_SIZES[self.size_idx])
        self.bankroll -= wager
        self.active_wager = wager
        self.active_bet_id = BETS[self.bet_idx][0]

        # Zero Rigging: target pocket committed via Provably Fair HMAC right at spin!
        self.target_idx = self._pf_pocket_index()
        cur_mod = self.wheel_pos % 37.0
        delta_to_target = (self.target_idx - cur_mod) % 37.0
        revs = random.choice((2, 3))
        self.spin_start_pos = self.wheel_pos
        self.spin_end_pos = self.wheel_pos + revs * 37.0 + delta_to_target
        self.spin_t = 0.0
        self.spin_dur = 2.35 if from_user else 1.80
        self.last_tick_slot = int(math.floor(self.wheel_pos))
        self.state = "SPINNING"
        self.banner = f"SPINNING... {BETS[self.bet_idx][1]} · WAGER {wager} CR"
        self.banner_rgb = (255, 215, 95)
        if from_user or not self.auto_mode:
            self.sfx.play("jump")

    def _resolve_spin(self):
        self.wheel_pos = float(self.target_idx)
        pocket = WHEEL[self.target_idx]
        self.history.insert(0, pocket)
        if len(self.history) > 16:
            self.history.pop()
        self.hit_counts[pocket] = self.hit_counts.get(pocket, 0) + 1

        bet_id = self.active_bet_id
        wager = self.active_wager
        payout = 0
        la_partage = False

        if bet_id in ("RED", "BLACK", "ODD", "EVEN"):
            if _bet_covers(bet_id, pocket):
                payout = wager * 2
            elif pocket == 0:
                payout = wager // 2
                la_partage = True
        elif bet_id == "1ST12":
            if 1 <= pocket <= 12:
                payout = wager * 3
        elif bet_id == "VOISINS":
            if pocket in VOISINS_TRIO:
                payout = int(round(wager * 24.0 / 9.0))
            elif pocket in VOISINS_OTHER:
                payout = wager * 2
        elif bet_id == "ZERO":
            if pocket == 0:
                payout = wager * 36

        self.bankroll += payout
        self.best = max(self.best, int(self.bankroll))
        self.score = float(self.bankroll)
        cname = _pocket_color_name(pocket)

        spark_y = 3.0 if self.h < 12 else 3.5
        if la_partage:
            self.banner = f"ZERO! LA PARTAGE: +{payout} CR (50% RETURNED)"
            self.banner_rgb = (100, 245, 195)
            self.border_flash = 0.30
            self.border_flash_col = 51
            self._sparks(self.w * 0.5, spark_y, 14, (110, 255, 200), (20, 155, 95))
            if not self.auto_mode:
                self.sfx.play("deflect")
        elif payout > 0:
            profit = payout - wager
            big = payout >= wager * 3
            self.banner = f"HIT [{pocket} {cname}]! WIN +{profit} CR (RET {payout})"
            self.banner_rgb = (255, 238, 95) if big else (110, 255, 155)
            self.border_flash = 0.42 if big else 0.25
            self.border_flash_col = 220 if big else 82
            self.shake_t = 0.24 if big else 0.10
            self.shake_mag = 1.5 if big else 0.6
            self._sparks(self.w * 0.5, spark_y, 26 if big else 16, (255, 242, 130), (245, 120, 40))
            if not self.auto_mode:
                self.sfx.play("win" if big else "coin")
        else:
            self.banner = f"LANDED [{pocket} {cname}] · -{wager} CR"
            self.banner_rgb = (255, 105, 120)
            self.border_flash = 0.18
            self.border_flash_col = 196
            self.crash_timer = 0.22
            if not self.auto_mode:
                self.sfx.play("crash")

        self.state = "SETTLED"
        self.settle_t = 0.0
        self.auto_cd = 1.25

    def on_key(self, action):
        self._take_control()
        if self.state == "SPINNING":
            if action == "slow":
                self.spin_t = self.spin_dur
                self._resolve_spin()
            return
        if action == "left":
            self.bet_idx = (self.bet_idx - 1) % len(BETS)
            self.sfx.play("select")
        elif action == "right":
            self.bet_idx = (self.bet_idx + 1) % len(BETS)
            self.sfx.play("select")
        elif action == "jump":
            self.size_idx = min(len(BET_SIZES) - 1, self.size_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.size_idx = max(0, self.size_idx - 1)
            self.sfx.play("select")
        elif action == "action":
            self._start_spin(from_user=True)
        elif action == "slow":
            self.bet_idx = (self.bet_idx + 1) % len(BETS)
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

        if self.state == "SPINNING":
            self.spin_t += dt
            u = min(1.0, self.spin_t / max(0.01, self.spin_dur))
            ease = 1.0 - (1.0 - u) ** 3
            bounce = math.sin(u * 26.0) * ((1.0 - u) ** 2.3) * 1.15
            self.wheel_pos = self.spin_start_pos + (self.spin_end_pos - self.spin_start_pos) * ease + bounce
            cur_slot = int(math.floor(self.wheel_pos + 0.5))
            if cur_slot != self.last_tick_slot:
                self.last_tick_slot = cur_slot
                if not self.auto_mode and u > 0.35:
                    self.sfx.play("select")
            if u >= 1.0:
                self._resolve_spin()
            return

        self.settle_t += dt
        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.bet_idx = random.choice((0, 1, 2, 3, 4, 5, 6))
                self.size_idx = random.choice((1, 2))
                self._start_spin(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[11, 14, 18] if r == 0 else [7, 19 + (r % 2) * 2, 14] for _ in range(w)] for r in range(h)]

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
        pulse = 0.5 + 0.5 * math.sin(self.t * 4.8)
        won_num = WHEEL[self.target_idx] if self.state == "SETTLED" else None

        # Ambient golden/pocket glow
        if won_num is not None:
            g_rgb = (40, 215, 115) if won_num == 0 else ((230, 55, 65) if won_num in RED_NUMS else (195, 165, 85))
            add_glow(3, mid, g_rgb, 3 if h >= 12 else 2, 16 if h >= 12 else 11, 0.36 + 0.14 * pulse)
        else:
            add_glow(3, mid, (215, 175, 70), 3 if h >= 12 else 2, 14 if h >= 12 else 10, 0.26)

        # Row 0: HUD
        left_h = f"PF#{self.commit_short} · LA PARTAGE (HE 1.35%)" if not self.auto_mode else "AUTO DEMO · EUROPEAN SINGLE-ZERO"
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = f"PF#{self.commit_short} · LP" if not self.auto_mode else "AUTO DEMO · EU 0"
        put_str(0, 1, left_h, (255, 215, 95) if not self.auto_mode else (105, 215, 250), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 238, 125), shake=False)

        # Row 1: Ball Track & Golden Pointer
        for c in range(2, w - 2):
            put(1, c, "·" if c % 2 == 0 else " ", (68, 92, 78), shake=False)
        put(1, mid, "▼", (255, 232, 85), shake=False)
        if self.state == "SPINNING":
            u = min(1.0, self.spin_t / max(0.01, self.spin_dur))
            ball_amp = (1.0 - u) * min(24.0, (w - 8) * 0.42)
            ball_c = int(round(mid + math.sin(u * 22.0) * ball_amp))
            put(1, ball_c, "●", (255, 255, 245), shake=False)
        else:
            put(1, mid - 2, "◈", (255, 215, 90), shake=False)
            put(1, mid + 2, "◈", (255, 215, 90), shake=False)

        # Wheel Ribbon (Row 2..3 in compact, Row 2..4 in tall mode)
        cell_w = 4
        ribbon_left = 2
        ribbon_right = w - 2
        put(2, ribbon_left - 1, "┌", (160, 140, 82))
        put(2, ribbon_right, "┐", (160, 140, 82))
        for c in range(ribbon_left, ribbon_right):
            is_ptr = abs(c - mid) <= 1
            put(2, c, "═" if is_ptr else "─", (255, 228, 90) if is_ptr else (120, 108, 70))

        put(3, ribbon_left - 1, "│", (160, 140, 82))
        put(3, ribbon_right, "│", (160, 140, 82))
        center_pocket_float = self.wheel_pos
        for c in range(ribbon_left, ribbon_right):
            rel_chars = c - mid
            slot_float = center_pocket_float + (rel_chars + 1.5) / float(cell_w)
            slot_idx = int(math.floor(slot_float))
            sub_x = int(math.floor((slot_float - slot_idx) * cell_w))
            pocket = WHEEL[slot_idx % 37]
            is_center = (slot_idx == int(math.floor(center_pocket_float + 0.5)))
            pbg = _pocket_bg(pocket, highlight=is_center)
            label = f"│{pocket:2d} " if pocket >= 10 else f"│ {pocket} "
            ch = label[sub_x % cell_w]
            if sub_x == 0:
                ch = "│" if (c > ribbon_left and c < ribbon_right - 1) else " "
                pfg = (255, 232, 110) if is_center else (122, 118, 105)
            else:
                pfg = (255, 252, 220) if is_center else (238, 238, 240)
            put(3, c, ch, pfg, bg=pbg)

        if h >= 12:
            # Lower wheel bezel row 4 + Result banner row 5
            put(4, ribbon_left - 1, "└", (160, 140, 82))
            put(4, ribbon_right, "┘", (160, 140, 82))
            for c in range(ribbon_left, ribbon_right):
                is_ptr = abs(c - mid) <= 1
                put(4, c, "▲" if c == mid else ("═" if is_ptr else "─"), (255, 232, 90) if is_ptr else (120, 108, 70))

            btxt = self.banner[: max(1, w - 4)]
            put_str(5, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

            # --- LUSH FULL 3x12 EUROPEAN ROULETTE BETTING FELT ---
            # Width of felt: "│ 0 " (4) + 12 * 4 ("│36 ") + "│" (1) = 53 chars!
            felt_w = 53
            show_side = (w >= felt_w + 26)
            felt_c = 2 if show_side else max(1, (w - felt_w) // 2)
            felt_r = 6 if h < 15 else 7
            cur_bet_id = BETS[self.bet_idx][0]

            # Felt top border
            put_str(felt_r, felt_c, "┌───" + ("┬───" * 12) + "┐", (155, 185, 145), shake=False)
            for row_idx, base_num in enumerate((3, 2, 1)):
                rr = felt_r + 1 + row_idx
                # Left Emerald Zero column (spans all 3 rows visually)
                z_cov = _bet_covers(cur_bet_id, 0)
                z_hit = (won_num == 0)
                z_bg = _pocket_bg(0, highlight=(z_hit or z_cov))
                if z_hit:
                    z_bg = _lerp_rgb(z_bg, (255, 240, 95), 0.35 + 0.25 * pulse)
                z_txt = " 0 " if row_idx == 1 else (" * " if z_cov and row_idx == 0 else "   ")
                put(rr, felt_c, "│", (255, 225, 85) if z_cov else (155, 185, 145), shake=False)
                put_str(rr, felt_c + 1, z_txt, (255, 250, 210), bg=z_bg, shake=False)
                # 12 number columns
                for col_i in range(12):
                    num = base_num + col_i * 3
                    cc = felt_c + 4 + col_i * 4
                    cov = _bet_covers(cur_bet_id, num)
                    hit = (won_num == num)
                    nbg = _pocket_bg(num, highlight=(hit or cov))
                    if hit:
                        nbg = _lerp_rgb(nbg, (255, 240, 95), 0.45 + 0.25 * pulse)
                    elif cov:
                        nbg = _lerp_rgb(nbg, (255, 215, 70), 0.22)
                    nfg = (255, 245, 120) if (hit or cov) else (225, 228, 232)
                    put(rr, cc, "│", (255, 215, 85) if (hit or cov) else (110, 145, 118), shake=False)
                    tok = f"▶{num:2d}" if hit else (f"{num:2d}·" if cov else f" {num:2d}")
                    put_str(rr, cc + 1, tok, nfg, bg=nbg, shake=False)
                put(rr, felt_c + felt_w - 1, "│", (155, 185, 145), shake=False)
            put_str(felt_r + 4, felt_c, "└───" + ("┴───" * 12) + "┘", (155, 185, 145), shake=False)

            # Side Panel (when width >= 80): Hot/Cold Stats + Call-Bet Racetrack Info!
            if show_side:
                sc = felt_c + felt_w + 2
                sw = w - sc - 2
                stitle = "HOT / COLD & RACETRACK" if sw >= 28 else "HOT / COLD"
                draw_box(felt_r, sc, sw, 5, stitle, (255, 215, 90), (12, 26, 20))
                ranked = sorted(range(37), key=lambda n: (-self.hit_counts[n], n))
                hot = ranked[:4]
                cold = [n for n in reversed(ranked) if self.hit_counts[n] == 0][:4] or ranked[-4:]
                red_pct = int(round(100.0 * sum(1 for n in self.history if n in RED_NUMS) / max(1, len(self.history))))
                put_str(felt_r + 1, sc + 2, ("HOT : " + " ".join(f"{n:2d}" for n in hot))[: sw - 4], (255, 140, 95), bg=(12, 26, 20), shake=False)
                put_str(felt_r + 2, sc + 2, ("COLD: " + " ".join(f"{n:2d}" for n in cold))[: sw - 4], (115, 215, 255), bg=(12, 26, 20), shake=False)
                put_str(felt_r + 3, sc + 2, f"RED {red_pct}% · BLK {100-red_pct}% · LP 1.35%"[: sw - 4], (185, 235, 205), bg=(12, 26, 20), shake=False)

            # French Call-Bet Racetrack Ribbon (if extra vertical space h >= 16)
            track_r = felt_r + 5
            if h >= 16 and track_r + 2 < h - 2:
                rt_w = min(w - 4, 76)
                rt_c = (w - rt_w) // 2
                is_vois = (cur_bet_id == "VOISINS")
                is_z = (cur_bet_id == "ZERO")
                rt_line = "╭─ RACETRACK: [ VOISINS DU ZERO 17# ] ── [ 0 ZERO 35:1 ] ── [ LA PARTAGE 50% ] ─╮"
                put_str(track_r, max(1, (w - len(rt_line)) // 2), rt_line[: w - 2],
                        (255, 235, 100) if (is_vois or is_z) else (130, 175, 148), shake=False)

            # Bottom two playfield rows (h-2: Bet Tabs, h-1: Wager + HE)
            tab_r = h - 2
            info_r = h - 1
        else:
            # --- COMPACT MODE (7..11 rows) ---
            put(4, mid, "▲", (255, 228, 85), shake=False)
            btxt = self.banner[: max(1, w - 4)]
            put_str(4, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)
            tab_r = 5
            info_r = 6

        # Bet Selector Tabs
        compact = w < 66
        parts = []
        for idx, b in enumerate(BETS):
            lbl = b[2] if compact else b[1]
            parts.append((f"[{lbl}]" if idx == self.bet_idx else lbl, idx == self.bet_idx))
        total_len = sum(len(t) for t, _ in parts) + (len(parts) - 1)
        if total_len > w - 2:
            parts = [(f"[{b[2]}]" if i == self.bet_idx else b[2], i == self.bet_idx) for i, b in enumerate(BETS)]
            total_len = sum(len(t) for t, _ in parts) + (len(parts) - 1)
        cx = max(1, (w - total_len) // 2)
        for idx, (txt, sel) in enumerate(parts):
            fg = (18, 18, 22) if sel else (165, 195, 178)
            bg = (255, 215, 78) if sel else None
            put_str(tab_r, cx, txt, fg, bg=bg, shake=False)
            cx += len(txt)
            if idx < len(parts) - 1:
                put(tab_r, cx, " ", (90, 110, 95), shake=False)
                cx += 1

        # Active Bet Detail + Wager + HE
        cur_bet = BETS[self.bet_idx]
        cur_sz = BET_SIZES[self.size_idx]
        info = f"BET: {cur_bet[1]} · {cur_sz} CR [↑/↓] · HE {cur_bet[4]} · [Space] SPIN"
        if len(info) > w - 2:
            info = f"{cur_bet[1]} · {cur_sz}CR [↑/↓] · HE {cur_bet[4]}"
        put_str(info_r, max(1, (w - len(info)) // 2), info[: w - 2], (195, 232, 210), shake=False)

        # Sparks overlay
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

        # Bottom Rail (Row h): Recent pocket chips
        if not use_color:
            hist_s = "LAST: " + " ".join(f"[{n}]" for n in self.history)
            rows.append(hist_s[:w].ljust(w))
            return rows

        bar = [("─", (55, 78, 65), (10, 14, 15)) for _ in range(w)]
        pos = 1
        for ch in " LAST: ":
            if pos < w:
                bar[pos] = (ch, (175, 200, 185), (10, 14, 15))
                pos += 1
        for n in self.history:
            tok = f" {n} " if n < 10 else f"{n:2d} "
            if pos + len(tok) + 1 >= w:
                break
            pbg = _pocket_bg(n, highlight=False)
            for ch in tok:
                bar[pos] = (ch, (250, 250, 245), pbg)
                pos += 1
            bar[pos] = (" ", (100, 110, 105), (10, 14, 15))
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
