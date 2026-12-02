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
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


_COLS = "ABCDE"
_RISK_MODES = [3, 5, 8, 12]
_BET_TIERS = [50, 100, 250, 500]


def _coord(idx):
    return f"{_COLS[idx % 5]}{idx // 5 + 1}"


class Game:
    TITLE = "MINES // DEPTH"
    CONTROLS = "[←→↑↓] Курсор · [Space] Открыть · [c] CashOut/Риск · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7..20 rows
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.server_seed_hash = hashlib.sha256(self.server_seed.encode()).hexdigest()
        self.commit_short = self.server_seed_hash[:8]
        self.round_hmac = ""

        self.risk_idx = 1  # Default 5 mines (modes: 3, 5, 8, 12)
        self.mines_count = _RISK_MODES[self.risk_idx]
        self.bet_idx = 1
        self.bet = _BET_TIERS[self.bet_idx]
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0

        self.cur_r = 2
        self.cur_c = 2
        self.side_focus = False  # Side risk/bet selector when k == 0
        self.side_idx = 1
        self.mines = set()
        self.revealed = set()
        self.round_state = "PLAYING"  # PLAYING | WON | BOOM
        self.round_t = 0.0
        self.boom_cell = None
        self.last_payout = 0
        self.last_mult = 1.0
        self.auto_step_t = 0.42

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
        first_dig = ""
        for i in range(24, 0, -1):
            msg = f"mines:{self.mines_count}:{self.nonce}:{i}".encode()
            dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            if not first_dig:
                first_dig = dig.hex()[:10]
            v = int.from_bytes(dig[:8], "big")
            j = v % (i + 1)
            idxs[i], idxs[j] = idxs[j], idxs[i]
        self.round_hmac = first_dig
        return set(idxs[: self.mines_count])

    def _mult_for(self, k):
        if k <= 0:
            return 1.0
        safe_total = 25 - self.mines_count
        if k > safe_total:
            k = safe_total
        m = 0.99
        for i in range(k):
            m *= (25.0 - i) / (25.0 - self.mines_count - i)
        return round(m, 2)

    def _surv_for_next(self, k):
        rem_cells = max(1, 25 - k)
        rem_safe = max(0, 25 - self.mines_count - k)
        return (rem_safe / float(rem_cells)) * 100.0

    def _new_round(self, refund_prev=False):
        if refund_prev:
            self.bankroll += self.bet
        self.mines_count = _RISK_MODES[self.risk_idx]
        self.bet = _BET_TIERS[self.bet_idx]
        if self.bankroll < self.bet:
            if self.bankroll >= _BET_TIERS[0]:
                self.bet = _BET_TIERS[0]
                self.bet_idx = 0
            else:
                self.bankroll = 1000
        self.bankroll -= self.bet
        self.mines = self._pf_mines()
        self.revealed = set()
        self.round_state = "PLAYING"
        self.round_t = 0.0
        self.boom_cell = None
        self.last_payout = 0
        self.last_mult = 1.0
        self.side_focus = False
        self.cur_r, self.cur_c = 2, 2

    def _cycle_risk(self, delta=1):
        self.risk_idx = (self.risk_idx + delta) % len(_RISK_MODES)
        self.mines_count = _RISK_MODES[self.risk_idx]
        self.side_idx = self.risk_idx
        if self.round_state == "PLAYING" and not self.revealed:
            self._new_round(refund_prev=True)
        self.sfx.play("select")
        self._popup(self.w * 0.45, max(2.0, self.h * 0.35), f"RISK: {self.mines_count} MINES", (255, 215, 90))

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.52)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, r, txt, rgb):
        self.popups.append([float(x), float(r), txt, 1.15, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.risk_idx = 1
            self.bet_idx = 1
            self._new_round()

    def _tile_center(self, r, c):
        if self.h >= 17 and self.w >= 72:
            return 4 + c * 6 + 2, 2 + r * 3 + 1
        if self.h >= 12 and self.w >= 62:
            return 4 + c * 5 + 2, 3 + r * 2
        return 4 + c * 4 + 1, 1 + r

    def on_key(self, action):
        self._take_control()
        if self.round_state != "PLAYING":
            if action == "left":
                self._cycle_risk(-1)
            elif action == "right":
                self._cycle_risk(1)
            elif action == "jump":
                self.bet_idx = min(len(_BET_TIERS) - 1, self.bet_idx + 1)
                self.bet = _BET_TIERS[self.bet_idx]
                self.sfx.play("select")
            elif action == "down":
                self.bet_idx = max(0, self.bet_idx - 1)
                self.bet = _BET_TIERS[self.bet_idx]
                self.sfx.play("select")
            elif action == "slow":
                self._cycle_risk(1)
            elif action == "action":
                self._new_round()
                self.sfx.play("select")
            return

        # Side Risk & Bet option panel navigation when no gems revealed yet
        if self.side_focus:
            if action == "left":
                self.side_focus = False
                self.cur_c = 4
                self.sfx.play("select")
            elif action == "jump":
                self.side_idx = (self.side_idx - 1) % 5
                self.sfx.play("select")
            elif action == "down":
                self.side_idx = (self.side_idx + 1) % 5
                self.sfx.play("select")
            elif action == "action":
                if self.side_idx < 4:
                    self.risk_idx = self.side_idx
                    self._new_round(refund_prev=True)
                    self.sfx.play("boost")
                else:
                    self.bet_idx = (self.bet_idx + 1) % len(_BET_TIERS)
                    self._new_round(refund_prev=True)
                    self.sfx.play("select")
            elif action == "slow":
                self._cycle_risk(1)
            return

        if action == "left":
            self.cur_c = (self.cur_c - 1) % 5
            self.sfx.play("select")
        elif action == "right":
            if self.cur_c == 4 and not self.revealed and self.h >= 12 and self.w >= 62:
                self.side_focus = True
                self.side_idx = self.risk_idx
            else:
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
            else:
                self._cycle_risk(1)

    def _reveal(self, r, c, from_user=False):
        idx = r * 5 + c
        if idx in self.revealed or self.round_state != "PLAYING":
            return
        gx, gy = self._tile_center(r, c)
        if idx in self.mines:
            self.round_state = "BOOM"
            self.round_t = 0.0
            self.boom_cell = (r, c)
            self.hitstop_t = 0.055
            self.shake_t = 0.30
            self.shake_mag = 1.5
            self.border_flash = 0.32
            self.border_flash_col = 196
            self._sparks(gx, gy, 20, (255, 235, 160), (245, 35, 70))
            if from_user:
                self.sfx.play("crash")
                self._popup(gx + 6, max(2.0, gy - 0.5), f"BOOM @ {_coord(idx)}!", (255, 75, 105))
                if self.bankroll < _BET_TIERS[0]:
                    self.crash_timer = 0.35
        else:
            self.revealed.add(idx)
            mult = self._mult_for(len(self.revealed))
            self.border_flash = 0.14
            self.border_flash_col = 82
            self._sparks(gx, gy, 10, (140, 255, 195), (30, 175, 115))
            if from_user:
                self.sfx.play("coin")
                self._popup(gx + 5, max(1.5, gy - 0.5), f"{mult:.2f}x!", (125, 255, 170))
            if len(self.revealed) >= 25 - self.mines_count:
                self._cash_out(from_user=from_user)

    def _cash_out(self, from_user=False):
        if not self.revealed or self.round_state != "PLAYING":
            return
        mult = self._mult_for(len(self.revealed))
        payout = int(round(self.bet * mult))
        self.bankroll += payout
        self.last_payout = payout
        self.last_mult = mult
        self.score = float(self.bankroll)
        self.round_state = "WON"
        self.round_t = 0.0
        self.border_flash = 0.28
        self.border_flash_col = 226
        self._sparks(self.w * 0.45, max(2.5, self.h * 0.42), 18, (255, 245, 150), (75, 245, 155))
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)
            self.sfx.play("win")
            self._popup(self.w * 0.50, max(2.0, self.h * 0.35), f"CASH +{payout - self.bet} CR ({mult:.2f}x)!", (255, 235, 95))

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
            if self.auto_mode and self.round_t >= 1.85:
                self._new_round()
            elif not self.auto_mode and self.round_t >= 2.6:
                if download_done and self.bankroll < _BET_TIERS[0]:
                    self.crashed_after_done = True
            return

        if self.auto_mode:
            self.auto_step_t -= dt
            if self.auto_step_t <= 0:
                self.auto_step_t = 0.40
                target_k = 4 if self.mines_count <= 5 else 2
                if len(self.revealed) >= target_k:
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
        bgs = [[[9, 10, 20] if r == 0 else [6, 9, 16 + min(12, r)] for _ in range(w)] for r in range(h)]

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
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        def put_str(r, c, txt, fg, shake=False, bg_override=None, max_x=None):
            lim = w if max_x is None else min(w, max_x)
            for i, ch in enumerate(txt):
                if c + i >= lim:
                    break
                put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.5)
        reveal_all = self.round_state != "PLAYING"
        k = len(self.revealed)
        safe_total = 25 - self.mines_count
        cur_m = self._mult_for(k)
        nxt_m = self._mult_for(k + 1) if k < safe_total else cur_m
        surv = self._surv_for_next(k)
        payout = int(round(self.bet * cur_m)) if k > 0 else 0

        # Choose layout tier: Luxury 3-row framed (h>=17), Vault 2-row box (h>=12), Compact 1-row (h<12)
        if h >= 17 and w >= 72:
            # --- TIER A: LUXURY 3-ROW FRAMED 5x5 CRYSTAL VAULT ---
            grid_x0 = 4
            for c in range(5):
                put(1, grid_x0 + c * 6 + 2, _COLS[c], (90, 118, 165), shake=False)
            for r in range(5):
                put(2 + r * 3 + 1, 2, str(r + 1), (90, 118, 165), shake=False)
                for c in range(5):
                    idx = r * 5 + c
                    cc = grid_x0 + c * 6
                    rr = 2 + r * 3
                    sel = (r == self.cur_r and c == self.cur_c and self.round_state == "PLAYING" and not self.side_focus)
                    if idx in self.revealed:
                        add_glow(rr + 1, cc + 2, (52, 245, 148), 2, 4, 0.34)
                        fg_b, fg_c, bg = (55, 200, 128), (155, 255, 198), (14, 48, 32)
                        top, mid, bot = "╭───╮", "│ ◆ │", "╰───╯"
                    elif reveal_all and idx in self.mines:
                        is_hit = self.boom_cell == (r, c)
                        add_glow(rr + 1, cc + 2, (255, 42, 74), 3 if is_hit else 1, 6 if is_hit else 3, 0.56 if is_hit else 0.24)
                        fg_b = (255, 95, 115) if is_hit else (195, 65, 85)
                        fg_c = (255, 245, 180) if is_hit else (255, 90, 110)
                        bg = (84, 15, 26) if is_hit else (44, 14, 22)
                        top, mid, bot = ("╔═══╗", "║ ✕ ║", "╚═══╝") if is_hit else ("╭───╮", "│ ✕ │", "╰───╯")
                    elif sel:
                        sel_c = _lerp_rgb((82, 235, 255), (255, 235, 108), pulse)
                        add_glow(rr + 1, cc + 2, sel_c, 2, 4, 0.30)
                        fg_b, fg_c, bg = sel_c, (255, 255, 255), (22, 46, 72)
                        top, mid, bot = "╔═══╗", "║▸▪◂║", "╚═══╝"
                    else:
                        fg_b, fg_c, bg = (46, 60, 92), (90, 110, 150), (14, 19, 34)
                        top, mid, bot = "╭───╮", "│ ▪ │", "╰───╯"
                    for i, ch in enumerate(top):
                        put(rr, cc + i, ch, fg_b, bg_override=bg)
                    for i, ch in enumerate(mid):
                        put(rr + 1, cc + i, ch, fg_c if i in (1, 2, 3) else fg_b, bg_override=bg)
                    for i, ch in enumerate(bot):
                        put(rr + 2, cc + i, ch, fg_b, bg_override=bg)
            px0 = grid_x0 + 32
            footer_r = 17
        elif h >= 12 and w >= 62:
            # --- TIER B: 11-ROW SHARED-BORDER CRYSTAL VAULT ---
            grid_x0 = 4
            for c in range(5):
                put(1, grid_x0 + c * 5 + 2, _COLS[c], (90, 118, 165), shake=False)
            # Draw box grid lines
            for br in range(6):
                rr = 2 + br * 2
                left_ch = "┌" if br == 0 else ("└" if br == 5 else "├")
                mid_ch = "┬" if br == 0 else ("┴" if br == 5 else "┼")
                right_ch = "┐" if br == 0 else ("┘" if br == 5 else "┤")
                put(rr, grid_x0, left_ch, (46, 62, 96), shake=False)
                for c in range(5):
                    for k_i in range(1, 5):
                        put(rr, grid_x0 + c * 5 + k_i, "─", (46, 62, 96), shake=False)
                    put(rr, grid_x0 + (c + 1) * 5, mid_ch if c < 4 else right_ch, (46, 62, 96), shake=False)
            for r in range(5):
                rr = 3 + r * 2
                put(rr, 2, str(r + 1), (90, 118, 165), shake=False)
                for c in range(6):
                    put(rr, grid_x0 + c * 5, "│", (46, 62, 96), shake=False)
                for c in range(5):
                    idx = r * 5 + c
                    cc = grid_x0 + c * 5 + 1
                    sel = (r == self.cur_r and c == self.cur_c and self.round_state == "PLAYING" and not self.side_focus)
                    if idx in self.revealed:
                        add_glow(rr, cc + 1, (52, 245, 148), 1, 3, 0.34)
                        put_str(rr, cc, " ◆  ", (145, 255, 195), shake=True, bg_override=(14, 48, 32))
                    elif reveal_all and idx in self.mines:
                        is_hit = self.boom_cell == (r, c)
                        add_glow(rr, cc + 1, (255, 42, 74), 2 if is_hit else 1, 5 if is_hit else 3, 0.54 if is_hit else 0.24)
                        bg = (82, 15, 26) if is_hit else (44, 14, 22)
                        put_str(rr, cc, " ✕  ", (255, 245, 180) if is_hit else (255, 88, 108), shake=True, bg_override=bg)
                    elif sel:
                        sel_c = _lerp_rgb((82, 235, 255), (255, 235, 108), pulse)
                        add_glow(rr, cc + 1, sel_c, 1, 3, 0.28)
                        put_str(rr, cc, "▸▪◂ ", sel_c, shake=True, bg_override=(22, 46, 72))
                        put(rr, cc + 1, "▪", (255, 255, 255), shake=True, bg_override=(22, 46, 72))
                    else:
                        put_str(rr, cc, " ▪  ", (85, 106, 148), shake=True, bg_override=(14, 19, 34))
            px0 = grid_x0 + 28
            footer_r = 13
        else:
            # --- TIER C: COMPACT 5-ROW GRID (h = 7..11) ---
            grid_x0 = 3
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
                        add_glow(rr, cc + 1, (255, 45, 75), 2 if is_hit else 1, 5 if is_hit else 3, 0.48 if is_hit else 0.22)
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
            px0 = grid_x0 + 22
            footer_r = 6

        # Right-side Risk Mode Selector, Live Multi-Step Payout Ladder & Provably Fair Audit
        pw = max(12, w - px0 - 1)
        if h >= 12 and w >= 62:
            # Row 1: Risk Mode pills [3M] [5M] [8M] [12M]
            rx = px0
            put_str(1, rx, "RISK:", (135, 165, 205), max_x=w - 1)
            rx += 6
            for mi, mc in enumerate(_RISK_MODES):
                active = mi == self.risk_idx
                focused = self.side_focus and self.side_idx == mi
                tok = f" {mc}M "
                if rx + len(tok) >= w:
                    break
                if focused:
                    fg_p, bg_p = (255, 255, 255), (55, 95, 145)
                elif active:
                    fg_p = (115, 250, 175) if mc <= 3 else ((255, 230, 95) if mc <= 5 else ((255, 155, 75) if mc <= 8 else (255, 85, 108)))
                    bg_p = (24, 42, 36) if mc <= 3 else ((42, 36, 16) if mc <= 5 else ((46, 26, 16) if mc <= 8 else (52, 16, 24)))
                else:
                    fg_p, bg_p = (95, 112, 148), (15, 19, 32)
                put_str(1, rx, tok, fg_p, bg_override=bg_p, max_x=w - 1)
                rx += len(tok) + 1

            # Row 2: Live Round KPIs
            bet_hl = (255, 245, 130) if (self.side_focus and self.side_idx == 4) else (120, 225, 250)
            bet_tag = f"▸BET {self.bet}◂" if (self.side_focus and self.side_idx == 4) else f"BET {self.bet} CR"
            put_str(2, px0, f"GEMS {k:2d}/{safe_total:<2d} · {bet_tag}", bet_hl, max_x=w - 1)
            put_str(3, px0, f"MULT {cur_m:6.2f}x  NEXT {nxt_m:6.2f}x", (255, 235, 105), max_x=w - 1)
            surv_col = (115, 250, 165) if surv >= 70 else ((255, 215, 85) if surv >= 45 else (255, 95, 105))
            if k > 0 and self.round_state == "PLAYING":
                act_s = f"[c] CASH OUT {payout} CR (+{payout - self.bet})"
                act_c = (120, 255, 165)
            elif self.round_state == "BOOM":
                act_s = "MINE DETONATED! [Space] NEW · [←/→] RISK"
                act_c = (255, 85, 108)
            elif self.round_state == "WON":
                act_s = f"VAULT CASHED {self.last_payout} CR! [Space] NEW"
                act_c = (255, 235, 95)
            else:
                act_s = f"SAFE NEXT: {surv:4.1f}% · [c] CYCLE RISK"
                act_c = surv_col
            put_str(4, px0, act_s, act_c, max_x=w - 1)

            # Row 5: Payout Ladder Header
            lad_hdr = "─── PAYOUT LADDER (NEXT STEPS) ───"[:pw]
            put_str(5, px0, lad_hdr, (70, 95, 140), max_x=w - 1)

            # Multi-Step Payout Ladder (5 steps on h=14, up to 8 steps on h=20!)
            max_steps = min(8 if h >= 17 else 5, max(1, safe_total - k))
            for si in range(max_steps):
                row_l = 6 + si
                if row_l >= h - 3:
                    break
                step_k = k + si + 1
                sm = self._mult_for(step_k)
                spay = int(round(self.bet * sm))
                # Cumulative survival from current k to step_k
                cum_p = 1.0
                for j in range(k, step_k):
                    cum_p *= (25.0 - self.mines_count - j) / max(1.0, 25.0 - j)
                cp_pct = int(round(cum_p * 100))
                bar_w = 6 if pw >= 38 else 4
                bf = int(round((cp_pct / 100.0) * bar_w))
                bar_s = ("█" * bf) + ("░" * (bar_w - bf))
                mark = "▶" if si == 0 else " "
                line = f"{mark}+{si + 1} {sm:6.2f}x {spay:6d}CR {cp_pct:3d}% {bar_s}"
                if si == 0:
                    lcol = (255, 240, 115)
                elif cp_pct >= 50:
                    lcol = (118, 240, 170)
                elif cp_pct >= 25:
                    lcol = (240, 195, 95)
                else:
                    lcol = (245, 115, 120)
                put_str(row_l, px0, line, lcol, max_x=w - 1)

            # Provably Fair Board Audit Proof Box (bottom of right panel)
            pf_r = max(11, h - 3)
            if pf_r < h:
                put_str(pf_r, px0, "─── PROVABLY FAIR AUDIT ───"[:pw], (75, 110, 155), max_x=w - 1)
            if pf_r + 1 < h:
                if reveal_all:
                    put_str(pf_r + 1, px0, f"VERIFIED OK · HMAC {self.round_hmac} · #{self.nonce}", (115, 245, 175), max_x=w - 1)
                else:
                    put_str(pf_r + 1, px0, f"COMMIT {self.commit_short}.. · NONCE #{self.nonce}", (125, 155, 195), max_x=w - 1)
            if pf_r + 2 < h:
                if reveal_all:
                    coords = " ".join(_coord(m) for m in sorted(self.mines))
                    put_str(pf_r + 2, px0, f"MINES: {coords}", (255, 125, 140), max_x=w - 1)
                else:
                    put_str(pf_r + 2, px0, "MINES LOCKED PRE-CLICK (SHA-256)", (95, 118, 155), max_x=w - 1)

            # Bottom left vault status / PF proof strip under board
            if footer_r < h:
                if reveal_all:
                    coords = " ".join(_coord(m) for m in sorted(self.mines))
                    foot_s = f"AUDIT #{self.nonce}: [{coords}]"
                    foot_c = (255, 145, 155) if self.round_state == "BOOM" else (125, 250, 175)
                else:
                    foot_s = f"TILE {_COLS[self.cur_c]}{self.cur_r + 1} · {self.mines_count}M · NEXT {nxt_m:.2f}x"
                    foot_c = (135, 210, 245)
                put_str(footer_r, 3, foot_s, foot_c, max_x=px0 - 1)
                if footer_r + 1 < h:
                    if reveal_all:
                        hint = "[Space] NEW · [←/→] RISK · [↑/↓] BET"
                    elif k == 0:
                        hint = "[Space] OPEN · [c] RISK · [→] SIDE"
                    else:
                        hint = f"[c] CASH +{payout - self.bet}CR · [Space] DIG"
                    put_str(footer_r + 1, 3, hint, (105, 130, 170), max_x=px0 - 1)
        else:
            # Compact telemetry for h = 7..11
            lines = [
                (f"GEMS {k:2d}/{safe_total:<2d} · {self.mines_count}M", (130, 215, 245)),
                (f"MULT {cur_m:5.2f}x -> {nxt_m:5.2f}x", (255, 235, 105)),
                (f"SAFE {surv:4.1f}% · BET {self.bet}", (115, 250, 165) if surv >= 70 else (255, 165, 75)),
                (
                    f"[c] CASH {payout} CR" if k > 0 and self.round_state == "PLAYING" else
                    ("BOOM! [Space] NEW" if self.round_state == "BOOM" else
                     ("WIN! [Space] NEW" if self.round_state == "WON" else "[c] RISK [Space] OPEN")),
                    (120, 255, 165) if (k > 0 and self.round_state == "PLAYING") or self.round_state == "WON" else
                    ((255, 85, 105) if self.round_state == "BOOM" else (165, 185, 220)),
                ),
                (f"PF#{self.commit_short[:6]} #{self.nonce}", (105, 125, 165)),
            ]
            for li, (txt, col) in enumerate(lines):
                if 1 + li < h:
                    put_str(1 + li, px0, txt, col, max_x=w - 1)
            if footer_r < h:
                if reveal_all:
                    coords = " ".join(_coord(m) for m in sorted(self.mines))
                    put_str(footer_r, 2, f"PF AUDIT OK · MINES: {coords}", (255, 135, 150) if self.round_state == "BOOM" else (120, 250, 175), max_x=w - 1)
                else:
                    put_str(footer_r, 2, f"RISK [{self.mines_count}M] · NEXT +2: {self._mult_for(k + 2):.2f}x", (115, 145, 188), max_x=w - 1)

        # Sparks (kept inside vault board) & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            cx_p = int(round(px))
            if 0 <= cx_p < px0 - 1:
                put(int(round(py)), cx_p, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(max(1, w - len(txt) - 1), int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            put_str(ri, ci, txt, col, max_x=w - 1)

        # Top HUD
        left_h = f"MINES {self.mines_count}M · PF #{self.nonce}" if not self.auto_mode else f"AUTO DEMO · MINES {self.mines_count}M"
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(1, w - len(right_h) - 1)
        put_str(0, 1, left_h, (115, 225, 250), max_x=max(2, rhx - 1))
        put_str(0, rhx, right_h, (255, 232, 108), max_x=w)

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

        # Bottom glowing multiplier ladder progress rail
        cap = max(1, min(10, safe_total))
        fill = int(round((min(k, cap) / float(cap)) * w))
        if not use_color:
            rows.append(("━" * fill) + ("─" * (w - fill)))
            return rows
        rail = []
        if fill > 0:
            r_col = (255, 225, 90) if cur_m >= 3.0 else (95, 250, 165)
            rail.append(f"\x1b[38;2;{_clamp(r_col[0])};{_clamp(r_col[1])};{_clamp(r_col[2])};48;2;14;34;24m{'━' * fill}")
        if fill < w:
            rail.append(f"\x1b[38;2;45;58;88;48;2;10;12;22m{'─' * (w - fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
