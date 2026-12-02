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


DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

DIE_9x5 = {
    1: ("┌───────┐", "│       │", "│   ●   │", "│       │", "└───────┘"),
    2: ("┌───────┐", "│ ●     │", "│       │", "│     ● │", "└───────┘"),
    3: ("┌───────┐", "│ ●     │", "│   ●   │", "│     ● │", "└───────┘"),
    4: ("┌───────┐", "│ ●   ● │", "│       │", "│ ●   ● │", "└───────┘"),
    5: ("┌───────┐", "│ ●   ● │", "│   ●   │", "│ ●   ● │", "└───────┘"),
    6: ("┌───────┐", "│ ●   ● │", "│ ●   ● │", "│ ●   ● │", "└───────┘"),
}

# (id, full_label, short_label, pay_mult_profit, pay_str, he_str, rule_note)
ZONES = (
    ("SMALL", "SMALL 4-10", "SML", 1, "1:1", "2.78%", "LOSES ON TRIPLE"),
    ("TRIPLE", "ANY TRIPLE", "TRP", 30, "30:1", "13.89%", "ALL 3 MATCH"),
    ("BIG", "BIG 11-17", "BIG", 1, "1:1", "2.78%", "LOSES ON TRIPLE"),
    ("TOT9", "TOTAL 9", "SUM9", 6, "6:1", "18.98%", "25/216 ODDS"),
    ("TOT12", "TOTAL 12", "SM12", 6, "6:1", "18.98%", "25/216 ODDS"),
    ("DOUBLE", "DOUBLE", "DBL", 10, "10:1", "18.52%", "16/216 ODDS"),
)
BET_SIZES = (25, 50, 100, 250, 500)


