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


# 54-segment neon money wheel: 1x(21), 2x(13), 5x(7), 10x(4), COIN FLIP(6), CRAZY WHEEL(3)
WHEEL_54 = (
    "CW", "1x", "2x", "1x", "5x", "1x", "2x", "CF", "1x",
    "10x", "1x", "2x", "1x", "5x", "2x", "1x", "CF", "2x",
    "CW", "1x", "2x", "1x", "5x", "1x", "10x", "2x", "CF",
    "1x", "2x", "1x", "5x", "1x", "2x", "1x", "CF", "1x",
    "CW", "2x", "1x", "5x", "1x", "10x", "2x", "1x", "CF",
    "1x", "5x", "1x", "2x", "1x", "10x", "5x", "2x", "CF",
)

# (label, short_lbl, ribbon_txt_6w, seg_count, base_bg, hi_bg)
SEG_META = {
    "1x": ("1x", "1x", "│ 1x  ", 21, (26, 98, 138), (58, 185, 240)),
    "2x": ("2x", "2x", "│ 2x  ", 13, (158, 118, 22), (240, 192, 52)),
    "5x": ("5x", "5x", "│ 5x  ", 7, (118, 38, 155), (195, 75, 245)),
    "10x": ("10x", "10x", "│ 10x ", 4, (175, 32, 56), (245, 62, 92)),
    "CF": ("COIN FLIP", "FLIP", "│FLIP ", 6, (20, 135, 115), (48, 228, 195)),
    "CW": ("CRAZY WHEEL", "CRAZY", "│CRAZY", 3, (178, 36, 132), (255, 78, 215)),
}
BET_ORDER = ("1x", "2x", "5x", "10x", "CF", "CW")
BET_SIZES = (25, 50, 100, 250, 500)
TOP_SLOT_MULTS = (2, 3, 4, 5, 7, 10, 15, 20, 25)


