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


MAX_FLOORS = 10


class Game:
    TITLE = "TOWER CLIMB"
    CONTROLS = "[←/→] Колонка · [Space] Шаг · [c/x] Cash Out · [↑/↓] Ставка · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales: 6 scrolling floors at h=7, full 10-floor skyscraper at h>=12!
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-tower"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.bet_tiers = (50, 100, 250, 500)
        self.bet_idx = 1
        self.active_bet = 100
        self.best = 1000
        self.score = 1000.0

        self.traps = []
        self.picks = []
        self.cur_floor = 0
        self.cur_col = 1
        self.state = "CLIMB"  # CLIMB | WON | TRAP
        self.state_t = 0.0
        self.boom_pos = None
        self.run_history = []  # [(floors_cleared, mult, won_bool)]
        self.auto_cd = 0.52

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
        self._new_tower()

    @staticmethod
    def _mult_for(k):
        if k <= 0:
            return 1.00
        # Exact formula: floor((3/2)^k * 0.99, 2dp) -> 1.48, 2.22, 3.34, 5.01, 7.51, 11.27...
        return math.floor(((1.5 ** k) * 0.99) * 100.0) / 100.0

    def _layout(self):
        # Dynamic tower layout: shows all 10 floors vertically when h >= 12!
        if self.h >= 12:
            vis = MAX_FLOORS
            bot_r = min(self.h - 2, 2 + MAX_FLOORS + max(0, (self.h - 14) // 2))
            has_crown = True
        else:
            vis = max(5, min(MAX_FLOORS, self.h - 1))
            bot_r = self.h - 1
            has_crown = False
        tile_w = 7 if self.w >= 76 else 5
        tile_gap = 2 if self.w >= 86 else 1
        col_x0 = 13 if self.w >= 70 else 12
        div_x = col_x0 + 3 * tile_w + 2 * tile_gap + 2
        return vis, bot_r, has_crown, tile_w, tile_gap, col_x0, div_x

    def _base_floor(self):
        vis, _, _, _, _, _, _ = self._layout()
        if vis >= MAX_FLOORS:
            return 0
        return max(0, min(MAX_FLOORS - vis, self.cur_floor - (vis // 2)))

    def _tile_screen_rc(self, floor_idx, col_idx):
        _, bot_r, _, tile_w, tile_gap, col_x0, _ = self._layout()
        base = self._base_floor()
        rr = bot_r - (floor_idx - base)
        cc = col_x0 + col_idx * (tile_w + tile_gap)
        return rr, cc

    def _pf_traps(self):
        """Unbiased rejection-sampled HMAC-SHA256 trap layout committed before climb."""
        self.nonce += 1
        traps = []
        limit = (1 << 64) - ((1 << 64) % 3)
        for fl in range(MAX_FLOORS):
            cursor = 0
            while True:
                msg = f"{self.client_seed}:{self.nonce}:{fl}:{cursor}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:8], "big")
                if v < limit:
                    traps.append(v % 3)
                    break
                cursor += 1
        return traps

    def _new_tower(self):
        bet = self.bet_tiers[self.bet_idx]
        if self.bankroll < bet:
            self.bankroll = 1000
        self.active_bet = min(self.bankroll, bet)
        self.bankroll -= self.active_bet
        self.traps = self._pf_traps()
        self.picks = []
        self.cur_floor = 0
        self.cur_col = 1
        self.state = "CLIMB"
        self.state_t = 0.0
        self.boom_pos = None

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.52)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-15.0, 15.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 1.10, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.run_history.clear()
            self._new_tower()

    def _climb_tile(self, col_idx, from_user=False, download_done=False):
        if self.state != "CLIMB":
            return
        fl = self.cur_floor
        rr, cc = self._tile_screen_rc(fl, col_idx)
        _, _, _, tile_w, _, _, _ = self._layout()
        mid_c = cc + tile_w // 2
        if col_idx == self.traps[fl]:
            self.state = "TRAP"
            self.state_t = 0.0
            self.boom_pos = (fl, col_idx)
            self.run_history.insert(0, (fl + 1, self._mult_for(fl + 1), False))
            self.run_history = self.run_history[:8]
            self.hitstop_t = 0.055
            self.shake_t = 0.28
            self.shake_mag = 1.5
            self.border_flash = 0.30
            self.border_flash_col = 196
            self._sparks(mid_c, max(1, min(self.h - 1, rr)), 22, (255, 240, 165), (245, 32, 68))
            if from_user:
                self.sfx.play("crash")
                self._popup(mid_c + 2, max(1.5, rr - 0.5), "TRAP BOOM!", (255, 75, 100))
                if self.bankroll < self.bet_tiers[0]:
                    self.crash_timer = 0.35
                    if download_done:
                        self.crashed_after_done = True
        else:
            self.picks.append(col_idx)
            self.cur_floor += 1
            mult = self._mult_for(self.cur_floor)
            self.border_flash = 0.16
            self.border_flash_col = 82
            self._sparks(mid_c, max(1, min(self.h - 1, rr)), 12, (135, 255, 185), (35, 195, 130))
            if from_user:
                self.sfx.play("coin")
                self._popup(mid_c + 2, max(1.2, rr - 0.5), f"{mult:.2f}x!", (125, 255, 175))
            if self.cur_floor >= MAX_FLOORS:
                self._cash_out(from_user=from_user)

    def _cash_out(self, from_user=False):
        if self.cur_floor <= 0 or self.state != "CLIMB":
            return
        mult = self._mult_for(self.cur_floor)
        payout = int(round(self.active_bet * mult))
        profit = payout - self.active_bet
        self.bankroll += payout
        self.score = float(self.bankroll)
        self.state = "WON"
        self.state_t = 0.0
        self.run_history.insert(0, (self.cur_floor, mult, True))
        self.run_history = self.run_history[:8]
        self.border_flash = 0.32
        self.border_flash_col = 226
        self._sparks(self.w * 0.42, max(2.0, self.h * 0.42), 20, (255, 248, 150), (85, 245, 160))
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)
            self.sfx.play("win")
            self._popup(self.w * 0.45, max(2.0, self.h * 0.35), f"CASH {mult:.2f}x (+{profit} CR)!", (255, 235, 95))

    def on_key(self, action):
        self._take_control()
        if self.state != "CLIMB":
            if action in ("action", "slow"):
                self._new_tower()
                self.sfx.play("select")
            elif action == "jump":
                self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
                self.sfx.play("select")
            elif action == "down":
                self.bet_idx = max(0, self.bet_idx - 1)
                self.sfx.play("select")
            return
        if action == "left":
            self.cur_col = (self.cur_col - 1) % 3
            self.sfx.play("select")
        elif action == "right":
            self.cur_col = (self.cur_col + 1) % 3
            self.sfx.play("select")
        elif action == "jump":
            if self.cur_floor == 0:
                self.bankroll += self.active_bet
                self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
                self.active_bet = min(self.bankroll, self.bet_tiers[self.bet_idx])
                self.bankroll -= self.active_bet
                self.sfx.play("select")
        elif action == "down":
            if self.cur_floor == 0:
                self.bankroll += self.active_bet
                self.bet_idx = max(0, self.bet_idx - 1)
                self.active_bet = min(self.bankroll, self.bet_tiers[self.bet_idx])
                self.bankroll -= self.active_bet
                self.sfx.play("select")
        elif action == "action":
            self._climb_tile(self.cur_col, from_user=True)
        elif action == "slow":
            if self.cur_floor > 0:
                self._cash_out(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.85, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.state != "CLIMB":
            self.state_t += dt
            if self.state_t >= 1.55:
                self._new_tower()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.auto_cd = 0.48
                target_fl = 5 if self.h >= 12 else 4
                if self.cur_floor >= target_fl:
                    self._cash_out(False)
                else:
                    self.cur_col = random.randint(0, 2)
                    self._climb_tile(self.cur_col, from_user=False, download_done=download_done)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [7, 9, 16 + min(10, r)] for _ in range(w)] for r in range(h)]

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.5)
        vis, bot_r, has_crown, tile_w, tile_gap, col_x0, div_x = self._layout()
        base_f = self._base_floor()
        reveal_traps = self.state != "CLIMB"
        tower_span = 3 * tile_w + 2 * tile_gap

        # Summit beacon crown & base foundation on tall viewports (h >= 12)!
        top_fl_r = bot_r - (vis - 1)
        if has_crown and top_fl_r >= 2:
            crown_r = top_fl_r - 1
            crown_s = f"▲ SUMMIT {self._mult_for(MAX_FLOORS):.2f}x ▲"
            cx0 = col_x0 + max(0, (tower_span - len(crown_s)) // 2)
            ccol = _lerp_rgb((255, 200, 70), (255, 250, 165), pulse)
            add_glow(crown_r, col_x0 + tower_span // 2, ccol, 1, 6, 0.30)
            for i, ch in enumerate(crown_s):
                put(crown_r, cx0 + i, ch, ccol, shake=False)
            if crown_r >= 3:
                spire = "╱───✦───╲"
                sx = col_x0 + max(0, (tower_span - len(spire)) // 2)
                for i, ch in enumerate(spire):
                    put(crown_r - 1, sx + i, ch, (110, 155, 225), shake=False)
        if bot_r + 1 < h:
            base_s = "═" * tower_span
            for i, ch in enumerate(base_s):
                put(bot_r + 1, col_x0 + i, ch, (68, 92, 138), shake=False)

        # Render visible tower floors (6 scrolling at h=7, ALL 10 at h>=12!)
        for vis_i in range(vis):
            fl = base_f + vis_i
            rr = bot_r - vis_i
            if rr < 1 or rr >= h:
                continue
            fm = self._mult_for(fl + 1)
            is_active = (fl == self.cur_floor and self.state == "CLIMB")
            is_cleared = fl < self.cur_floor

            fl_lbl = f"F{fl+1:<2d} {fm:5.2f}x" if col_x0 >= 13 else f"F{fl+1:<2d}{fm:5.2f}x"
            fl_col = (
                (255, 235, 95) if is_active else
                ((110, 245, 165) if is_cleared else (78, 96, 134))
            )
            for i, ch in enumerate(fl_lbl):
                put(rr, 1 + i, ch, fl_col, shake=False)

            for col in range(3):
                cc = col_x0 + col * (tile_w + tile_gap)
                is_trap = (col == self.traps[fl])
                is_boom = (self.boom_pos == (fl, col))
                wide = tile_w >= 7
                if is_cleared:
                    picked = (col == self.picks[fl])
                    if picked:
                        add_glow(rr, cc + tile_w // 2, (55, 245, 145), 1, 3, 0.30)
                        tile = "[  ◆  ]" if wide else "[ ◆ ]"
                        fg, bg = (135, 255, 185), (14, 42, 30)
                    elif is_trap:
                        tile = "   ✕   " if wide else "  ✕  "
                        fg, bg = (185, 65, 85), (26, 12, 18)
                    else:
                        tile = "   ·   " if wide else "  ·  "
                        fg, bg = (65, 95, 110), (12, 18, 28)
                elif is_boom:
                    add_glow(rr, cc + tile_w // 2, (255, 45, 75), 2, 5, 0.54)
                    tile = "[  ✕  ]" if wide else "[ ✕ ]"
                    fg, bg = (255, 240, 175), (82, 16, 26)
                elif reveal_traps and is_trap:
                    add_glow(rr, cc + tile_w // 2, (255, 55, 85), 1, 3, 0.24)
                    tile = "[  ✕  ]" if wide else "[ ✕ ]"
                    fg, bg = (255, 85, 105), (44, 14, 22)
                elif is_active and col == self.cur_col:
                    sel_c = _lerp_rgb((85, 235, 255), (255, 235, 105), pulse)
                    add_glow(rr, cc + tile_w // 2, sel_c, 1, 4, 0.34)
                    tile = "▸  ▲  ◂" if wide else "▸ ▲ ◂"
                    fg, bg = sel_c, (22, 46, 70)
                elif is_active:
                    tile = "[  ?  ]" if wide else "[ ? ]"
                    fg, bg = (150, 185, 225), (18, 26, 44)
                else:
                    tile = "   ▪   " if wide else "  ▪  "
                    fg, bg = (72, 90, 125), (14, 18, 30)

                for i, ch in enumerate(tile):
                    put(rr, cc + i, ch, fg, bg_override=bg)

        # Right Telemetry, Provably Fair Proof & Climb History Panel
        for r in range(1, h):
            put(r, div_x, "│", (38, 50, 82), shake=False)
        px0 = div_x + 2
        cur_m = self._mult_for(self.cur_floor)
        nxt_m = self._mult_for(min(MAX_FLOORS, self.cur_floor + 1))
        payout = int(round(self.active_bet * cur_m)) if self.cur_floor > 0 else 0
        if self.state == "TRAP":
            act_s, act_c = "TRAP! [Space] NEW", (255, 85, 105)
        elif self.state == "WON":
            act_s, act_c = "CASHED! [Space] NEW", (120, 255, 165)
        elif self.cur_floor > 0:
            act_s, act_c = f"[c] CASH {payout} CR", (120, 255, 165)
        else:
            act_s, act_c = "[Space] CLIMB UP", (255, 230, 105)

        panel = [
            (f"FLOOR {self.cur_floor:2d}/{MAX_FLOORS} · 2/3 SAFE", (125, 220, 250)),
            (f"CUR {cur_m:5.2f}x -> {nxt_m:5.2f}x", (255, 235, 105)),
            (f"BET {self.active_bet:4d} CR [↑/↓]", (115, 215, 245)),
            (f"WIN {payout - self.active_bet:+5d} CR" if payout > 0 else "3 COLS · 1 PF TRAP", (120, 255, 165) if payout > 0 else (140, 160, 195)),
            (act_s, act_c),
            (f"PF#{self.commit_short} · 99% RTP", (105, 125, 165)),
        ]
        if h >= 11:
            sep = "─" * max(8, w - px0 - 1)
            panel.extend([
                (sep, (40, 52, 82)),
                ("FORMULA: (3/2)^k*0.99", (115, 165, 215)),
                (f"SUMMIT PAY: {int(round(self.active_bet * self._mult_for(MAX_FLOORS)))} CR", (255, 225, 95)),
                (sep, (40, 52, 82)),
                ("RECENT CLIMBS:", (125, 215, 250)),
            ])
            if not self.run_history:
                panel.append((" (climbing tower...)", (85, 105, 140)))
            else:
                for rf, rm, rwon in self.run_history[: max(1, h - 12)]:
                    if rwon:
                        panel.append((f" ◆ FL {rf:2d}  CASH {rm:5.2f}x", (115, 250, 165)))
                    else:
                        panel.append((f" ✕ FL {rf:2d}  TRAP ({rm:4.2f}x)", (255, 90, 110)))

        for pi, (ptxt, pcol) in enumerate(panel):
            if 1 + pi < h:
                for i, ch in enumerate(ptxt):
                    if px0 + i < w:
                        put(1 + pi, px0 + i, ch, pcol, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"TOWER PF#{self.commit_short} #{self.nonce}" if not self.auto_mode else "AUTO DEMO · TOWER CLIMB"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (115, 225, 250), shake=False)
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

        # Bottom altitude ladder progress bar across 10 floors
        fill = int(round((self.cur_floor / float(MAX_FLOORS)) * w))
        rail = []
        for i in range(w):
            if i < fill:
                frac = i / float(max(1, w - 1))
                fg = _lerp_rgb((85, 245, 165), (255, 230, 85), frac)
                rail.append(("━", fg, (16, 36, 26)))
            else:
                rail.append(("─", (45, 58, 88), (10, 12, 22)))
        if not use_color:
            rows.append("".join(ch for ch, _, _ in rail))
            return rows
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in rail:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