class Game:
    TITLE = "SIC BO 3-DICE"
    CONTROLS = "[←/→] Зона · [↑/↓] Ставка · [c] Дубль · [Space] Бросок"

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
        self.zone_idx = 0
        self.size_idx = 2  # 100 CR
        self.double_face = 6

        self.dice = [3, 4, 5]
        self.disp_dice = [3, 4, 5]
        self.rolling = False
        self.roll_t = 0.0
        self.roll_dur = 0.90
        self.locked = [True, True, True]
        self.active_wager = 0
        self.active_zone = "SMALL"
        self.winning_zones = set()

        self.history = [((2, 3, 4), "S"), ((5, 5, 6), "B"), ((3, 3, 3), "T"), ((4, 4, 4), "T"), ((1, 2, 6), "S")]
        self.banner = "3-DICE SHAKER READY · [←/→] ZONE · [Space] ROLL"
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
        self.auto_cd = 0.60
        self.particles = []

    def _pf_roll_3(self):
        self.nonce += 1
        out = []
        limit = (1 << 32) - ((1 << 32) % 6)
        for idx in range(3):
            cur = 0
            while True:
                msg = f"sicbo:{self.nonce}:{idx}:{cur}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:4], "big")
                if v < limit:
                    out.append((v % 6) + 1)
                    break
                cur += 1
        return out

    def _sparks(self, x, y, count, rgb0, rgb1=(155, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.54)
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

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.score = 1000.0
            self.rolling = False
            self.locked = [True, True, True]
            self.winning_zones = set()
            self.banner = "PICK ZONE [←/→] · BET [↑/↓] · [Space] ROLL"
            self.banner_rgb = (115, 245, 255)

    def _zone_label(self, idx, compact=False):
        zid, full, short, _, _, _, _ = ZONES[idx]
        if zid == "DOUBLE":
            return f"DBL{self.double_face}" if compact else f"DBL {self.double_face}-{self.double_face}"
        return short if compact else full

    def _start_roll(self, from_user=False):
        if self.rolling:
            return
        if self.bankroll < BET_SIZES[0]:
            self.bankroll = 1000
        wager = min(self.bankroll, BET_SIZES[self.size_idx])
        self.bankroll -= wager
        self.active_wager = wager
        self.active_zone = ZONES[self.zone_idx][0]
        self.dice = self._pf_roll_3()
        self.rolling = True
        self.roll_t = 0.0
        self.roll_dur = 0.88 if from_user else 0.72
        self.locked = [False, False, False]
        self.winning_zones = set()
        zname = self._zone_label(self.zone_idx, compact=False)
        self.banner = f"SHAKING DOME... {zname} ({wager} CR)"
        self.banner_rgb = (255, 215, 95)
        if from_user or not self.auto_mode:
            self.sfx.play("jump")

    def _resolve_roll(self):
        self.rolling = False
        self.locked = [True, True, True]
        self.disp_dice = list(self.dice)
        d1, d2, d3 = self.dice
        total = d1 + d2 + d3
        is_triple = (d1 == d2 == d3)

        tag = "T" if is_triple else ("S" if total <= 10 else "B")
        self.history.insert(0, ((d1, d2, d3), tag))
        if len(self.history) > 10:
            self.history.pop()

        # Compute all winning zones for table highlighting!
        wz = set()
        if (4 <= total <= 10) and not is_triple:
            wz.add("SMALL")
        if (11 <= total <= 17) and not is_triple:
            wz.add("BIG")
        if is_triple:
            wz.add("TRIPLE")
        if total == 9:
            wz.add("TOT9")
        if total == 12:
            wz.add("TOT12")
        if self.dice.count(self.double_face) >= 2:
            wz.add("DOUBLE")
        self.winning_zones = wz

        zid = self.active_zone
        wager = self.active_wager
        profit_mult = 0
        for z in ZONES:
            if z[0] == zid:
                profit_mult = z[3]
                break
        won = zid in wz

        sy = 3.0 if self.h < 12 else 4.5
        if won:
            profit = wager * profit_mult
            self.bankroll += wager + profit
            self.best = max(self.best, int(self.bankroll))
            self.score = float(self.bankroll)
            big = profit_mult >= 6
            lbl = f"TRIPLE {d1}-{d2}-{d3}!" if is_triple else f"{d1}-{d2}-{d3} = {total}"
            self.banner = f"{lbl} · WIN +{profit} CR ({profit_mult}:1)!"
            self.banner_rgb = (255, 240, 90) if big else (110, 255, 160)
            self.border_flash = 0.42 if big else 0.24
            self.border_flash_col = 220 if big else 82
            self.shake_t = 0.25 if big else 0.12
            self.shake_mag = 1.6 if big else 0.7
            self._sparks(self.w * 0.45, sy, 28 if big else 16, (255, 238, 115), (255, 95, 55))
            if not self.auto_mode:
                self.sfx.play("win" if big else "coin")
        else:
            self.score = float(self.bankroll)
            if is_triple and zid in ("SMALL", "BIG"):
                self.banner = f"TRIPLE {d1}-{d2}-{d3}! {zid} LOSES (-{wager})"
            else:
                kind = "TRIPLE" if is_triple else ("SMALL" if total <= 10 else "BIG")
                self.banner = f"ROLLED {d1}-{d2}-{d3} ({total} {kind}) · -{wager} CR"
            self.banner_rgb = (255, 98, 115)
            self.border_flash = 0.20
            self.border_flash_col = 196
            self.crash_timer = 0.22
            if is_triple:
                self.shake_t = 0.22
                self.shake_mag = 1.2
            if not self.auto_mode:
                self.sfx.play("crash")

        self.auto_cd = 1.15

    def on_key(self, action):
        self._take_control()
        if self.rolling:
            if action == "slow":
                self._resolve_roll()
            return
        if action == "left":
            self.zone_idx = (self.zone_idx - 1) % len(ZONES)
            self.sfx.play("select")
        elif action == "right":
            self.zone_idx = (self.zone_idx + 1) % len(ZONES)
            self.sfx.play("select")
        elif action == "jump":
            self.size_idx = min(len(BET_SIZES) - 1, self.size_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.size_idx = max(0, self.size_idx - 1)
            self.sfx.play("select")
        elif action == "slow":
            self.double_face = (self.double_face % 6) + 1
            if ZONES[self.zone_idx][0] != "DOUBLE":
                self.zone_idx = 5
            self.banner = f"DOUBLE TARGET SET TO {self.double_face}-{self.double_face} (10:1)"
            self.banner_rgb = (255, 220, 105)
            self.sfx.play("select")
        elif action == "action":
            self._start_roll(from_user=True)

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
            u = self.roll_t / max(0.01, self.roll_dur)
            lock_pts = (0.50, 0.74, 1.00)
            for i in range(3):
                if not self.locked[i]:
                    if u >= lock_pts[i]:
                        self.locked[i] = True
                        self.disp_dice[i] = self.dice[i]
                        if not self.auto_mode and i < 2:
                            self.sfx.play("deflect")
                    elif int(self.roll_t * 26) != int((self.roll_t - dt) * 26):
                        self.disp_dice[i] = random.randint(1, 6)
            if u >= 1.0:
                self._resolve_roll()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.zone_idx = random.choice((0, 1, 2, 3, 4, 5))
                self.size_idx = random.choice((1, 2))
                self._start_roll(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[16, 9, 13] if r == 0 else [22 + (r % 2) * 2, 9, 14] for _ in range(w)] for r in range(h)]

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

        is_trip_now = (not self.rolling) and (self.disp_dice[0] == self.disp_dice[1] == self.disp_dice[2])
        tot = sum(self.disp_dice)

        # Row 0: HUD
        left_h = f"SIC BO · PF#{self.commit_short}" if not self.auto_mode else "AUTO DEMO · MACAU 3-DICE SIC BO"
        right_h = f"BANK {self.bankroll} · PEAK {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = f"PF#{self.commit_short}" if not self.auto_mode else "AUTO SIC BO"
        put_str(0, 1, left_h, (255, 210, 95) if not self.auto_mode else (105, 220, 250), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 238, 125), shake=False)

        # Row 1: Outcome / Alert Banner
        btxt = self.banner[: max(1, w - 2)]
        put_str(1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

        if h < 12:
            # --- COMPACT MODE (7..11 rows) ---
            add_glow(3, 10, (255, 200, 65) if is_trip_now else (210, 120, 45), 2, 12, 0.40 if is_trip_now else 0.26)
            for i in range(3):
                jx = int(round(math.sin(self.t * (38.0 + i * 7.0)) * 1.1)) if (self.rolling and not self.locked[i]) else 0
                dx = 2 + i * 6 + jx
                val = self.disp_dice[i]
                d_bg = (255, 232, 118) if is_trip_now else ((248, 212, 130) if (self.rolling and not self.locked[i]) else (232, 224, 206))
                pip_col = (195, 24, 38) if val in (1, 4) else (24, 22, 32)
                for ri in range(3):
                    for ci, ch in enumerate(DIE_5x3[val][ri]):
                        put(2 + ri, dx + ci, ch, pip_col if ch == "●" else (165, 145, 118), bg=d_bg if use_color else None)

            rx = 21
            avail = max(10, w - rx - 1)
            if self.rolling:
                put_str(2, rx, "DOME SHAKING: [ ? + ? + ? ]"[:avail], (255, 218, 110), shake=False)
            else:
                kind = "TRIPLE!" if is_trip_now else ("SMALL 4-10" if tot <= 10 else "BIG 11-17")
                put_str(2, rx, f"SUM {tot:2d} [{kind}] ({self.disp_dice[0]}+{self.disp_dice[1]}+{self.disp_dice[2]})"[:avail],
                        (255, 235, 95) if is_trip_now else (245, 235, 220), shake=False)
            z = ZONES[self.zone_idx]
            put_str(3, rx, f"{self._zone_label(self.zone_idx)} · {z[4]} · HE {z[5]}"[:avail], (115, 245, 215), shake=False)
            put_str(4, rx, f"BET {BET_SIZES[self.size_idx]} CR · {z[6]}"[:avail], (225, 195, 175), shake=False)

            compact = w < 70
            parts = []
            for idx in range(len(ZONES)):
                lbl = self._zone_label(idx, compact=compact)
                if not compact:
                    lbl = f"{lbl} {ZONES[idx][4]}"
                parts.append((f"[{lbl}]" if idx == self.zone_idx else lbl, idx == self.zone_idx))
            total_len = sum(len(t) for t, _ in parts) + len(parts) - 1
            if total_len > w - 2:
                parts = [(f"[{self._zone_label(i, True)}]" if i == self.zone_idx else self._zone_label(i, True), i == self.zone_idx) for i in range(len(ZONES))]
                total_len = sum(len(t) for t, _ in parts) + len(parts) - 1
            cx = max(1, (w - total_len) // 2)
            for idx, (tok, sel) in enumerate(parts):
                put_str(5, cx, tok, (18, 12, 14) if sel else (215, 185, 175), bg=(255, 212, 72) if sel else (38, 16, 22), shake=False)
                cx += len(tok) + 1
            ctrl_r = 6
        else:
            # --- LUSH TALL IMPERIAL MACAU SIC BO TABLE (12..22 rows, width 56..112) ---
            use_big = (w >= 64 and h >= 13)
            dw = 9 if use_big else 5
            dh = 5 if use_big else 3
            gap = 2 if use_big else 1
            dome_w = 3 * dw + 2 * gap + 6
            dome_h = dh + 2
            show_side = (w >= dome_w + 26)
            dome_c = 2 if show_side else max(2, (w - dome_w) // 2)
            dome_r = 2

            add_glow(dome_r + dome_h // 2, dome_c + dome_w // 2, (255, 205, 65) if is_trip_now else (225, 125, 45), 3, 18, 0.42 if is_trip_now else 0.28)
            draw_box(dome_r, dome_c, dome_w, dome_h, "SHAKER DOME", (255, 205, 88), (34, 12, 18))

            d_start = dome_c + 3
            art = DIE_9x5 if use_big else DIE_5x3
            for i in range(3):
                jx = int(round(math.sin(self.t * (38.0 + i * 7.0)) * 1.4)) if (self.rolling and not self.locked[i]) else 0
                dx = d_start + i * (dw + gap) + jx
                val = self.disp_dice[i]
                d_bg = (255, 234, 112) if is_trip_now else ((248, 212, 130) if (self.rolling and not self.locked[i]) else (236, 228, 210))
                pip_col = (198, 24, 38) if val in (1, 4) else (22, 20, 30)
                for ri in range(dh):
                    for ci, ch in enumerate(art[val][ri]):
                        put(dome_r + 1 + ri, dx + ci, ch, pip_col if ch == "●" else (155, 135, 110), bg=d_bg if use_color else None)

            if show_side:
                sc = dome_c + dome_w + 2
                sw = w - sc - 2
                draw_box(dome_r, sc, sw, dome_h, "OUTCOME & ODDS", (255, 212, 92), (30, 12, 18))
                if self.rolling:
                    l1 = "SHAKING 3 DICE... [ ? + ? + ? ]"
                    l1c = (255, 222, 105)
                else:
                    kind = "TRIPLE!" if is_trip_now else ("SMALL 4-10" if tot <= 10 else "BIG 11-17")
                    l1 = f"SUM {tot:2d} [{kind}]  ({self.disp_dice[0]}+{self.disp_dice[1]}+{self.disp_dice[2]})"
                    l1c = (255, 238, 95) if is_trip_now else (250, 242, 225)
                z = ZONES[self.zone_idx]
                put_str(dome_r + 1, sc + 2, l1[: sw - 4], l1c, bg=(30, 12, 18), shake=False)
                put_str(dome_r + 2, sc + 2, f"BET: {self._zone_label(self.zone_idx)} · PAY {z[4]}"[: sw - 4], (115, 245, 215), bg=(30, 12, 18), shake=False)
                put_str(dome_r + 3, sc + 2, f"HOUSE EDGE: {z[5]} · {z[6]}"[: sw - 4], (235, 205, 185), bg=(30, 12, 18), shake=False)
                if dome_h >= 6:
                    put_str(dome_r + 4, sc + 2, f"WAGER: {BET_SIZES[self.size_idx]} CR · DBL FACE: {self.double_face}-{self.double_face}"[: sw - 4], (255, 220, 115), bg=(30, 12, 18), shake=False)

            # Multi-Row 2x3 Sic Bo Payout Table Grid!
            rem_rows = (h - 1) - (dome_r + dome_h)
            grid_r = dome_r + dome_h + (1 if rem_rows >= 7 else 0)
            pad_h = 3 if (h - 1 - grid_r >= 7) else 2
            row_step = pad_h + (1 if (h - 1 - grid_r >= pad_h * 2 + 1) else 0)
            pad_w = max(16, (w - 8) // 3)
            grid_c = max(2, (w - (pad_w * 3 + 4)) // 2)
            for idx, z in enumerate(ZONES):
                row_i = idx // 3
                col_i = idx % 3
                pr = grid_r + row_i * row_step
                pc = grid_c + col_i * (pad_w + 2)
                if pr + pad_h > h - 1:
                    continue
                sel = (idx == self.zone_idx)
                won_z = (not self.rolling) and (z[0] in self.winning_zones)
                b_fg = (255, 235, 85) if sel else ((105, 255, 165) if won_z else (155, 105, 112))
                f_bg = (92, 66, 18) if sel else ((22, 72, 46) if won_z else (36, 14, 20))
                lbl = self._zone_label(idx, compact=(pad_w < 20))
                if pad_h >= 3:
                    draw_box(pr, pc, pad_w, 3, "", b_fg, f_bg)
                    txt = f"▶ {lbl} {z[4]} ◀" if sel else (f"★ {lbl} {z[4]} ★" if won_z else f"{lbl} ({z[4]})")
                    put_str(pr + 1, pc + max(1, (pad_w - len(txt)) // 2), txt[: pad_w - 2],
                            (255, 248, 120) if sel else ((130, 255, 180) if won_z else (235, 215, 205)), bg=f_bg, shake=False)
                else:
                    line1 = f"▶ {lbl} ({z[4]}) ◀" if sel else (f"★ {lbl} ({z[4]}) ★" if won_z else f"  {lbl} ({z[4]})  ")
                    line2 = f"HE {z[5]} · {z[6]}"
                    put_str(pr, pc, line1[:pad_w].center(pad_w),
                            (18, 12, 14) if sel else ((130, 255, 180) if won_z else (245, 225, 210)),
                            bg=(255, 215, 75) if sel else f_bg, shake=False)
                    put_str(pr + 1, pc, line2[:pad_w].center(pad_w), (255, 238, 140) if sel else (185, 155, 155), bg=f_bg, shake=False)

            # Sum Bell-Curve Strip (when room below 2x3 grid)
            bell_r = grid_r + row_step + pad_h + (1 if h >= 18 else 0)
            if bell_r < h - 1:
                parts = []
                for s in range(4, 18):
                    hi = (not self.rolling) and (not is_trip_now) and (tot == s)
                    parts.append((f"[{s}]" if hi else f" {s}", hi, s <= 10))
                lbl_pre = "SUM: "
                total_len = len(lbl_pre) + sum(len(t) for t, _, _ in parts) + 3
                bx = max(1, (w - total_len) // 2)
                put_str(bell_r, bx, lbl_pre, (205, 185, 175), shake=False)
                bx += len(lbl_pre)
                for idx_s, (tok, hi, is_sml) in enumerate(parts):
                    if idx_s == 7:
                        put_str(bell_r, bx, " ◈ ", (255, 210, 80), shake=False)
                        bx += 3
                    fg = (18, 12, 14) if hi else ((115, 195, 245) if is_sml else (245, 135, 135))
                    bg = (255, 230, 82) if hi else None
                    put_str(bell_r, bx, tok, fg, bg=bg, shake=False)
                    bx += len(tok)

            ctrl_r = h - 1

        # Bottom Controls Row
        c_txt = f"WAGER: {BET_SIZES[self.size_idx]} CR [↑/↓] · [←/→] ZONE · [c] DBL#{self.double_face} · [Space] ROLL"
        if len(c_txt) > w - 2:
            c_txt = f"BET:{BET_SIZES[self.size_idx]} [↑/↓] · [c]DBL{self.double_face} · [Space]ROLL"
        put_str(ctrl_r, max(1, (w - len(c_txt)) // 2), c_txt[: w - 2], (235, 205, 185), shake=False)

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

        # Bottom Rail (Row h): Recent 3-dice outcomes
        if not use_color:
            s = "LAST: " + " ".join(f"[{a}{b}{c}:{t}]" for (a, b, c), t in self.history)
            rows.append(s[:w].ljust(w))
            return rows

        bar = [("─", (86, 48, 56), (16, 8, 12)) for _ in range(w)]
        pos = 1
        for ch in " LAST: ":
            if pos < w:
                bar[pos] = (ch, (215, 185, 175), (16, 8, 12))
                pos += 1
        for (a, b, c), tag in self.history:
            tok = f" {a}{b}{c} {tag} "
            if pos + len(tok) + 1 >= w:
                break
            cbg = (188, 138, 22) if tag == "T" else ((34, 98, 145) if tag == "S" else (148, 34, 48))
            for ch in tok:
                bar[pos] = (ch, (250, 248, 240), cbg)
                pos += 1
            bar[pos] = (" ", (110, 75, 80), (16, 8, 12))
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