class Game:
    TITLE = "CRAZY TTY WHEEL"
    CONTROLS = "[←/→] Сектор · [↑/↓] Ставка · [Space] Спин · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.bet_idx = 0
        self.size_idx = 2  # 100 CR
        self.active_bet_id = "1x"
        self.active_wager = 0

        self.state = "READY"  # READY | TOPSLOT | SPINNING | BONUS | SETTLED
        self.phase_t = 0.0
        self.wheel_pos = 0.0
        self.spin_start = 0.0
        self.spin_end = 0.0
        self.spin_dur = 2.05
        self.target_idx = 0
        self.last_peg = 0

        self.ts_seg = "5x"
        self.ts_mult = 5
        self.ts_disp_seg = "5x"
        self.ts_disp_mult = 5
        self.ts_aligned = True

        self.bonus_kind = None
        self.cf_red = 5
        self.cf_blue = 12
        self.cf_winner = "RED"
        self.cw_mults = (20, 35, 50)
        self.cw_win_mult = 35

        self.history = [("2x", 2), ("CF", 12), ("1x", 1), ("5x", 5), ("CW", 40)]
        self.banner = "54-SEG NEON WHEEL + TOP SLOT BOOST · [Space] SPIN"
        self.banner_rgb = (255, 224, 115)

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 201
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.auto_cd = 0.55
        self.particles = []

    def _pf_int(self, tag, n):
        limit = (1 << 64) - ((1 << 64) % n)
        cur = 0
        while True:
            msg = f"crazy:{self.nonce}:{tag}:{cur}".encode()
            dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            v = int.from_bytes(dig[:8], "big")
            if v < limit:
                return v % n
            cur += 1

    def _sparks(self, x, y, count, rgb0, rgb1=(185, 35, 165)):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.58)
            self.particles.append([
                x + random.uniform(-2.5, 2.5),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-22.0, 22.0),
                random.uniform(-7.0, 7.0),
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
            self.bonus_kind = None
            self.banner = "PICK SEGMENT [←/→] · WAGER [↑/↓] · [Space] SPIN"
            self.banner_rgb = (115, 245, 255)

    def _start_spin(self, from_user=False):
        if self.state in ("TOPSLOT", "SPINNING", "BONUS"):
            return
        if self.bankroll < BET_SIZES[0]:
            self.bankroll = 1000
        wager = min(self.bankroll, BET_SIZES[self.size_idx])
        self.bankroll -= wager
        self.active_wager = wager
        self.active_bet_id = BET_ORDER[self.bet_idx]

        self.nonce += 1
        self.target_idx = self._pf_int("wheel", 54)
        self.ts_seg = BET_ORDER[self._pf_int("ts_seg", len(BET_ORDER))]
        self.ts_mult = TOP_SLOT_MULTS[self._pf_int("ts_mult", len(TOP_SLOT_MULTS))]
        self.ts_aligned = (self._pf_int("ts_hit", 4) != 0)

        cur_mod = self.wheel_pos % 54.0
        delta = (self.target_idx - cur_mod) % 54.0
        self.spin_start = self.wheel_pos
        self.spin_end = self.wheel_pos + 54.0 * 2.0 + delta
        self.spin_dur = 2.05 if from_user else 1.65
        self.last_peg = int(math.floor(self.wheel_pos))

        self.state = "TOPSLOT"
        self.phase_t = 0.0
        self.bonus_kind = None
        self.banner = f"TOP SLOT ROLLING... BET {SEG_META[self.active_bet_id][0]} ({wager} CR)"
        self.banner_rgb = (255, 220, 95)
        if from_user or not self.auto_mode:
            self.sfx.play("jump")

    def _begin_wheel_spin(self):
        self.state = "SPINNING"
        self.phase_t = 0.0
        self.ts_disp_seg = self.ts_seg
        self.ts_disp_mult = self.ts_mult
        if self.ts_aligned:
            sname = SEG_META[self.ts_seg][1]
            self.banner = f"TOP SLOT LOCKED: {sname} ×{self.ts_mult} BOOST! SPINNING!"
            self.banner_rgb = (255, 238, 90)
            self.border_flash = 0.25
            self.border_flash_col = 226
            if not self.auto_mode:
                self.sfx.play("boost")
        else:
            self.banner = "TOP SLOT MISSED · SPINNING 54-SEG WHEEL..."
            self.banner_rgb = (165, 205, 240)

    def _finish_wheel_spin(self):
        self.wheel_pos = float(self.target_idx)
        seg = WHEEL_54[self.target_idx]
        sy = 3.0 if self.h < 12 else self.h * 0.45
        if seg in ("CF", "CW"):
            self.state = "BONUS"
            self.phase_t = 0.0
            self.bonus_kind = seg
            boost = self.ts_mult if (self.ts_aligned and self.ts_seg == seg) else 1
            if seg == "CF":
                r_base = (3, 4, 5, 7, 10, 15)[self._pf_int("cf_r", 6)]
                b_base = (4, 6, 8, 12, 18, 25)[self._pf_int("cf_b", 6)]
                self.cf_red = min(250, r_base * boost)
                self.cf_blue = min(250, b_base * boost)
                self.cf_winner = "RED" if self._pf_int("cf_w", 2) == 0 else "BLUE"
                self.banner = f"COIN FLIP BONUS! RED {self.cf_red}x vs BLUE {self.cf_blue}x!"
            else:
                pool = (15, 20, 25, 35, 50, 75, 100)
                m1 = min(500, pool[self._pf_int("cw1", len(pool))] * boost)
                m2 = min(500, pool[self._pf_int("cw2", len(pool))] * boost)
                m3 = min(500, pool[self._pf_int("cw3", len(pool))] * boost)
                self.cw_mults = (m1, m2, m3)
                self.cw_win_mult = self.cw_mults[self._pf_int("cw_pick", 3)]
                self.banner = f"CRAZY WHEEL BONUS! FLAPPERS: {m1}x / {m2}x / {m3}x!"
            self.banner_rgb = (255, 115, 245)
            self.border_flash = 0.48
            self.border_flash_col = 201
            self.shake_t = 0.25
            self.shake_mag = 1.4
            self._sparks(self.w * 0.5, sy, 28, (255, 238, 105), (255, 65, 215))
            if not self.auto_mode:
                self.sfx.play("laser")
            return

        base_m = int(seg[:-1])
        boost = self.ts_mult if (self.ts_aligned and self.ts_seg == seg) else 1
        self._settle_round(seg, base_m * boost)

    def _finish_bonus(self):
        seg = self.bonus_kind
        final_m = (self.cf_red if self.cf_winner == "RED" else self.cf_blue) if seg == "CF" else self.cw_win_mult
        self._settle_round(seg, final_m)

    def _settle_round(self, landed_seg, final_mult):
        self.state = "SETTLED"
        self.phase_t = 0.0
        self.history.insert(0, (landed_seg, final_mult))
        if len(self.history) > 10:
            self.history.pop()

        wager = self.active_wager
        won = (landed_seg == self.active_bet_id)
        sname = SEG_META[landed_seg][0]
        sy = 3.0 if self.h < 12 else self.h * 0.45
        if won:
            profit = wager * final_mult
            self.bankroll += wager + profit
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            big = final_mult >= 5
            self.banner = f"HIT {sname} ({final_mult}x)! WIN +{profit} CR!"
            self.banner_rgb = (255, 242, 90) if big else (105, 255, 165)
            self.border_flash = 0.45 if big else 0.25
            self.border_flash_col = 226 if big else 82
            self.shake_t = 0.28 if big else 0.12
            self.shake_mag = 1.6 if big else 0.7
            self._sparks(self.w * 0.5, sy, 30 if big else 16, (255, 245, 120), (85, 245, 255))
            if not self.auto_mode:
                self.sfx.play("win" if big else "coin")
        else:
            self.score = float(self.bankroll)
            self.banner = f"LANDED {sname} ({final_mult}x) · YOUR BET {SEG_META[self.active_bet_id][1]} -{wager}"
            self.banner_rgb = (255, 108, 130)
            self.border_flash = 0.18
            self.border_flash_col = 196
            self.crash_timer = 0.20
            if not self.auto_mode:
                self.sfx.play("crash")
        self.auto_cd = 1.20

    def on_key(self, action):
        self._take_control()
        if self.state in ("TOPSLOT", "SPINNING", "BONUS"):
            if action == "slow":
                if self.state == "TOPSLOT":
                    self._begin_wheel_spin()
                elif self.state == "SPINNING":
                    self._finish_wheel_spin()
                elif self.state == "BONUS":
                    self._finish_bonus()
            return
        if action == "left":
            self.bet_idx = (self.bet_idx - 1) % len(BET_ORDER)
            self.sfx.play("select")
        elif action == "right":
            self.bet_idx = (self.bet_idx + 1) % len(BET_ORDER)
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
            self.bet_idx = (self.bet_idx + 1) % len(BET_ORDER)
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

        if self.state == "TOPSLOT":
            self.phase_t += dt
            if int(self.phase_t * 22) != int((self.phase_t - dt) * 22):
                self.ts_disp_seg = random.choice(BET_ORDER)
                self.ts_disp_mult = random.choice(TOP_SLOT_MULTS)
            if self.phase_t >= 0.65:
                self._begin_wheel_spin()
            return

        if self.state == "SPINNING":
            self.phase_t += dt
            u = min(1.0, self.phase_t / max(0.01, self.spin_dur))
            ease = 1.0 - (1.0 - u) ** 3.2
            self.wheel_pos = self.spin_start + (self.spin_end - self.spin_start) * ease
            peg = int(math.floor(self.wheel_pos + 0.5))
            if peg != self.last_peg:
                self.last_peg = peg
                if not self.auto_mode and u > 0.30:
                    self.sfx.play("select")
            if u >= 1.0:
                self._finish_wheel_spin()
            return

        if self.state == "BONUS":
            self.phase_t += dt
            if int(self.phase_t * 6) != int((self.phase_t - dt) * 6):
                sy = 3.0 if self.h < 12 else self.h * 0.45
                self._sparks(self.w * 0.5, sy, 6, (255, 240, 100), (255, 65, 225))
            dur = 1.55 if self.bonus_kind == "CF" else 1.85
            if self.phase_t >= dur:
                self._finish_bonus()
            return

        self.phase_t += dt
        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.bet_idx = random.choice((0, 1, 2, 3, 4, 5))
                self.size_idx = random.choice((1, 2))
                self._start_spin(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[13, 9, 25] if r == 0 else [12, 8 + (r % 2) * 2, 24] for _ in range(w)] for r in range(h)]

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
        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)

        # Row 0: HUD
        ts_lbl = f"TOP:{SEG_META[self.ts_disp_seg][1]}×{self.ts_disp_mult}" if (self.state == "TOPSLOT" or self.ts_aligned) else "TOP:MISS"
        left_h = f"54-SEG WHEEL · {ts_lbl}" if not self.auto_mode else f"AUTO SHOW · {ts_lbl}"
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = ts_lbl
        put_str(0, 1, left_h, (255, 224, 95) if self.ts_aligned else (130, 195, 235), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 240, 130), shake=False)

        def draw_wheel_band(band_r, tall_band):
            seg_w = 6
            r_left = 2
            r_right = w - 2
            # Top bezel + twinkle bulbs
            put(band_r, r_left - 1, "┌", (165, 115, 215))
            put(band_r, r_right, "┐", (165, 115, 215))
            for c in range(r_left, r_right):
                is_ptr = abs(c - mid) <= 2
                if c == mid:
                    put(band_r, c, "▼", (255, 240, 85))
                elif is_ptr:
                    put(band_r, c, "═", (255, 228, 88))
                else:
                    bulb = (c % 6 == (int(self.t * 6) % 6))
                    put(band_r, c, "✦" if (tall_band and bulb) else "─", (255, 225, 115) if (tall_band and bulb) else (108, 78, 155))

            inner_rows = (band_r + 1, band_r + 2, band_r + 3) if tall_band else (band_r + 1,)
            label_row = band_r + 2 if tall_band else band_r + 1
            for rr in inner_rows:
                put(rr, r_left - 1, "│", (165, 115, 215))
                put(rr, r_right, "│", (165, 115, 215))
                for c in range(r_left, r_right):
                    rel = c - mid
                    slot_f = self.wheel_pos + (rel + 3.0) / float(seg_w)
                    slot_i = int(math.floor(slot_f))
                    sub_x = int(math.floor((slot_f - slot_i) * seg_w))
                    seg_id = WHEEL_54[slot_i % 54]
                    meta = SEG_META[seg_id]
                    is_ctr = (slot_i == int(math.floor(self.wheel_pos + 0.5)))
                    sbg = meta[5] if is_ctr else meta[4]
                    if rr != label_row:
                        sbg = _lerp_rgb(sbg, (10, 8, 22), 0.35)
                    if seg_id == self.ts_seg and self.ts_aligned and self.state in ("SPINNING", "SETTLED"):
                        sbg = _lerp_rgb(sbg, (255, 215, 65), 0.32 if is_ctr else 0.18)
                    if sub_x == 0:
                        ch = "│" if c > r_left else " "
                        fg = (255, 232, 105) if is_ctr else (95, 78, 125)
                    elif rr == label_row:
                        ch = meta[2][sub_x % seg_w]
                        fg = (18, 14, 24) if (is_ctr and seg_id in ("2x", "CF")) else (255, 252, 245)
                    else:
                        ch = "·" if (is_ctr and sub_x == 3) else " "
                        fg = (255, 242, 130)
                    put(rr, c, ch, fg, bg=sbg)

            if tall_band:
                bot_r = band_r + 4
                put(bot_r, r_left - 1, "└", (165, 115, 215))
                put(bot_r, r_right, "┘", (165, 115, 215))
                for c in range(r_left, r_right):
                    is_ptr = abs(c - mid) <= 2
                    put(bot_r, c, "▲" if c == mid else ("═" if is_ptr else "─"), (255, 235, 88) if is_ptr else (108, 78, 155))

        if h < 12:
            # --- COMPACT MODE (7..11 rows) ---
            if self.state == "BONUS":
                r_col = (int(140 + 110 * math.sin(self.t * 11.0)), int(140 + 110 * math.sin(self.t * 11.0 + 2.1)), int(140 + 110 * math.sin(self.t * 11.0 + 4.2)))
                add_glow(3, mid, r_col, 3, 20, 0.50)
            else:
                add_glow(3, mid, (215, 75, 240) if self.state == "SPINNING" else (95, 190, 255), 2, 12, 0.28 + 0.10 * pulse)

            ts_box = f"[TOP:{SEG_META[self.ts_disp_seg][1]:^5} ×{self.ts_disp_mult:2d}]"
            ts_fg = (20, 15, 25) if (self.ts_aligned and self.state != "TOPSLOT") else (255, 235, 115)
            ts_bg = (255, 215, 65) if (self.ts_aligned and self.state != "TOPSLOT") else (48, 26, 78)
            put_str(1, 2, ts_box, ts_fg, bg=ts_bg, shake=False)
            put(1, mid, "▼", (255, 232, 85), shake=False)
            if w >= 60:
                pf_tag = f"PF#{self.commit_short}"
                put_str(1, w - len(pf_tag) - 2, pf_tag, (130, 145, 195), shake=False)

            if self.state == "BONUS":
                hdr = "✦✦ COIN FLIP BONUS ROUND! ✦✦" if self.bonus_kind == "CF" else "✦✦ CRAZY WHEEL MEGA BONUS! ✦✦"
                put_str(2, max(1, mid - len(hdr) // 2), hdr[: w - 2], (255, 240, 95) if int(self.t * 10) % 2 == 0 else (115, 248, 255))
                if self.bonus_kind == "CF":
                    flip_side = (int(self.phase_t * 12) % 2 == 0) if self.phase_t < 1.15 else (self.cf_winner == "RED")
                    red_box = f"[ RED {self.cf_red:3d}x ]"
                    blu_box = f"[ BLUE {self.cf_blue:3d}x ]"
                    rx0 = max(1, mid - (len(red_box) + len(blu_box) + 5) // 2)
                    put_str(3, rx0, red_box, (255, 250, 240), bg=(220, 38, 62) if flip_side else (88, 20, 34))
                    put_str(3, rx0 + len(red_box) + 2, "◈" if flip_side else "◉", (255, 245, 115))
                    put_str(3, rx0 + len(red_box) + 5, blu_box, (255, 250, 240), bg=(32, 138, 235) if not flip_side else (18, 52, 92))
                else:
                    active_fl = int(self.phase_t * 10) % 3 if self.phase_t < 1.35 else self.cw_mults.index(self.cw_win_mult)
                    fl_cols = ((42, 185, 92), (42, 145, 235), (235, 188, 35))
                    labels = [f" {m:3d}x " for m in self.cw_mults]
                    fx = max(1, mid - (sum(len(s) + 2 for s in labels) + 4) // 2)
                    for i, lb in enumerate(labels):
                        hi = (i == active_fl)
                        tok = f"▶{lb}◀" if hi else f"[{lb}]"
                        put_str(3, fx, tok, (15, 15, 20) if hi else (210, 200, 235), bg=fl_cols[i] if hi else (34, 24, 56))
                        fx += len(tok) + 2
            else:
                draw_wheel_band(2, tall_band=False)

            btxt = self.banner[: max(1, w - 2)]
            put_str(4, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

            parts = [(f"[{SEG_META[sid][1]}]" if idx == self.bet_idx else SEG_META[sid][1], idx == self.bet_idx, sid) for idx, sid in enumerate(BET_ORDER)]
            cx = max(1, (w - (sum(len(t) for t, _, _ in parts) + len(parts) - 1)) // 2)
            for idx, (tok, sel, sid) in enumerate(parts):
                bg = SEG_META[sid][5] if sel else (26, 20, 44)
                fg = (15, 14, 22) if (sel and sid in ("1x", "2x", "CF")) else ((255, 255, 250) if sel else (185, 180, 215))
                put_str(5, cx, tok, fg, bg=bg, shake=False)
                cx += len(tok) + 1
            ctrl_r = 6
        else:
            # --- LUSH TALL NEON GAME-SHOW STAGE (12..22 rows, width 56..112) ---
            if self.state == "BONUS":
                r_col = (int(140 + 110 * math.sin(self.t * 11.0)), int(140 + 110 * math.sin(self.t * 11.0 + 2.1)), int(140 + 110 * math.sin(self.t * 11.0 + 4.2)))
                add_glow(h // 2 - 1, mid, r_col, 5, 28, 0.52)
            else:
                add_glow(6, mid, (215, 75, 240) if self.state == "SPINNING" else (95, 195, 255), 4, 22, 0.30 + 0.10 * pulse)

            # Rows 1..3: Glowing Live Top Slot Twin-Reel Marquee!
            ts_w = min(w - 6, 48)
            ts_c = (w - ts_w) // 2
            ts_active = (self.ts_aligned and self.state != "TOPSLOT")
            draw_box(1, ts_c, ts_w, 3, "LIVE TOP SLOT BOOST (2x..25x)", (255, 232, 82) if ts_active else (145, 115, 215), (34, 18, 58))
            seg_box = f" {SEG_META[self.ts_disp_seg][0]:^11} "
            mul_box = f" ×{self.ts_disp_mult:2d} BOOST " if (self.state == "TOPSLOT" or self.ts_aligned) else "  NO MATCH "
            link = "══╬══" if ts_active else "  ·  "
            inner_s = seg_box + link + mul_box
            ix = ts_c + max(1, (ts_w - len(inner_s)) // 2)
            put_str(2, ix, seg_box, (255, 252, 245), bg=SEG_META[self.ts_disp_seg][5], shake=False)
            put_str(2, ix + len(seg_box), link, (255, 238, 85) if ts_active else (115, 100, 155), bg=(34, 18, 58), shake=False)
            put_str(2, ix + len(seg_box) + len(link), mul_box,
                    (18, 14, 22) if ts_active else (210, 195, 230),
                    bg=(255, 218, 65) if ts_active else (46, 30, 72), shake=False)

            # Rows 4..8: Towering 5-Row Neon Money Wheel OR Expansive Bonus Stage!
            wheel_r = 4
            if self.state == "BONUS":
                draw_box(wheel_r, 2, w - 4, 5, "✦ BONUS ROUND CELEBRATION ✦", (255, 238, 88) if int(self.t * 10) % 2 == 0 else (95, 245, 255), (28, 12, 48))
                if self.bonus_kind == "CF":
                    flip_side = (int(self.phase_t * 12) % 2 == 0) if self.phase_t < 1.15 else (self.cf_winner == "RED")
                    hdr = "COIN FLIP! HEADS (RED) vs TAILS (BLUE)!"
                    put_str(wheel_r + 1, max(3, mid - len(hdr) // 2), hdr[: w - 6], (255, 242, 120), bg=(28, 12, 48))
                    rb = f"  RED  {self.cf_red:3d}x  "
                    bb = f"  BLUE {self.cf_blue:3d}x  "
                    rx0 = max(3, mid - (len(rb) + len(bb) + 7) // 2)
                    put_str(wheel_r + 2, rx0, rb, (255, 252, 245), bg=(225, 38, 62) if flip_side else (85, 20, 34))
                    put_str(wheel_r + 2, rx0 + len(rb) + 3, "◈" if flip_side else "◉", (255, 245, 95), bg=(28, 12, 48))
                    put_str(wheel_r + 2, rx0 + len(rb) + 7, bb, (255, 252, 245), bg=(32, 142, 238) if not flip_side else (18, 52, 92))
                    win_s = f"SPINNING COIN..." if self.phase_t < 1.15 else f"WINNER: {self.cf_winner} ({self.cf_red if self.cf_winner == 'RED' else self.cf_blue}x)!!"
                    put_str(wheel_r + 3, max(3, mid - len(win_s) // 2), win_s[: w - 6], (115, 255, 185), bg=(28, 12, 48))
                else:
                    active_fl = int(self.phase_t * 10) % 3 if self.phase_t < 1.35 else self.cw_mults.index(self.cw_win_mult)
                    hdr = "CRAZY WHEEL 3-FLAPPER MEGA MULTIPLIER!"
                    put_str(wheel_r + 1, max(3, mid - len(hdr) // 2), hdr[: w - 6], (255, 130, 245), bg=(28, 12, 48))
                    fl_names = ("GRN", "BLU", "GLD")
                    fl_cols = ((38, 188, 92), (38, 142, 238), (238, 190, 36))
                    pads = [f" {fl_names[i]}: {m:3d}x " for i, m in enumerate(self.cw_mults)]
                    fx = max(3, mid - (sum(len(p) + 2 for p in pads) + 4) // 2)
                    for i, p in enumerate(pads):
                        hi = (i == active_fl)
                        tok = f"▶{p}◀" if hi else f"[{p}]"
                        put_str(wheel_r + 2, fx, tok, (15, 15, 20) if hi else (220, 210, 240), bg=fl_cols[i] if hi else (38, 24, 62))
                        fx += len(tok) + 2
                    win_s = "FLAPPERS CLICKING..." if self.phase_t < 1.35 else f"MEGA HIT: {self.cw_win_mult}x PAYOUT!!"
                    put_str(wheel_r + 3, max(3, mid - len(win_s) // 2), win_s[: w - 6], (255, 242, 95), bg=(28, 12, 48))
            else:
                draw_wheel_band(wheel_r, tall_band=True)

            # Row 9: Result / Status Banner
            ban_r = wheel_r + 5
            btxt = self.banner[: max(1, w - 2)]
            put_str(ban_r, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

            # Studio Bet Pads Grid (2 rows x 3 cols: 3-row boxes, 2-row pads, or 1-row tight pads!)
            pad_r = ban_r + 1
            avail_pad_h = (h - 1) - pad_r
            if avail_pad_h >= 3:
                pad_w = max(16, (w - 8) // 3)
                grid_c = max(2, (w - (pad_w * 3 + 4)) // 2)
                if avail_pad_h >= 7:
                    pad_h, row_step = 3, 4
                elif avail_pad_h >= 4:
                    pad_h, row_step = 2, 2
                else:
                    pad_h, row_step = 1, 1
                for idx, sid in enumerate(BET_ORDER):
                    ri = idx // 3
                    ci = idx % 3
                    pr = pad_r + ri * row_step
                    pc = grid_c + ci * (pad_w + 2)
                    if pr + pad_h > h - 1:
                        continue
                    sel = (idx == self.bet_idx)
                    boosted = (self.ts_aligned and self.ts_seg == sid and self.state in ("SPINNING", "BONUS", "SETTLED"))
                    m = SEG_META[sid]
                    b_fg = (255, 240, 88) if sel else ((255, 215, 75) if boosted else (118, 92, 165))
                    f_bg = m[5] if sel else m[4]
                    if not sel:
                        f_bg = _lerp_rgb(f_bg, (16, 12, 30), 0.35 if boosted else 0.55)
                    fg_txt = (15, 14, 22) if (sel and sid in ("1x", "2x", "CF")) else (255, 252, 245)
                    btag = f" ×{self.ts_mult}!" if boosted else f" {m[3]}/54"
                    lbl = f"▶ {m[0]}{btag} ◀" if sel else (f"★ {m[0]} ×{self.ts_mult}! ★" if boosted else f" {m[0]} ({m[3]}/54) ")
                    if pad_h >= 3:
                        draw_box(pr, pc, pad_w, 3, "", b_fg, f_bg)
                        put_str(pr + 1, pc + max(1, (pad_w - len(lbl)) // 2), lbl[: pad_w - 2], fg_txt, bg=f_bg, shake=False)
                    elif pad_h == 2:
                        put_str(pr, pc, lbl[:pad_w].center(pad_w), fg_txt, bg=f_bg, shake=False)
                        sub = f"TOP BOOST ×{self.ts_mult}!" if boosted else f"ODDS {m[3]}/54 ({m[3]*100.0/54.0:.1f}%)"
                        put_str(pr + 1, pc, sub[:pad_w].center(pad_w), (255, 240, 105) if boosted else (195, 190, 225), bg=(20, 14, 38), shake=False)
                    else:
                        put_str(pr, pc, lbl[:pad_w].center(pad_w), fg_txt, bg=f_bg, shake=False)
            else:
                parts = [(f"[{SEG_META[sid][1]}]" if idx == self.bet_idx else SEG_META[sid][1], idx == self.bet_idx, sid) for idx, sid in enumerate(BET_ORDER)]
                cx = max(1, (w - (sum(len(t) for t, _, _ in parts) + len(parts) - 1)) // 2)
                for idx, (tok, sel, sid) in enumerate(parts):
                    bg = SEG_META[sid][5] if sel else (26, 20, 44)
                    fg = (15, 14, 22) if (sel and sid in ("1x", "2x", "CF")) else ((255, 255, 250) if sel else (185, 180, 215))
                    put_str(h - 2, cx, tok, fg, bg=bg, shake=False)
                    cx += len(tok) + 1

            ctrl_r = h - 1

        # Bottom Controls Row
        cur_sid = BET_ORDER[self.bet_idx]
        cur_m = SEG_META[cur_sid]
        c_txt = f"BET: {cur_m[0]} ({cur_m[3]}/54 SEGS) · {BET_SIZES[self.size_idx]} CR [↑/↓] · [←/→] PICK · [Space] SPIN"
        if len(c_txt) > w - 2:
            c_txt = f"{cur_m[1]} ({cur_m[3]}/54) · {BET_SIZES[self.size_idx]}CR [↑/↓] · [Space]SPIN"
        put_str(ctrl_r, max(1, (w - len(c_txt)) // 2), c_txt[: w - 2], (205, 210, 245), shake=False)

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

        # Bottom Rail (Row h): Recent hits
        if not use_color:
            s = "HITS: " + " ".join(f"[{SEG_META[sid][1]}:{m}x]" for sid, m in self.history)
            rows.append(s[:w].ljust(w))
            return rows

        bar = [("─", (68, 52, 108), (12, 8, 22)) for _ in range(w)]
        pos = 1
        for ch in " HITS: ":
            if pos < w:
                bar[pos] = (ch, (190, 185, 225), (12, 8, 22))
                pos += 1
        for sid, mult in self.history:
            tok = f" {SEG_META[sid][1]}:{mult}x " if sid in ("CF", "CW") or mult > int(sid[:-1]) else f" {sid} "
            if pos + len(tok) + 1 >= w:
                break
            cbg = SEG_META[sid][4]
            for ch in tok:
                bar[pos] = (ch, (252, 250, 245), cbg)
                pos += 1
            bar[pos] = (" ", (90, 80, 125), (12, 8, 22))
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
