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


class Game:
    TITLE = "MINES // DEPTH"
    CONTROLS = "[←→↑↓] Курсор · [Space] Открыть · [c/x] Cash Out · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows (0=HUD, 1..5=5x5 grid, 6=status)
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.mines_count = 5
        self.bankroll = 1000
        self.bet = 100
        self.best = 1000
        self.score = 1000.0

        self.cur_r = 2
        self.cur_c = 2
        self.mines = set()
        self.revealed = set()
        self.round_state = "PLAYING"  # PLAYING | WON | BOOM
        self.round_t = 0.0
        self.boom_cell = None
        self.auto_step_t = 0.45

        self.hitstop_t = 0.0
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
        self._new_round()

    def _pf_mines(self):
        """Provably Fair Fisher-Yates shuffle committed before first tile reveal."""
        self.nonce += 1
        idxs = list(range(25))
        for i in range(24, 0, -1):
            msg = f"mines:{self.nonce}:{i}".encode()
            dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            v = int.from_bytes(dig[:8], "big")
            j = v % (i + 1)
            idxs[i], idxs[j] = idxs[j], idxs[i]
        return set(idxs[: self.mines_count])

    def _mult_for(self, k):
        if k <= 0:
            return 1.0
        m = 0.99
        for i in range(k):
            m *= (25.0 - i) / (25.0 - self.mines_count - i)
        return round(m, 2)

    def _new_round(self):
        if self.bankroll < self.bet:
            self.bankroll = 1000
        self.bankroll -= self.bet
        self.mines = self._pf_mines()
        self.revealed = set()
        self.round_state = "PLAYING"
        self.round_t = 0.0
        self.boom_cell = None
        self.cur_r, self.cur_c = 2, 2

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.48)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.0, 5.0),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, r, txt, rgb):
        self.popups.append([float(x), float(r), txt, 1.0, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self._new_round()

    def on_key(self, action):
        self._take_control()
        if self.round_state != "PLAYING":
            if action in ("action", "slow"):
                self._new_round()
                self.sfx.play("select")
            return
        if action == "left":
            self.cur_c = (self.cur_c - 1) % 5
            self.sfx.play("select")
        elif action == "right":
            self.cur_c = (self.cur_c + 1) % 5
            self.sfx.play("select")
        elif action == "jump":
            self.cur_r = (self.cur_r - 1) % 5
            self.sfx.play("select")
        elif action == "down":
            self.cur_r = (self.cur_r + 1) % 5
            self.sfx.play("select")
        elif action == "action":
            self._reveal(self.cur_r, self.cur_c, from_user=True)
        elif action == "slow":
            if self.revealed:
                self._cash_out(from_user=True)

    def _reveal(self, r, c, from_user=False):
        idx = r * 5 + c
        if idx in self.revealed or self.round_state != "PLAYING":
            return
        gx = 5 + c * 4
        gy = 1 + r
        if idx in self.mines:
            self.round_state = "BOOM"
            self.round_t = 0.0
            self.boom_cell = (r, c)
            self.hitstop_t = 0.055
            self.shake_t = 0.28
            self.shake_mag = 1.4
            self.border_flash = 0.30
            self.border_flash_col = 196
            self._sparks(gx, gy, 18, (255, 235, 160), (245, 35, 70))
            if from_user:
                self.sfx.play("crash")
                self._popup(gx + 8, 2.5, "MINE BOOM!", (255, 75, 105))
                if self.bankroll < self.bet:
                    self.crash_timer = 0.35
        else:
            self.revealed.add(idx)
            mult = self._mult_for(len(self.revealed))
            self.border_flash = 0.14
            self.border_flash_col = 82
            self._sparks(gx, gy, 8, (140, 255, 195), (30, 175, 115))
            if from_user:
                self.sfx.play("coin")
                self._popup(gx + 6, max(1.0, gy - 0.5), f"{mult:.2f}x!", (125, 255, 170))
            if len(self.revealed) >= 25 - self.mines_count:
                self._cash_out(from_user=from_user)

    def _cash_out(self, from_user=False):
        if not self.revealed or self.round_state != "PLAYING":
            return
        mult = self._mult_for(len(self.revealed))
        payout = int(round(self.bet * mult))
        self.bankroll += payout
        self.score = float(self.bankroll)
        self.round_state = "WON"
        self.round_t = 0.0
        self.border_flash = 0.28
        self.border_flash_col = 226
        self._sparks(self.w * 0.52, 3.0, 16, (255, 245, 150), (75, 245, 155))
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)
            self.sfx.play("win")
            self._popup(self.w * 0.55, 2.5, f"CASH +{payout - self.bet} CR!", (255, 235, 95))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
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
            [p[0], p[1] - dt * 0.9, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.round_state != "PLAYING":
            self.round_t += dt
            if self.round_t >= 1.65:
                self._new_round()
            return

        if self.auto_mode:
            self.auto_step_t -= dt
            if self.auto_step_t <= 0:
                self.auto_step_t = 0.42
                if len(self.revealed) >= 4:
                    self._cash_out(False)
                else:
                    opts = [(r, c) for r in range(5) for c in range(5) if (r * 5 + c) not in self.revealed]
                    if opts:
                        self.cur_r, self.cur_c = random.choice(opts)
                        self._reveal(self.cur_r, self.cur_c, False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [7, 9, 17 + r] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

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

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        pulse = 0.5 + 0.5 * math.sin(self.t * 9.0)
        grid_x0 = 4
        reveal_all = self.round_state != "PLAYING"

        # 5x5 TrueColor Crystal & Mine Grid (rows 1..5)
        for r in range(5):
            for c in range(5):
                idx = r * 5 + c
                cc = grid_x0 + c * 4
                rr = 1 + r
                sel = (r == self.cur_r and c == self.cur_c and self.round_state == "PLAYING")
                if idx in self.revealed:
                    add_glow(rr, cc + 1, (55, 245, 145), 1, 3, 0.30)
                    put(rr, cc, "[", (55, 185, 115), bg_override=(14, 42, 30))
                    put(rr, cc + 1, "◆", (135, 255, 185), bg_override=(14, 42, 30))
                    put(rr, cc + 2, "]", (55, 185, 115), bg_override=(14, 42, 30))
                elif reveal_all and idx in self.mines:
                    is_hit = self.boom_cell == (r, c)
                    add_glow(rr, cc + 1, (255, 45, 75), 1 if not is_hit else 2, 3 if not is_hit else 5, 0.48 if is_hit else 0.22)
                    bg = (75, 16, 26) if is_hit else (42, 14, 22)
                    put(rr, cc, "[", (255, 85, 105), bg_override=bg)
                    put(rr, cc + 1, "✕", (255, 240, 175) if is_hit else (255, 85, 105), bg_override=bg)
                    put(rr, cc + 2, "]", (255, 85, 105), bg_override=bg)
                elif sel:
                    sel_c = _lerp_rgb((85, 235, 255), (255, 235, 110), pulse)
                    add_glow(rr, cc + 1, sel_c, 1, 3, 0.28)
                    put(rr, cc, "▸", sel_c, bg_override=(22, 44, 68))
                    put(rr, cc + 1, "▪", (255, 255, 255), bg_override=(22, 44, 68))
                    put(rr, cc + 2, "◂", sel_c, bg_override=(22, 44, 68))
                else:
                    put(rr, cc, " ", (45, 58, 88), bg_override=(16, 20, 34))
                    put(rr, cc + 1, "▪", (85, 105, 145), bg_override=(16, 20, 34))
                    put(rr, cc + 2, " ", (45, 58, 88), bg_override=(16, 20, 34))

        # Live Casino Math & Odds Telemetry Panel (right side)
        px0 = grid_x0 + 23
        k = len(self.revealed)
        cur_m = self._mult_for(k)
        nxt_m = self._mult_for(k + 1) if k < 20 else cur_m
        surv = int(round(((25 - self.mines_count - k) / max(1, 25 - k)) * 100))
        payout = int(round(self.bet * cur_m)) if k > 0 else 0
        lines = [
            (f"GEMS {k:2d}/20  ·  MINES {self.mines_count}", (130, 215, 245)),
            (f"MULT {cur_m:5.2f}x  ->  NEXT {nxt_m:5.2f}x", (255, 235, 105)),
            (f"SAFE CHANCE: {surv:2d}%", (115, 250, 165) if surv >= 70 else (255, 165, 75)),
            (
                f"[c] CASH OUT {payout} CR (+{payout - self.bet})" if k > 0 and self.round_state == "PLAYING" else
                ("BOOM! [Space] NEW ROUND" if self.round_state == "BOOM" else
                 ("WIN! [Space] NEW ROUND" if self.round_state == "WON" else "[Space] REVEAL TILE")),
                (120, 255, 165) if (k > 0 and self.round_state == "PLAYING") or self.round_state == "WON" else
                ((255, 85, 105) if self.round_state == "BOOM" else (165, 185, 220)),
            ),
            (f"PF#{self.commit_short} · BET {self.bet} CR", (105, 125, 165)),
        ]
        for li, (txt, col) in enumerate(lines):
            for i, ch in enumerate(txt):
                if px0 + i < w - 1:
                    put(1 + li, px0 + i, ch, col, shake=False)

        # Sparks & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px))))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"MINES 5x5 · #{self.nonce}" if not self.auto_mode else "AUTO DEMO · MINES 5x5"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (115, 225, 250), shake=False)
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rhx + i, ch, (255, 230, 105), shake=False)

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

        # Bottom multiplier ladder progress bar
        fill = int(round((min(k, 10) / 10.0) * w))
        if not use_color:
            rows.append(("━" * fill) + ("─" * (w - fill)))
            return rows
        rail = []
        if fill > 0:
            rail.append(f"\x1b[38;2;95;250;165;48;2;14;34;24m{'━' * fill}")
        if fill < w:
            rail.append(f"\x1b[38;2;45;58;88;48;2;10;12;22m{'─' * (w - fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
