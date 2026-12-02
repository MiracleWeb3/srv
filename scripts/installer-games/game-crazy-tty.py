import hashlib
import hmac
import math
import random
import secrets
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _encode_rows(ch_grid, fg_grid, bg_grid, use_color):
    if not use_color:
        return ["".join(row) for row in ch_grid]
    rows = []
    for ch_row, fg_row, bg_row in zip(ch_grid, fg_grid, bg_grid):
        out = []
        append = out.append
        cur_fg = None
        cur_bg = None
        for ch, fg, bg in zip(ch_row, fg_row, bg_row):
            if fg != cur_fg or bg != cur_bg:
                if bg != cur_bg and fg != cur_fg:
                    if fg is None:
                        append(f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_fg = fg
                    cur_bg = bg
                elif bg != cur_bg:
                    append(f"\x1b[48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_bg = bg
                else:
                    if fg is None:
                        append("\x1b[39m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]}m")
                    cur_fg = fg
            append(ch)
        append("\x1b[0m")
        rows.append("".join(out))
    return rows


# 54-segment neon money wheel: 1x(21), 2x(13), 5x(7), 10x(4), COIN FLIP(6), CRAZY WHEEL(3)
WHEEL_54 = (
    "CW", "1x", "2x", "1x", "5x", "1x", "2x", "CF", "1x",
    "10x", "1x", "2x", "1x", "5x", "2x", "1x", "CF", "2x",
    "CW", "1x", "2x", "1x", "5x", "1x", "10x", "2x", "CF",
    "1x", "2x", "1x", "5x", "1x", "2x", "1x", "CF", "1x",
    "CW", "2x", "1x", "5x", "1x", "10x", "2x", "1x", "CF",
    "1x", "5x", "1x", "2x", "1x", "10x", "5x", "2x", "CF",
)

# (full_label, short_lbl, zoom_6w, seg_count, payout_str, base_bg, hi_bg, dark_txt)
SEG_META = {
    "1x":  ("1x",          "1x",    "│ 1x  ", 21, "1:1",      (26, 94, 146),  (58, 188, 246), True),
    "2x":  ("2x",          "2x",    "│ 2x  ", 13, "2:1",      (162, 118, 20), (246, 198, 52), True),
    "5x":  ("5x",          "5x",    "│ 5x  ",  7, "5:1",      (118, 36, 160), (202, 76, 250), False),
    "10x": ("10x",         "10x",   "│ 10x ",  4, "10:1",     (176, 30, 56),  (248, 62, 92),  False),
    "CF":  ("COIN FLIP",   "FLIP",  "│FLIP ",  6, "3-250x",   (18, 134, 114), (48, 232, 196), True),
    "CW":  ("CRAZY WHEEL", "CRAZY", "│CRAZY",  3, "15-500x",  (182, 34, 138), (255, 76, 214), False),
}

BET_ORDER = ("1x", "2x", "5x", "10x", "CF", "CW")
BET_SIZES = (25, 50, 100, 250, 500)
TOP_SLOT_MULTS = (2, 3, 4, 5, 7, 10, 15, 20, 25)
FLAPPER_INFO = (
    ("GREEN", "GRN", (42, 205, 110)),
    ("BLUE",  "BLU", (52, 158, 248)),
    ("GOLD",  "GLD", (248, 202, 52)),
)

DEFAULT_THEME = {
    "key": "studio",
    "name": "NEON TV STUDIO",
    "bg": (11, 8, 22),
    "bg2": (18, 13, 35),
    "panel": (24, 17, 46),
    "border": (102, 72, 158),
    "text": (244, 240, 255),
    "muted": (146, 136, 182),
    "accent": (255, 72, 210),
    "accent2": (58, 232, 255),
    "good": (92, 245, 162),
    "warn": (255, 214, 72),
    "bad": (255, 76, 110),
    "gold": (255, 228, 88),
}


class Game:
    V2_KEYS = True
    TITLE = "CRAZY TTY WHEEL"
    CONTROLS = "[1-6/←→↑↓] Сектор · [x/c/7-9] Ставка · [Space/Enter] Спин/Скип · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 201
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.t = 0.0
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._wheel_lut = []
        self._lay = {}

        self._reset_session(silent=True)
        self._rebuild_bg()

    def _reset_session(self, silent=False):
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.bet_idx = 0
        self.size_idx = 2  # 100 CR
        self.active_bet_id = "1x"
        self.active_wager = 0

        self.spins_total = 0
        self.spins_won = 0
        self.streak = 0
        self.max_mult_hit = 0
        self.last_delta = 0
        self.delta_flash_t = 0.0

        self.state = "READY"  # READY | TOPSLOT | SPINNING | BONUS | SETTLED
        self.phase_t = 0.0
        self.wheel_pos = 0.0
        self.spin_start = 0.0
        self.spin_end = 0.0
        self.spin_dur = 2.05
        self.target_idx = 0
        self.last_peg = 0
        self.clicker_kick = 0.0
        self.clicker_dir = 1

        self.ts_seg = "5x"
        self.ts_mult = 5
        self.ts_disp_seg = "5x"
        self.ts_disp_mult = 5
        self.ts_aligned = True

        self.bonus_kind = None
        self.bonus_sub = "SPIN"  # CF: SPIN | CW: PICK -> SPIN
        self.cf_red = 5
        self.cf_blue = 12
        self.cf_winner = "RED"
        self.cw_mults = (20, 35, 50)
        self.cw_pick_idx = 1  # player chosen flapper (0=GRN, 1=BLU, 2=GLD)
        self.cw_pick_t = 3.5

        self.history = []
        self.banner = "STUDIO LIVE! [1-6] PICK SECTOR · [x/c] STAKE · [Space] SPIN!"
        self.banner_rgb = self.theme["accent2"]

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []
        self.log_lines = []
        self._push_log(f"ON AIR · PF#{self.commit_short} · BANK 1000 CR", self.theme["accent2"])
        self._push_log("SELECT [1-6] & PRESS [Space] TO SPIN", self.theme["muted"])
        if not silent:
            self.sfx.play("select")

    def _push_log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.theme["text"]
        self.log_lines.insert(0, (msg, col))
        if len(self.log_lines) > 14:
            self.log_lines.pop()

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        for k, v in theme.items():
            if isinstance(v, (tuple, list)) and len(v) == 3:
                merged[k] = _rgb(v)
            else:
                merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]
        accent2 = th["accent2"]

        wide = (w >= 110 and h >= 24)
        stage_w = int(w * 0.67) if wide else w
        desk_x = stage_w + 1 if wide else 0
        desk_w = w - desk_x if wide else 0

        # Precompute static studio backdrop with overhead spotlight beams
        ch_grid = [[" "] * w for _ in range(h)]
        fg_grid = [[None] * w for _ in range(h)]
        bg_grid = [[bg] * w for _ in range(h)]

        # Row 0 & Row h-1 HUD bars
        bg_grid[0] = [panel] * w
        bg_grid[h - 1] = [bg2] * w

        # Precompute subtle studio stage floor gradient + twin spotlight cones on left stage
        spot_l_x = stage_w * 0.16
        spot_r_x = stage_w * 0.84
        beam_tint1 = _lerp(bg, accent, 0.10)
        beam_tint2 = _lerp(bg, accent2, 0.10)
        for r in range(1, h - 1):
            frac_y = r / float(max(1, h - 2))
            row_base = _lerp(bg, bg2, frac_y * 0.55)
            row_bg = bg_grid[r]
            for c in range(stage_w):
                col_c = row_base
                # Left diagonal spotlight toward stage center
                lx = spot_l_x + (stage_w * 0.5 - spot_l_x) * frac_y
                rx = spot_r_x + (stage_w * 0.5 - spot_r_x) * frac_y
                w_beam = 4.0 + frac_y * 14.0
                if abs(c - lx) < w_beam:
                    col_c = _lerp(col_c, beam_tint1, (1.0 - abs(c - lx) / w_beam) * 0.65)
                if abs(c - rx) < w_beam:
                    col_c = _lerp(col_c, beam_tint2, (1.0 - abs(c - rx) / w_beam) * 0.65)
                row_bg[c] = col_c
            if wide:
                ch_grid[r][stage_w] = "│"
                fg_grid[r][stage_w] = border
                row_bg[stage_w] = bg2
                for c in range(desk_x, w):
                    row_bg[c] = _lerp(bg2, panel, 0.35)

        # Layout & 2D Polar Wheel LUT
        if wide:
            ts_h = 5 if h >= 34 else 3
            ts_r = 1
            zoom_r = ts_r + ts_h
            # Wheel sits in rows zoom_r + 4 .. h - 3 (leaves clean gap for clicker above rim!)
            wheel_top = zoom_r + 4
            wheel_bot = h - 3
            avail_h = max(8, wheel_bot - wheel_top + 1)
            ry = max(5, min((avail_h - 1) // 2, (stage_w - 10) // 4))
            rx = max(10, min(int(ry * 2.08), (stage_w - 6) // 2))
            cx = stage_w // 2
            cy = wheel_top + (avail_h // 2)
        else:
            ts_h = 3
            ts_r = 1
            zoom_r = 4
            cx = w // 2
            cy = 7
            rx = 0
            ry = 0

        self._lay = {
            "wide": wide,
            "stage_w": stage_w,
            "desk_x": desk_x,
            "desk_w": desk_w,
            "ts_r": ts_r,
            "ts_h": ts_h,
            "zoom_r": zoom_r,
            "cx": cx,
            "cy": cy,
            "rx": rx,
            "ry": ry,
        }

        # Precompute 2D wheel polar LUT (zero trig in render!)
        lut = []
        if wide and ry >= 5:
            inv_rx = 1.0 / float(rx)
            inv_ry = 1.0 / float(ry)
            two_pi = math.tau
            hub_bg = _lerp(bg, panel, 0.75)
            r0 = max(zoom_r + 3, cy - ry - 1)
            r1 = min(h - 3, cy + ry + 1)
            c0 = max(1, cx - rx - 2)
            c1 = min(stage_w - 2, cx + rx + 2)
            for rr in range(r0, r1 + 1):
                dy = (rr - cy) * inv_ry
                dy2 = dy * dy
                for cc in range(c0, c1 + 1):
                    dx = (cc - cx) * inv_rx
                    d2 = dx * dx + dy2
                    if d2 > 1.12:
                        continue
                    nr = math.sqrt(d2)
                    if nr < 0.34:
                        bg_grid[rr][cc] = hub_bg
                        continue
                    ang = math.atan2(dx, -dy)
                    if ang < 0.0:
                        ang += two_pi
                    ang_f = int((ang / two_pi) * 5400.0) % 5400
                    if nr > 0.96:
                        zone = 0  # bezel + chasing lights
                    elif nr >= 0.70:
                        zone = 1  # outer vibrant wedge
                    elif nr >= 0.39:
                        zone = 2  # inner shaded wedge
                    else:
                        zone = 3  # golden hub ring
                    lut.append((rr, cc, zone, ang_f))
        self._wheel_lut = lut

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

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
        c0 = _rgb(rgb0)
        c1 = _rgb(rgb1)
        for _ in range(count):
            ttl = random.uniform(0.28, 0.68)
            self.particles.append([
                x + random.uniform(-3.0, 3.0),
                y + random.uniform(-1.0, 1.0),
                random.uniform(-24.0, 24.0),
                random.uniform(-9.0, 8.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                c0,
                c1,
            ])

    def _stage_center(self):
        return float(self._lay["cx"]), float(self._lay["cy"])

    def _start_spin(self):
        if self.state in ("TOPSLOT", "SPINNING", "BONUS"):
            return
        if self.bankroll < BET_SIZES[0]:
            self.bankroll += 1000
            self.last_delta = 1000
            self.delta_flash_t = 1.6
            self.border_flash = 0.35
            self.border_flash_col = 226
            self._push_log("+1000 CR STUDIO BAILOUT REFILL!", self.theme["gold"])
            self.sfx.play("boost")

        wanted = BET_SIZES[self.size_idx]
        wager = min(self.bankroll, wanted)
        if wager < wanted:
            self._push_log(f"STAKE CLAMPED {wanted}->{wager} CR", self.theme["warn"])

        self.bankroll -= wager
        self.score = float(self.bankroll)
        self.last_delta = -wager
        self.delta_flash_t = 1.1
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
        self.spin_dur = 2.05
        self.last_peg = int(math.floor(self.wheel_pos + 0.5))

        self.state = "TOPSLOT"
        self.phase_t = 0.0
        self.bonus_kind = None
        self.banner = f"#{self.nonce} TOP SLOT ROLLING · BET {SEG_META[self.active_bet_id][0]} ({wager} CR) · [Space] SKIP"
        self.banner_rgb = self.theme["gold"]
        self.sfx.play("jump")

    def _begin_wheel_spin(self):
        self.state = "SPINNING"
        self.phase_t = 0.0
        self.ts_disp_seg = self.ts_seg
        self.ts_disp_mult = self.ts_mult
        if self.ts_aligned:
            sname = SEG_META[self.ts_seg][1]
            self.banner = f"TOP SLOT LOCKED: {sname} ×{self.ts_mult} BOOST!! WHEEL SPINNING!"
            self.banner_rgb = self.theme["gold"]
            self.border_flash = 0.25
            self.border_flash_col = 226
            self.sfx.play("boost")
        else:
            self.banner = "TOP SLOT NO MATCH · SPINNING 54-SEG WHEEL · [Space] FAST SETTLE"
            self.banner_rgb = self.theme["accent2"]

    def _finish_wheel_spin(self):
        self.wheel_pos = float(self.target_idx)
        seg = WHEEL_54[self.target_idx]
        sx, sy = self._stage_center()
        if seg in ("CF", "CW"):
            self.state = "BONUS"
            self.phase_t = 0.0
            self.bonus_kind = seg
            boost = self.ts_mult if (self.ts_aligned and self.ts_seg == seg) else 1
            if seg == "CF":
                self.bonus_sub = "SPIN"
                r_base = (3, 4, 5, 7, 10, 15)[self._pf_int("cf_r", 6)]
                b_base = (4, 6, 8, 12, 18, 25)[self._pf_int("cf_b", 6)]
                self.cf_red = min(250, r_base * boost)
                self.cf_blue = min(250, b_base * boost)
                self.cf_winner = "RED" if self._pf_int("cf_w", 2) == 0 else "BLUE"
                self.banner = f"COIN FLIP BONUS! RED {self.cf_red}x vs BLUE {self.cf_blue}x!"
            else:
                self.bonus_sub = "PICK"
                self.cw_pick_t = 3.5
                pool = (15, 20, 25, 35, 50, 75, 100)
                m1 = min(500, pool[self._pf_int("cw1", len(pool))] * boost)
                m2 = min(500, pool[self._pf_int("cw2", len(pool))] * boost)
                m3 = min(500, pool[self._pf_int("cw3", len(pool))] * boost)
                self.cw_mults = (m1, m2, m3)
                self.banner = "CRAZY WHEEL BONUS! PICK FLAPPER [1] GRN · [2] BLU · [3] GLD + [Space]!"
            self.banner_rgb = self.theme["accent"]
            self.border_flash = 0.45
            self.border_flash_col = 201
            self.shake_t = 0.24
            self.shake_mag = 1.3
            self._sparks(sx, sy, 26, self.theme["gold"], self.theme["accent"])
            self.sfx.play("laser")
            return

        base_m = int(seg[:-1])
        boost = self.ts_mult if (self.ts_aligned and self.ts_seg == seg) else 1
        self._settle_round(seg, base_m * boost)

    def _finish_bonus(self):
        seg = self.bonus_kind
        if seg == "CF":
            final_m = self.cf_red if self.cf_winner == "RED" else self.cf_blue
        else:
            final_m = self.cw_mults[self.cw_pick_idx]
        self._settle_round(seg, final_m)

    def _settle_round(self, landed_seg, final_mult):
        self.state = "SETTLED"
        self.phase_t = 0.0
        self.spins_total += 1
        self.history.insert(0, (landed_seg, final_mult))
        if len(self.history) > 20:
            self.history.pop()

        wager = self.active_wager
        won = (landed_seg == self.active_bet_id)
        sname = SEG_META[landed_seg][0]
        short_n = SEG_META[landed_seg][1]
        sx, sy = self._stage_center()
        if won:
            profit = wager * final_mult
            payout = wager + profit
            self.bankroll += payout
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            self.spins_won += 1
            self.streak += 1
            self.max_mult_hit = max(self.max_mult_hit, final_mult)
            self.last_delta = profit
            self.delta_flash_t = 2.0
            big = final_mult >= 5
            self.banner = f"HIT {sname} ({final_mult}x)! WIN +{profit} CR (RET {payout}) · [Space] AGAIN"
            self.banner_rgb = self.theme["gold"] if big else self.theme["good"]
            self.border_flash = 0.45 if big else 0.25
            self.border_flash_col = 226 if big else 82
            self.shake_t = 0.28 if big else 0.12
            self.shake_mag = 1.5 if big else 0.7
            self._sparks(sx, sy, 32 if big else 18, self.theme["gold"], self.theme["accent2"])
            self._push_log(f"#{self.nonce} HIT {short_n} {final_mult}x -> +{profit} CR", self.theme["gold"] if big else self.theme["good"])
            self.sfx.play("win" if big else "coin")
        else:
            self.streak = 0
            self.score = float(self.bankroll)
            self.last_delta = -wager
            self.delta_flash_t = 1.6
            self.banner = f"LANDED {sname} ({final_mult}x) · YOUR BET {SEG_META[self.active_bet_id][1]} (-{wager} CR)"
            self.banner_rgb = self.theme["bad"]
            self.border_flash = 0.18
            self.border_flash_col = 196
            self.crash_timer = 0.20
            self._push_log(f"#{self.nonce} MISS ({short_n} {final_mult}x) · -{wager} CR", self.theme["bad"])
            self.sfx.play("crash")

    def on_key(self, action):
        self.ever_played = True
        self.last_input_t = time.monotonic()

        if self.show_help:
            if action in ("help", "esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return

        if action == "help":
            self.show_help = True
            self.sfx.play("select")
            return
        if action == "restart":
            self._reset_session(silent=False)
            return

        # Interactive Crazy Wheel flapper selection!
        if self.state == "BONUS" and self.bonus_kind == "CW" and self.bonus_sub == "PICK":
            if action in ("1", "2", "3"):
                self.cw_pick_idx = int(action) - 1
                self.bonus_sub = "SPIN"
                self.phase_t = 0.0
                self.banner = f"LOCKED {FLAPPER_INFO[self.cw_pick_idx][0]} FLAPPER! SPINNING CRAZY WHEEL..."
                self.sfx.play("boost")
                return
            if action == "left":
                self.cw_pick_idx = (self.cw_pick_idx - 1) % 3
                self.sfx.play("select")
                return
            if action == "right":
                self.cw_pick_idx = (self.cw_pick_idx + 1) % 3
                self.sfx.play("select")
                return
            if action in ("space", "enter", "action"):
                self.bonus_sub = "SPIN"
                self.phase_t = 0.0
                self.banner = f"LOCKED {FLAPPER_INFO[self.cw_pick_idx][0]} FLAPPER! SPINNING CRAZY WHEEL..."
                self.sfx.play("boost")
                return
            return

        # 1-tap Fast-Settle during spin/topslot/bonus!
        if self.state in ("TOPSLOT", "SPINNING", "BONUS"):
            if action in ("space", "enter", "action", "slow"):
                if self.state == "TOPSLOT":
                    self.ts_disp_seg = self.ts_seg
                    self.ts_disp_mult = self.ts_mult
                    self._finish_wheel_spin()
                elif self.state == "SPINNING":
                    self._finish_wheel_spin()
                elif self.state == "BONUS":
                    self._finish_bonus()
            return

        # READY / SETTLED input: 2x3 grid geometry + direct 1-6 + stake keys!
        if action in ("1", "2", "3", "4", "5", "6"):
            ni = int(action) - 1
            if ni != self.bet_idx:
                self.bet_idx = ni
                self.sfx.play("select")
        elif action == "left":
            r, c = divmod(self.bet_idx, 3)
            self.bet_idx = r * 3 + ((c - 1) % 3)
            self.sfx.play("select")
        elif action == "right":
            r, c = divmod(self.bet_idx, 3)
            self.bet_idx = r * 3 + ((c + 1) % 3)
            self.sfx.play("select")
        elif action in ("up", "jump", "down"):
            r, c = divmod(self.bet_idx, 3)
            self.bet_idx = ((r + 1) % 2) * 3 + c
            self.sfx.play("select")
        elif action == "slow":
            self.size_idx = (self.size_idx + 1) % len(BET_SIZES)
            self.sfx.play("select")
        elif action == "7":
            if self.size_idx > 0:
                self.size_idx -= 1
                self.sfx.play("select")
        elif action == "8":
            if self.size_idx < len(BET_SIZES) - 1:
                self.size_idx += 1
                self.sfx.play("select")
        elif action == "9":
            if self.size_idx != len(BET_SIZES) - 1:
                self.size_idx = len(BET_SIZES) - 1
                self.sfx.play("select")
        elif action == "0":
            if self.size_idx != 0:
                self.size_idx = 0
                self.sfx.play("select")
        elif action in ("space", "enter", "action"):
            self._start_spin()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_flash_t = max(0.0, self.delta_flash_t - dt)
        self.clicker_kick = max(0.0, self.clicker_kick - dt * 11.0)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        w, h = self.w, self.h
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] + 7.5 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 1 <= p[1] < h - 1
        ]

        if self.show_help:
            return

        if self.state == "TOPSLOT":
            self.phase_t += dt
            if int(self.phase_t * 22) != int((self.phase_t - dt) * 22):
                self.ts_disp_seg = random.choice(BET_ORDER)
                self.ts_disp_mult = random.choice(TOP_SLOT_MULTS)
            if self.phase_t >= 0.62:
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
                self.clicker_kick = 1.0
                self.clicker_dir = -self.clicker_dir
                if u > 0.28:
                    self.sfx.play("select")
            if u >= 1.0:
                self._finish_wheel_spin()
            return

        if self.state == "BONUS":
            self.phase_t += dt
            if self.bonus_kind == "CW" and self.bonus_sub == "PICK":
                self.cw_pick_t = max(0.0, self.cw_pick_t - dt)
                if self.cw_pick_t <= 0.0:
                    self.bonus_sub = "SPIN"
                    self.phase_t = 0.0
                    self.banner = f"AUTO-LOCKED {FLAPPER_INFO[self.cw_pick_idx][0]} FLAPPER! SPINNING..."
                    self.sfx.play("boost")
                return
            if int(self.phase_t * 7) != int((self.phase_t - dt) * 7):
                sx, sy = self._stage_center()
                self._sparks(sx, sy, 5, self.theme["gold"], self.theme["accent"])
            dur = 1.45 if self.bonus_kind == "CF" else 1.75
            if self.phase_t >= dur:
                self._finish_bonus()
            return

        self.phase_t += dt

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        wide = lay["wide"]
        stage_w = lay["stage_w"]
        desk_x = lay["desk_x"]
        desk_w = lay["desk_w"]

        ch_grid = [row[:] for row in self._bg_ch]
        fg_grid = [row[:] for row in self._bg_fg]
        bg_grid = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_grid[r][c] = ch
                fg_grid[r][c] = fg
                if bg is not None:
                    bg_grid[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                r += sh_y
                c += sh_x
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            row_ch = ch_grid[r]
            row_fg = fg_grid[r]
            row_bg = bg_grid[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc >= lim:
                    break
                if cc >= 0:
                    row_ch[cc] = ch
                    row_fg[cc] = fg
                    if bg is not None:
                        row_bg[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, f_bg, title_fg=None):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0), r1 + 1):
                rc = ch_grid[rr]
                rf = fg_grid[rr]
                rb = bg_grid[rr]
                if rr == r0 or rr == r1:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "─"
                        rf[cc] = b_fg
                        rb[cc] = f_bg
                else:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "│" if (cc == c0 or cc == c1) else " "
                        rf[cc] = b_fg
                        rb[cc] = f_bg
            put(r0, c0, "╭", b_fg, f_bg)
            put(r0, c1, "╮", b_fg, f_bg)
            put(r1, c0, "╰", b_fg, f_bg)
            put(r1, c1, "╯", b_fg, f_bg)
            if title and bw > 6:
                t_s = f" {title} "[: bw - 4]
                put_str(r0, c0 + 2, t_s, title_fg or b_fg, f_bg, max_x=c1)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
        blink = int(self.t * 4.0) % 2 == 0

        # --- ROW 0: STUDIO ON-AIR HUD ---
        on_air_col = th["bad"] if blink else th["warn"]
        put_str(0, 1, "● ON AIR", on_air_col, th["panel"])
        ts_lbl = f"TOP:{SEG_META[self.ts_disp_seg][1]}×{self.ts_disp_mult}" if (self.state == "TOPSLOT" or self.ts_aligned) else "TOP:MISS"
        hud_l = f" │ PF#{self.commit_short} #{self.nonce} │ {ts_lbl}"
        if self.streak >= 2:
            hud_l += f" │ STREAK ×{self.streak}"
        delta_s = ""
        if self.delta_flash_t > 0.0 and self.last_delta != 0:
            sign = "+" if self.last_delta > 0 else ""
            delta_s = f" ({sign}{self.last_delta})"
        hud_r = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} "
        rx_hud = max(12, w - len(hud_r))
        put_str(0, 9, hud_l, th["gold"] if self.ts_aligned else th["accent2"], th["panel"], max_x=rx_hud - 1)
        r_col = th["good"] if (self.delta_flash_t > 0 and self.last_delta > 0) else (th["bad"] if (self.delta_flash_t > 0 and self.last_delta < 0) else th["gold"])
        put_str(0, rx_hud, hud_r, r_col, th["panel"])

        # Helper: Integer-math zoomed pointer strip (ZERO IEEE-754 corruption!)
        def draw_zoom_strip(band_r, x0, x1, tall_band):
            seg_w = 6
            mid_x = (x0 + x1) // 2
            # Clicker flapper deflects left/right on peg pass!
            if self.clicker_kick > 0.25:
                ptr_ch = "◣" if self.clicker_dir > 0 else "◢"
                ptr_col = th["text"]
            else:
                ptr_ch = "▼"
                ptr_col = th["gold"]

            # Top bezel with chasing studio bulbs
            put(band_r, x0, "╭", th["border"], th["bg2"], shake=True)
            put(band_r, x1, "╮", th["border"], th["bg2"], shake=True)
            bulb_ph = int(self.t * 8) % 6
            for c in range(x0 + 1, x1):
                if c == mid_x:
                    put(band_r, c, ptr_ch, ptr_col, th["panel"], shake=True)
                elif abs(c - mid_x) <= 3:
                    put(band_r, c, "═", th["gold"], th["panel"], shake=True)
                else:
                    is_bulb = (c % 6 == bulb_ph)
                    put(band_r, c, "✦" if is_bulb else "─", th["gold"] if is_bulb else th["border"], th["bg2"], shake=True)

            # Pure integer pixel offset!
            center_pix = int(round(self.wheel_pos * seg_w))
            cur_center_slot = (center_pix // seg_w) % 54
            inner_rows = (band_r + 1, band_r + 2, band_r + 3) if tall_band else (band_r + 1,)
            label_row = band_r + 2 if tall_band else band_r + 1
            for rr in inner_rows:
                put(rr, x0, "│", th["border"], th["bg2"], shake=True)
                put(rr, x1, "│", th["border"], th["bg2"], shake=True)
                for c in range(x0 + 1, x1):
                    pix = center_pix + (c - mid_x) + (seg_w // 2)
                    slot_i = (pix // seg_w) % 54
                    sub_x = pix % seg_w
                    seg_id = WHEEL_54[slot_i]
                    meta = SEG_META[seg_id]
                    is_ctr = (slot_i == cur_center_slot)
                    sbg = meta[6] if is_ctr else meta[5]
                    if rr != label_row:
                        sbg = _lerp(sbg, th["bg"], 0.35)
                    if seg_id == self.ts_seg and self.ts_aligned and self.state in ("SPINNING", "SETTLED"):
                        sbg = _lerp(sbg, th["gold"], 0.32 if is_ctr else 0.18)
                    if sub_x == 0:
                        ch = "│" if c > x0 + 1 else " "
                        fg = th["gold"] if is_ctr else th["border"]
                    elif rr == label_row:
                        ch = meta[2][sub_x]
                        fg = (14, 12, 20) if (is_ctr and meta[7]) else (252, 250, 255)
                    else:
                        ch = "·" if (is_ctr and sub_x == 3) else " "
                        fg = th["gold"]
                    put(rr, c, ch, fg, sbg, shake=True)

            bot_r = band_r + (4 if tall_band else 2)
            put(bot_r, x0, "╰", th["border"], th["bg2"], shake=True)
            put(bot_r, x1, "╯", th["border"], th["bg2"], shake=True)
            for c in range(x0 + 1, x1):
                is_ptr = abs(c - mid_x) <= 3
                put(bot_r, c, "▲" if c == mid_x else ("═" if is_ptr else "─"), th["gold"] if is_ptr else th["border"], th["bg2"], shake=True)

        # Helper: Overhead Top-Slot Twin-Reel Marquee
        def draw_top_slot(r0, x0, bw, bh):
            ts_active = (self.ts_aligned and self.state != "TOPSLOT")
            b_fg = th["gold"] if ts_active else th["accent2"]
            f_bg = _lerp(th["panel"], th["gold"], 0.10) if ts_active else th["panel"]
            draw_box(r0, x0, bw, bh, "OVERHEAD TOP-SLOT REELS (2x..25x)", b_fg, f_bg, title_fg=th["gold"] if ts_active else th["text"])
            mid_r = r0 + bh // 2
            sm = SEG_META[self.ts_disp_seg]
            seg_box = f"  {sm[0]:^11s}  "
            mul_box = f"  ×{self.ts_disp_mult:2d} BOOST  " if (self.state == "TOPSLOT" or self.ts_aligned) else "   NO MATCH   "
            link = " ══╬══ " if ts_active else "   ·   "
            inner_len = len(seg_box) + len(link) + len(mul_box)
            ix = x0 + max(2, (bw - inner_len) // 2)
            seg_fg = (16, 14, 22) if sm[7] else (255, 252, 255)
            put_str(mid_r, ix, seg_box, seg_fg, sm[6], max_x=x0 + bw - 1)
            put_str(mid_r, ix + len(seg_box), link, th["gold"] if ts_active else th["muted"], f_bg, max_x=x0 + bw - 1)
            put_str(
                mid_r,
                ix + len(seg_box) + len(link),
                mul_box,
                (16, 14, 20) if ts_active else th["muted"],
                th["gold"] if ts_active else th["bg2"],
                max_x=x0 + bw - 1,
            )
            if bh >= 5:
                # Studio spotlight bulbs above/below reels
                s_l = "✦ ✧ ✦" if blink else "✧ ✦ ✧"
                put_str(r0 + 1, x0 + 3, s_l, th["accent"], f_bg)
                put_str(r0 + 1, x0 + bw - 8, s_l, th["accent2"], f_bg)
                sub_t = "ALIGNED! BONUS MULTIPLIER ACTIVE!" if ts_active else ("ROLLING REELS..." if self.state == "TOPSLOT" else "NEXT SPIN CAN BOOST ANY SECTOR UP TO ×25")
                put_str(r0 + 3, x0 + max(2, (bw - len(sub_t)) // 2), sub_t[: bw - 4], th["gold"] if ts_active else th["muted"], f_bg)

        # Helper: Bonus Stage Showcase (Coin Flip / Interactive 3-Flapper Crazy Wheel!)
        def draw_bonus_stage(r0, c0, bw, bh):
            b_col = th["gold"] if blink else th["accent"]
            f_bg = _lerp(th["bg"], th["panel"], 0.85)
            title = "✦ COIN FLIP BONUS STAGE ✦" if self.bonus_kind == "CF" else "✦ CRAZY WHEEL MEGA BONUS STAGE ✦"
            draw_box(r0, c0, bw, bh, title, b_col, f_bg, title_fg=th["gold"])
            mid_r = r0 + bh // 2
            mid_c = c0 + bw // 2

            if self.bonus_kind == "CF":
                flipping = self.phase_t < 1.10
                flip_side = (int(self.phase_t * 12) % 2 == 0) if flipping else (self.cf_winner == "RED")
                hdr = "HEADS (RED)  VS  TAILS (BLUE)"
                put_str(r0 + 2, mid_c - len(hdr) // 2, hdr, th["gold"], f_bg, max_x=c0 + bw - 2)

                # Giant animated 3D-spin coin in center + RED/BLUE podiums!
                coin_rad = max(2, min(7, int(abs(math.cos(self.phase_t * 14.0)) * 7.5)) if flipping else 6)
                coin_col = (232, 46, 68) if flip_side else (44, 148, 244)
                coin_rim = th["gold"]
                coin_h = min(5, max(3, bh - 8))
                for dr in range(-(coin_h // 2), coin_h // 2 + 1):
                    rr = mid_r + dr
                    span = max(1, int(coin_rad * (1.0 - 0.18 * abs(dr))))
                    for dc in range(-span, span + 1):
                        edge = (abs(dc) == span or abs(dr) == coin_h // 2)
                        put(rr, mid_c + dc, "█" if not edge else "▓", coin_rim if edge else coin_col, f_bg)
                c_lbl = f"{self.cf_red}x" if flip_side else f"{self.cf_blue}x"
                if coin_rad >= 3:
                    put_str(mid_r, mid_c - len(c_lbl) // 2, c_lbl, (255, 255, 255), coin_col)

                # Left RED podium & Right BLUE podium
                pw = min(18, max(12, (bw - 24) // 2))
                if pw >= 12 and bw >= 42:
                    draw_box(mid_r - 2, c0 + 3, pw, 5, "RED", (255, 92, 110) if flip_side else th["border"], (150, 26, 44) if flip_side else th["bg2"])
                    put_str(mid_r, c0 + 3 + max(1, (pw - 6) // 2), f" {self.cf_red:3d}x ", (255, 255, 255), (220, 42, 66) if flip_side else th["bg2"])
                    rx_p = c0 + bw - pw - 3
                    draw_box(mid_r - 2, rx_p, pw, 5, "BLUE", (82, 188, 255) if not flip_side else th["border"], (24, 96, 178) if not flip_side else th["bg2"])
                    put_str(mid_r, rx_p + max(1, (pw - 6) // 2), f" {self.cf_blue:3d}x ", (255, 255, 255), (42, 146, 240) if not flip_side else th["bg2"])

                foot = "COIN IN THE AIR... [Space] SKIP" if flipping else f"WINNER: {self.cf_winner} ({self.cf_red if self.cf_winner == 'RED' else self.cf_blue}x)!!"
                put_str(r0 + bh - 3, mid_c - len(foot) // 2, foot[: bw - 4], th["good"] if not flipping else th["gold"], f_bg)
            else:
                picking = (self.bonus_sub == "PICK")
                if picking:
                    hdr = f"CHOOSE YOUR FLAPPER! [1/2/3 or ←→ + Space]  ({self.cw_pick_t:0.1f}s)"
                else:
                    hdr = "CRAZY MEGA WHEEL SPINNING ON YOUR FLAPPER!"
                put_str(r0 + 2, mid_c - len(hdr) // 2, hdr[: bw - 4], th["gold"] if picking else th["accent2"], f_bg)

                # 3 giant selectable flapper cards!
                cw_card_w = min(22, max(12, (bw - 12) // 3))
                cw_card_h = min(9, max(5, bh - 8))
                tot_w = cw_card_w * 3 + 4
                fx0 = c0 + max(2, (bw - tot_w) // 2)
                fy0 = mid_r - cw_card_h // 2
                spinning_spin = (not picking and self.phase_t < 1.25)
                for i, (fname, fshort, fcol) in enumerate(FLAPPER_INFO):
                    fc = fx0 + i * (cw_card_w + 2)
                    chosen = (i == self.cw_pick_idx)
                    c_bg = _lerp(th["bg2"], fcol, 0.35 if chosen else 0.10)
                    b_c = th["gold"] if chosen else fcol
                    draw_box(fy0, fc, cw_card_w, cw_card_h, f"[{i + 1}] {fname}", b_c, c_bg, title_fg=th["gold"] if chosen else fcol)
                    ptr = "▼ YOUR PICK ▼" if chosen else "  FLAPPER  "
                    put_str(fy0 + 1, fc + max(1, (cw_card_w - len(ptr)) // 2), ptr[: cw_card_w - 2], th["gold"] if chosen else th["muted"], c_bg)
                    if picking:
                        val_s = "  ??? x  "
                    elif spinning_spin:
                        fake = (15, 25, 35, 50, 75, 100, 200)[(int(self.phase_t * 16) + i * 2) % 7]
                        val_s = f"  {fake:3d}x  "
                    else:
                        val_s = f" ★ {self.cw_mults[i]:3d}x ★ "
                    put_str(fy0 + cw_card_h // 2, fc + max(1, (cw_card_w - len(val_s)) // 2), val_s[: cw_card_w - 2], (14, 14, 20) if (chosen and not picking) else th["text"], fcol if (chosen and not picking) else c_bg)

                if picking:
                    bar_w = min(36, bw - 10)
                    fill = int(round((self.cw_pick_t / 3.5) * bar_w))
                    tbar = "█" * fill + "░" * (bar_w - fill)
                    put_str(r0 + bh - 3, mid_c - bar_w // 2, tbar, th["gold"], f_bg)
                else:
                    foot = "REELS SPINNING..." if spinning_spin else f"YOUR {FLAPPER_INFO[self.cw_pick_idx][0]} FLAPPER HIT {self.cw_mults[self.cw_pick_idx]}x!!"
                    put_str(r0 + bh - 3, mid_c - len(foot) // 2, foot[: bw - 4], th["good"] if not spinning_spin else th["accent2"], f_bg)

        if wide:
            # --- FULL-SCREEN NEON TV GAME-SHOW STUDIO (110+ x 24+) ---
            ts_r, ts_h, zoom_r = lay["ts_r"], lay["ts_h"], lay["zoom_r"]
            cx, cy, rx, ry = lay["cx"], lay["cy"], lay["rx"], lay["ry"]

            # 1. Overhead Top-Slot Marquee
            ts_w = min(stage_w - 6, 68)
            draw_top_slot(ts_r, (stage_w - ts_w) // 2, ts_w, ts_h)

            # 2. Integer-Math Pointer Zoom Ribbon (guaranteed zero float bugs!)
            half_z = min((stage_w - 6) // 2, 31)
            draw_zoom_strip(zoom_r, cx - half_z, cx + half_z, tall_band=False)

            # 3. HUGE 2D Circular 54-Segment Neon Wheel OR Bonus Stage
            if self.state == "BONUS":
                bw = min(stage_w - 4, 82)
                bh = max(12, min(h - zoom_r - 6, 22))
                br = zoom_r + 3 + max(0, (h - zoom_r - 5 - bh) // 2)
                draw_bonus_stage(br, (stage_w - bw) // 2, bw, bh)
            else:
                rot_f = int(round(self.wheel_pos * 100.0)) % 5400
                cur_top_seg = int(round(self.wheel_pos)) % 54
                bulb_ph = int(self.t * 10) % 3
                ts_boost_active = (self.ts_aligned and self.state in ("SPINNING", "SETTLED", "READY"))
                gold_c = th["gold"]
                bg_c = th["bg"]
                rim_bg = th["bg2"]

                # Prebuild fast 54-entry color lookup for this frame
                seg_outer = [None] * 54
                seg_inner = [None] * 54
                for si in range(54):
                    sid = WHEEL_54[si]
                    m = SEG_META[sid]
                    hi = (si == cur_top_seg)
                    oc = m[6] if hi else m[5]
                    if ts_boost_active and sid == self.ts_seg:
                        oc = _lerp(oc, gold_c, 0.35 if hi else 0.22)
                    seg_outer[si] = oc
                    seg_inner[si] = _lerp(oc, bg_c, 0.38)

                # Paint precomputed wheel polar LUT (~0.4ms!)
                for rr, cc, zone, ang_f in self._wheel_lut:
                    r_d = rr + sh_y
                    c_d = cc + sh_x
                    if r_d < 1 or r_d >= h - 1 or c_d < 0 or c_d >= stage_w:
                        continue
                    idx_f = (ang_f - rot_f) % 5400
                    seg_i = idx_f // 100
                    if zone == 0:
                        is_peg = (idx_f % 100) < 20
                        is_bulb = (seg_i % 3 == bulb_ph)
                        ch_grid[r_d][c_d] = "•" if is_peg else ("✦" if is_bulb else "░")
                        fg_grid[r_d][c_d] = gold_c if (is_peg or is_bulb) else th["border"]
                        bg_grid[r_d][c_d] = rim_bg
                    elif zone == 1:
                        ch_grid[r_d][c_d] = " "
                        fg_grid[r_d][c_d] = None
                        bg_grid[r_d][c_d] = seg_outer[seg_i]
                    elif zone == 2:
                        ch_grid[r_d][c_d] = "·" if (idx_f % 100) < 12 else " "
                        fg_grid[r_d][c_d] = th["border"]
                        bg_grid[r_d][c_d] = seg_inner[seg_i]
                    else:
                        ch_grid[r_d][c_d] = "▓"
                        fg_grid[r_d][c_d] = gold_c if (seg_i % 2 == 0) else th["accent"]
                        bg_grid[r_d][c_d] = th["panel"]

                # Place crisp radial labels on visible wedges around the wheel!
                step_lbl = 2 if ry >= 14 else 3
                label_r_f = 0.78
                for k in range(0, 54, step_lbl):
                    si = (cur_top_seg + k) % 54
                    ang = ((si - self.wheel_pos) / 54.0) * math.tau
                    lr = cy + int(round(-math.cos(ang) * ry * label_r_f)) + sh_y
                    lc = cx + int(round(math.sin(ang) * rx * label_r_f)) + sh_x
                    sid = WHEEL_54[si]
                    lbl = "CW" if sid == "CW" else ("CF" if sid == "CF" else sid)
                    m = SEG_META[sid]
                    lfg = (14, 12, 20) if (si == cur_top_seg and m[7]) else (252, 250, 255)
                    lbg = seg_outer[si]
                    lx0 = lc - len(lbl) // 2
                    if 1 <= lr < h - 1 and 1 <= lx0 and lx0 + len(lbl) < stage_w:
                        for i_ch, ch_l in enumerate(lbl):
                            ch_grid[lr][lx0 + i_ch] = ch_l
                            fg_grid[lr][lx0 + i_ch] = lfg
                            bg_grid[lr][lx0 + i_ch] = lbg

                # Animated clicker flapper directly at 12 o'clock on the wheel rim!
                fl_ch = ("◣" if self.clicker_dir > 0 else "◢") if self.clicker_kick > 0.25 else "▼"
                put(cy - ry - 1, cx, fl_ch, gold_c, th["panel"], shake=True)
                put(cy - ry, cx, "▼", th["text"] if self.clicker_kick > 0.25 else gold_c, seg_outer[cur_top_seg], shake=True)

                # Neon Center Hub Readout!
                hub_bg = _lerp(th["bg"], th["panel"], 0.75)
                cur_sid = WHEEL_54[cur_top_seg]
                if self.state == "SPINNING":
                    h1 = "SPINNING"
                    h2 = f"▶ {SEG_META[cur_sid][1]} ◀"
                    h3 = f"BET: {SEG_META[self.active_bet_id][1]}"
                    c1, c2 = th["accent2"], SEG_META[cur_sid][6]
                elif self.state == "TOPSLOT":
                    h1 = "TOP SLOT"
                    h2 = f"{SEG_META[self.ts_disp_seg][1]} ×{self.ts_disp_mult}"
                    h3 = "ROLLING..."
                    c1, c2 = th["gold"], th["accent"]
                elif self.state == "SETTLED":
                    if self.last_delta > 0:
                        h1 = "BIG WIN!" if self.last_delta >= 500 else "WINNER!"
                        h2 = f"+{self.last_delta} CR"
                        c1, c2 = th["gold"], th["good"]
                    else:
                        h1 = f"HIT {SEG_META[cur_sid][1]}"
                        h2 = f"{self.last_delta} CR"
                        c1, c2 = th["muted"], th["bad"]
                    h3 = "[Space] SPIN"
                else:
                    sel_sid = BET_ORDER[self.bet_idx]
                    h1 = "CRAZY TTY"
                    h2 = f"BET {SEG_META[sel_sid][1]}"
                    h3 = f"{BET_SIZES[self.size_idx]} CR · GO!"
                    c1, c2 = th["accent"], th["gold"]
                put_str(cy - 1, cx - len(h1) // 2, h1, c1, hub_bg, shake=True)
                put_str(cy, cx - len(h2) // 2, h2, c2, hub_bg, shake=True)
                put_str(cy + 1, cx - len(h3) // 2, h3, th["muted"], hub_bg, shake=True)

            # Stage Bottom Status Banner (row h-2, left stage)
            btxt = self.banner[: max(1, stage_w - 4)]
            put_str(h - 2, max(1, (stage_w - len(btxt)) // 2), btxt, self.banner_rgb, th["bg2"], max_x=stage_w)

            # --- RIGHT STUDIO DESK (Bet Console + Live Hit Strip + Event Log) ---
            # 1. Betting Console (2x3 Cards + Stake Strip)
            bc_h = 13 if h >= 36 else 11
            draw_box(1, desk_x, desk_w, bc_h, "BETTING CONSOLE [1-6]", th["accent2"], th["panel"], title_fg=th["gold"])
            card_w = max(10, (desk_w - 6) // 3)
            card_h = 4 if bc_h >= 13 else 3
            gx0 = desk_x + max(2, (desk_w - (card_w * 3 + 2)) // 2)
            for idx, sid in enumerate(BET_ORDER):
                ri, ci = divmod(idx, 3)
                pr = 2 + ri * card_h
                pc = gx0 + ci * (card_w + 1)
                sel = (idx == self.bet_idx)
                boosted = (self.ts_aligned and self.ts_seg == sid and self.state in ("SPINNING", "BONUS", "SETTLED"))
                m = SEG_META[sid]
                f_bg = m[6] if sel else _lerp(m[5], th["bg2"], 0.45 if boosted else 0.68)
                fg_t = (14, 12, 20) if (sel and m[7]) else (252, 250, 255)
                b_c = th["gold"] if sel else (th["warn"] if boosted else th["border"])
                draw_box(pr, pc, card_w, card_h, "", b_c, f_bg)
                top_l = f"[{idx + 1}] {m[1]}"
                if boosted:
                    top_l = f"★{m[1]}×{self.ts_mult}"
                put_str(pr + 1, pc + max(1, (card_w - len(top_l)) // 2), top_l[: card_w - 2], fg_t, f_bg)
                if card_h >= 4:
                    sub_l = f"{m[3]}/54 {m[4]}"
                    put_str(pr + 2, pc + max(1, (card_w - len(sub_l)) // 2), sub_l[: card_w - 2], (20, 18, 28) if (sel and m[7]) else th["muted"], f_bg)

            # Stake bar inside Betting Console
            stk_r = 2 + 2 * card_h
            if stk_r < 1 + bc_h - 1:
                put_str(stk_r, desk_x + 2, "STAKE:", th["muted"], th["panel"])
                sx_pos = desk_x + 9
                for si, amt in enumerate(BET_SIZES):
                    tok = f"[{amt}]" if si == self.size_idx else f" {amt} "
                    if sx_pos + len(tok) >= w - 1:
                        break
                    put_str(stk_r, sx_pos, tok, (14, 14, 20) if si == self.size_idx else th["text"], th["gold"] if si == self.size_idx else th["bg2"])
                    sx_pos += len(tok) + 1
            if stk_r + 1 < 1 + bc_h - 1:
                sel_sid = BET_ORDER[self.bet_idx]
                cur_w = BET_SIZES[self.size_idx]
                sm = SEG_META[sel_sid]
                if sel_sid in ("CF", "CW"):
                    est = f"SEL: {sm[0]} · BONUS {sm[4]} · WAGER {cur_w} CR"
                else:
                    mult_v = int(sel_sid[:-1])
                    est = f"SEL: {sm[0]} ({sm[4]}) · WIN +{cur_w * mult_v} CR (RET {cur_w * (mult_v + 1)})"
                put_str(stk_r + 1, desk_x + 2, est[: desk_w - 4], th["accent2"], th["panel"])
            if stk_r + 2 < 1 + bc_h - 1:
                odds_s = f"ODDS: {SEG_META[BET_ORDER[self.bet_idx]][3]}/54 ({SEG_META[BET_ORDER[self.bet_idx]][3] * 100.0 / 54.0:.1f}%) · TOP SLOT UP TO ×25"
                put_str(stk_r + 2, desk_x + 2, odds_s[: desk_w - 4], th["muted"], th["panel"])

            # 2. Live Hit Strip Box (never clipped!)
            hs_r = 1 + bc_h
            hs_h = 5 if h >= 36 else 4
            draw_box(hs_r, desk_x, desk_w, hs_h, "LIVE HIT STRIP (RECENT SPINS)", th["border"], th["bg2"], title_fg=th["accent2"])
            if not self.history:
                put_str(hs_r + 1, desk_x + 2, "No spins yet — press [Space] to spin!", th["muted"], th["bg2"], max_x=w - 1)
            else:
                hr = hs_r + 1
                hc = desk_x + 2
                for sid, mult in self.history:
                    m = SEG_META[sid]
                    tok = f" {m[1]}:{mult}x " if (sid in ("CF", "CW") or mult > int(sid[:-1])) else f" {sid} "
                    if hc + len(tok) >= w - 1:
                        hr += 1
                        hc = desk_x + 2
                        if hr >= hs_r + hs_h - 1:
                            break
                    pfg = (14, 12, 20) if m[7] else (252, 250, 255)
                    put_str(hr, hc, tok, pfg, m[5], max_x=w - 1)
                    hc += len(tok) + 1

            # 3. Persistent Studio Event Log + Session Telemetry
            log_r = hs_r + hs_h
            log_h = max(5, (h - 1) - log_r)
            draw_box(log_r, desk_x, desk_w, log_h, "STUDIO EVENT LOG & STATS", th["border"], th["panel"], title_fg=th["text"])
            hit_pct = (self.spins_won / float(self.spins_total) * 100.0) if self.spins_total else 0.0
            stat_s = f"SPINS:{self.spins_total} · HIT:{hit_pct:4.1f}% · MAX:{self.max_mult_hit}x"
            put_str(log_r + 1, desk_x + 2, stat_s[: desk_w - 4], th["gold"], th["panel"])
            put_str(log_r + 2, desk_x + 1, "─" * max(0, desk_w - 2), th["border"], th["panel"])
            max_logs = max(0, log_h - 4)
            for li, (lmsg, lcol) in enumerate(self.log_lines[:max_logs]):
                put_str(log_r + 3 + li, desk_x + 2, lmsg[: desk_w - 4], lcol, th["panel"])

        else:
            # --- COMPACT STUDIO LAYOUT (e.g. 80x20, 100x26) ---
            draw_top_slot(1, 2, w - 4, 3)
            if self.state == "BONUS":
                bh = max(6, min(10, h - 10))
                draw_bonus_stage(4, 2, w - 4, bh)
                ban_r = 4 + bh
            else:
                tall_b = (h >= 22)
                draw_zoom_strip(4, 2, w - 3, tall_band=tall_b)
                ban_r = 4 + (5 if tall_b else 3)

            # Banner
            btxt = self.banner[: max(1, w - 2)]
            put_str(ban_r, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, th["bg"])

            # Compact 2x3 Bet Pads
            pad_r = ban_r + 1
            avail = (h - 3) - pad_r
            pad_w = max(12, min(28, (w - 8) // 3))
            gx0 = max(2, (w - (pad_w * 3 + 4)) // 2)
            row_h = 2 if avail >= 4 else 1
            for idx, sid in enumerate(BET_ORDER):
                ri, ci = divmod(idx, 3)
                pr = pad_r + ri * row_h
                pc = gx0 + ci * (pad_w + 2)
                if pr >= h - 3:
                    continue
                sel = (idx == self.bet_idx)
                boosted = (self.ts_aligned and self.ts_seg == sid and self.state in ("SPINNING", "BONUS", "SETTLED"))
                m = SEG_META[sid]
                f_bg = m[6] if sel else _lerp(m[5], th["bg2"], 0.6)
                fg_t = (14, 12, 20) if (sel and m[7]) else (252, 250, 255)
                lbl = f"▸[{idx + 1}] {m[1]} ({m[3]}/54)◂" if sel else f" [{idx + 1}] {m[1]} ({m[3]}/54) "
                if boosted:
                    lbl = f"★[{idx + 1}] {m[1]} ×{self.ts_mult}!★"
                put_str(pr, pc, lbl[:pad_w].center(pad_w), fg_t, f_bg)
                if row_h >= 2 and pr + 1 < h - 3:
                    sub = f"PAY {m[4]}".center(pad_w)
                    put_str(pr + 1, pc, sub[:pad_w], th["gold"] if sel else th["muted"], th["bg2"])

            # Row h-3: Stake & Quick Log
            sr = h - 3
            if sr > pad_r + row_h:
                stk = f"STAKE [x/c]: {BET_SIZES[self.size_idx]} CR"
                put_str(sr, 2, stk, th["gold"], th["bg"])
                if self.log_lines:
                    lmsg, lcol = self.log_lines[0]
                    put_str(sr, len(stk) + 4, ("│ " + lmsg)[: max(0, w - len(stk) - 5)], lcol, th["bg"])

            # Row h-2: Live HITS Strip (ALWAYS VISIBLE INSIDE h ROWS!)
            hr = h - 2
            put_str(hr, 1, "HITS:", th["muted"], th["bg2"])
            hc = 7
            for sid, mult in self.history:
                m = SEG_META[sid]
                tok = f" {m[1]}:{mult}x " if (sid in ("CF", "CW") or mult > int(sid[:-1])) else f" {sid} "
                if hc + len(tok) >= w - 1:
                    break
                put_str(hr, hc, tok, (14, 12, 20) if m[7] else (252, 250, 255), m[5])
                hc += len(tok) + 1

        # Bottom Controls Row (Row h-1)
        cur_m = SEG_META[BET_ORDER[self.bet_idx]]
        ctrl = f"BET: {cur_m[0]} ({BET_SIZES[self.size_idx]} CR) · [1-6/←→↑↓] PICK · [x/c] STAKE · [Space] SPIN/SKIP · [r] RESET · [?] HELP"
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], th["text"], th["bg2"])

        # Particles (clamped inside stage!)
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr = int(round(py))
            pc = int(round(px))
            if 1 <= pr < h - 1 and 0 <= pc < stage_w:
                ch_grid[pr][pc] = pch
                fg_grid[pr][pc] = _lerp(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # [?] Centered Help & Legend Modal Overlay
        if self.show_help:
            self._render_help_overlay(ch_grid, fg_grid, bg_grid, draw_box, put_str)

        return _encode_rows(ch_grid, fg_grid, bg_grid, use_color)

    def _render_help_overlay(self, ch_grid, fg_grid, bg_grid, draw_box, put_str):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("CRAZY TTY WHEEL — NEON TV GAME-SHOW STUDIO", th["gold"]),
            ("", th["text"]),
            ("54-SEGMENT WHEEL PAYOUTS & ODDS:", th["accent2"]),
            ("  [1] 1x          21/54 (38.9%)  Pays 1:1 (returns 2x stake)", SEG_META["1x"][6]),
            ("  [2] 2x          13/54 (24.1%)  Pays 2:1 (returns 3x stake)", SEG_META["2x"][6]),
            ("  [3] 5x           7/54 (13.0%)  Pays 5:1 (returns 6x stake)", SEG_META["5x"][6]),
            ("  [4] 10x          4/54  (7.4%)  Pays 10:1 (returns 11x stake)", SEG_META["10x"][6]),
            ("  [5] COIN FLIP    6/54 (11.1%)  Bonus: RED vs BLUE (3x..250x)", SEG_META["CF"][6]),
            ("  [6] CRAZY WHEEL  3/54  (5.6%)  Bonus: Pick 1 of 3 Flappers (15x..500x)", SEG_META["CW"][6]),
            ("", th["text"]),
            ("TOP SLOT BOOST: Rolls 1 sector + 2x..25x multiplier every spin!", th["gold"]),
            ("PROVABLY FAIR: HMAC-SHA256 with rejection sampling (no modulo bias).", th["muted"]),
            ("", th["text"]),
            ("CONTROLS: [1-6] Pick Sector · [←→↑↓/WASD] 2x3 Grid · [x/c/7-9] Stake", th["text"]),
            ("          [Space/Enter] Spin / 1-Tap Skip · [r] Restart · [?/Esc] Close", th["good"]),
        ]
        mw = min(w - 4, 76)
        mh = min(h - 2, len(lines) + 4)
        r0 = max(1, (h - mh) // 2)
        c0 = max(2, (w - mw) // 2)
        draw_box(r0, c0, mw, mh, "LEGEND & RULES [?/Esc/Space to Close]", th["gold"], th["panel"], title_fg=th["gold"])
        for i, (txt, col) in enumerate(lines[: mh - 2]):
            put_str(r0 + 1 + i, c0 + 2, txt[: mw - 4], col, th["panel"])
