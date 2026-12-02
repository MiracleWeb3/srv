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


# Paying symbols for Match-3 lottery ticket (~93.0% calibrated prize pool RTP)
_SYMBOLS = {
    "7": (25, (255, 235, 85), (58, 42, 12), "JACKPOT"),
    "★": (10, (255, 95, 225), (50, 16, 46), "MEGA"),
    "◆": (5, (95, 255, 175), (14, 44, 30), "GEM"),
    "♣": (2, (95, 225, 255), (14, 38, 52), "CLOVER"),
    "✕": (0, (145, 105, 125), (26, 18, 26), "BLANK"),
}
_PAY_KEYS = ("7", "★", "◆", "♣")


class Game:
    TITLE = "SCRATCH TTY"
    CONTROLS = "[←→↑↓] Монета · [Space] Стереть · [c/x] Всё/Новая · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales: 1-row tiles at h=7, 2-row at h=12..15, luxury 3-row framed foil at h>=16!
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-scratch"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.card_cost = 100
        self.best = 1000
        self.score = 1000.0
        self.cards_played = 0
        self.cards_won = 0
        self.best_hit = 0

        self.cur_r = 1
        self.cur_c = 1
        self.grid = [["✕"] * 3 for _ in range(3)]
        self.scratched = [[False] * 3 for _ in range(3)]
        self.scratch_fx = [[0.0] * 3 for _ in range(3)]
        self.win_sym = None
        self.win_mult = 0
        self.settled = False
        self.done_t = 0.0
        self.status_txt = "SCRATCH 3 MATCHING SYMBOLS TO WIN!"
        self.status_rgb = (130, 225, 250)

        self.auto_cd = 0.36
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

        self._new_card()

    def _card_layout(self):
        # Dynamic luxury 3x3 foil ticket geometry!
        if self.h >= 16:
            cell_h = 3
            sep_h = 1
            card_top = max(2, (self.h - 14) // 2 + 1)
        elif self.h >= 11:
            cell_h = 2
            sep_h = 1
            card_top = max(1, (self.h - 11) // 2 + 1)
        else:
            cell_h = 1
            sep_h = 0
            card_top = 1
        cell_w = 11 if self.w >= 84 else (9 if self.w >= 68 else 7)
        card_x0 = 4 if self.w >= 72 else 3
        card_total_w = 3 * cell_w + 4
        return cell_w, cell_h, sep_h, card_x0, card_top, card_total_w

    def _cell_center(self, r, c):
        cell_w, cell_h, sep_h, card_x0, card_top, _ = self._card_layout()
        gx = card_x0 + 1 + c * (cell_w + 1) + cell_w // 2
        gy = card_top + 1 + r * (cell_h + sep_h) + cell_h // 2
        return gx, gy

    def _pf_rng(self):
        self.nonce += 1
        dig = hmac.new(
            self.server_seed.encode(),
            f"{self.client_seed}:{self.nonce}".encode(),
            hashlib.sha256,
        ).digest()
        return random.Random(int.from_bytes(dig[:8], "big"))

    def _new_card(self):
        if self.bankroll < self.card_cost:
            self.bankroll = 1000
        self.bankroll -= self.card_cost
        self.cards_played += 1
        rng = self._pf_rng()

        # Calibrated pre-determined lottery prize pool (~93.0% RTP)
        roll = rng.random()
        if roll < 0.008:
            win_s = "7"
        elif roll < 0.028:
            win_s = "★"
        elif roll < 0.078:
            win_s = "◆"
        elif roll < 0.218:
            win_s = "♣"
        else:
            win_s = None

        counts = {k: 0 for k in _PAY_KEYS}
        cells = []
        if win_s is not None:
            cells.extend([win_s, win_s, win_s])
            counts[win_s] = 3
        while len(cells) < 9:
            cand = rng.choice(("7", "★", "◆", "♣", "✕", "✕"))
            if cand == "✕":
                cells.append("✕")
            elif cand != win_s and counts[cand] < 2:
                cells.append(cand)
                counts[cand] += 1
        rng.shuffle(cells)

        self.grid = [[cells[r * 3 + c] for c in range(3)] for r in range(3)]
        self.scratched = [[False] * 3 for _ in range(3)]
        self.scratch_fx = [[0.0] * 3 for _ in range(3)]
        self.win_sym = None
        self.win_mult = 0
        self.settled = False
        self.done_t = 0.0
        self.status_txt = f"CARD #{self.nonce} ({self.card_cost} CR) · [Space] SCRATCH · [c/x] ALL"
        self.status_rgb = (135, 225, 250)

    def _foil_dust(self, x, y, count=10):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.55)
            self.particles.append([
                x + random.uniform(-2.2, 2.2),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-10.0, 10.0),
                random.uniform(-2.5, 5.0),
                random.choice(["▒", "░", "·", "°"]),
                ttl,
                ttl,
                (232, 240, 252),
                (95, 108, 132),
            ])

    def _fireworks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.60)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 5.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 1.15, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.cards_played = 0
            self.cards_won = 0
            self.best_hit = 0
            self._new_card()

    def _check_card_completion(self, from_user=False, download_done=False):
        if self.settled:
            return
        rev_counts = {}
        rev_total = 0
        for r in range(3):
            for c in range(3):
                if self.scratched[r][c]:
                    rev_total += 1
                    sym = self.grid[r][c]
                    rev_counts[sym] = rev_counts.get(sym, 0) + 1

        cx_mid, cy_mid = self._cell_center(1, 1)
        for sym in _PAY_KEYS:
            if rev_counts.get(sym, 0) >= 3:
                mult, rgb, _, _ = _SYMBOLS[sym]
                payout = self.card_cost * mult
                self.win_sym = sym
                self.win_mult = mult
                self.settled = True
                self.done_t = 0.0
                self.cards_won += 1
                self.best_hit = max(self.best_hit, payout)
                self.bankroll += payout
                self.score = float(self.bankroll)
                self.border_flash = 0.36
                self.border_flash_col = 226 if mult >= 10 else 82
                self.shake_t = 0.26
                self.shake_mag = 1.4 if mult >= 10 else 1.0
                self._fireworks(cx_mid, cy_mid, 26, (255, 250, 165), rgb)
                self.status_txt = f"JACKPOT {sym}-{sym}-{sym} ({mult}x)! +{payout} CR · [Space] NEW CARD"
                self.status_rgb = (255, 235, 95) if mult >= 10 else (120, 255, 165)
                if not self.auto_mode:
                    self.best = max(self.best, self.bankroll)
                    if from_user:
                        self.sfx.play("win")
                    self._popup(cx_mid, max(2.0, cy_mid - 1.0), f"{mult}x WIN! +{payout}", rgb)
                return

        if rev_total >= 9:
            self.settled = True
            self.done_t = 0.0
            self.score = float(self.bankroll)
            self.border_flash = 0.16
            self.border_flash_col = 196
            self.status_txt = "NO MATCH 3 THIS CARD · [Space/c] NEW CARD"
            self.status_rgb = (255, 115, 130)
            if from_user and not self.auto_mode:
                self.sfx.play("select")
                if download_done and self.bankroll < self.card_cost:
                    self.crashed_after_done = True

    def _scratch_cell(self, r, c, from_user=False, download_done=False):
        if self.scratched[r][c]:
            return False
        self.scratched[r][c] = True
        self.scratch_fx[r][c] = 1.0
        gx, gy = self._cell_center(r, c)
        self._foil_dust(gx, gy, count=11)
        sym = self.grid[r][c]
        if sym != "✕":
            self._fireworks(gx, gy, 6, (255, 248, 175), _SYMBOLS[sym][1])
        if from_user:
            self.sfx.play("coin" if sym != "✕" else "slash")
        self._check_card_completion(from_user=from_user, download_done=download_done)
        return True

    def _scratch_all(self, from_user=False, download_done=False):
        any_left = False
        for r in range(3):
            for c in range(3):
                if not self.scratched[r][c]:
                    any_left = True
                    self.scratched[r][c] = True
                    self.scratch_fx[r][c] = 1.0
                    gx, gy = self._cell_center(r, c)
                    self._foil_dust(gx, gy, count=6)
        if any_left:
            if from_user:
                self.sfx.play("boost")
            self._check_card_completion(from_user=from_user, download_done=download_done)
        else:
            self._new_card()
            if from_user:
                self.sfx.play("select")

    def on_key(self, action):
        self._take_control()
        if action == "left":
            self.cur_c = (self.cur_c - 1) % 3
            self.sfx.play("select")
        elif action == "right":
            self.cur_c = (self.cur_c + 1) % 3
            self.sfx.play("select")
        elif action == "jump":
            self.cur_r = (self.cur_r - 1) % 3
            self.sfx.play("select")
        elif action == "down":
            self.cur_r = (self.cur_r + 1) % 3
            self.sfx.play("select")
        elif action == "action":
            if self.settled:
                self._new_card()
                self.sfx.play("select")
            else:
                self._scratch_cell(self.cur_r, self.cur_c, from_user=True)
        elif action == "slow":
            if self.settled:
                self._new_card()
                self.sfx.play("select")
            else:
                self._scratch_all(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        for r in range(3):
            for c in range(3):
                if self.scratch_fx[r][c] > 0.0:
                    self.scratch_fx[r][c] = max(0.0, self.scratch_fx[r][c] - dt * 5.0)

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] + 8.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.85, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.settled:
            self.done_t += dt
            if self.win_sym and random.random() < dt * 5.5:
                gx, gy = self._cell_center(random.randint(0, 2), random.randint(0, 2))
                self._fireworks(gx, gy, 5, (255, 245, 145), _SYMBOLS[self.win_sym][1])
            if self.auto_mode and self.done_t >= 1.7:
                self._new_card()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.auto_cd = 0.34
                un = [(r, c) for r in range(3) for c in range(3) if not self.scratched[r][c]]
                if un:
                    self.cur_r, self.cur_c = random.choice(un)
                    self._scratch_cell(self.cur_r, self.cur_c, from_user=False, download_done=download_done)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[10, 10, 20] if r == 0 else [8, 9, 17 + min(10, r)] for _ in range(w)] for r in range(h)]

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
        cell_w, cell_h, sep_h, card_x0, card_top, card_total_w = self._card_layout()
        frame_c = (255, 225, 95) if self.win_sym else (120, 175, 235)

        seg = "═" * cell_w
        top_b = f"╔{seg}╦{seg}╦{seg}╗"
        mid_b = f"╠{seg}╬{seg}╬{seg}╣"
        bot_b = f"╚{seg}╩{seg}╩{seg}╝"

        # Ticket header stamp above card when room allows
        if card_top >= 2:
            hdr_t = f"✦ NEON LOTTO #{self.nonce} · MATCH 3 · PF#{self.commit_short} ✦"
            hx = card_x0 + max(0, (card_total_w - len(hdr_t)) // 2)
            for i, ch in enumerate(hdr_t[: max(0, w - hx - 1)]):
                put(card_top - 1, hx + i, ch, (255, 225, 105), shake=False)

        for i, ch in enumerate(top_b):
            put(card_top, card_x0 + i, ch, frame_c)

        # Render 3x3 shiny metallic foil / revealed emblem cells!
        for r in range(3):
            row_start = card_top + 1 + r * (cell_h + sep_h)
            for sub in range(cell_h):
                rr = row_start + sub
                put(rr, card_x0, "║", frame_c)
                is_mid_sub = (sub == cell_h // 2)
                for c in range(3):
                    cx = card_x0 + 1 + c * (cell_w + 1)
                    sel = (r == self.cur_r and c == self.cur_c and not self.settled)
                    if self.scratched[r][c]:
                        sym = self.grid[r][c]
                        mult_s, fg_s, bg_s, _ = _SYMBOLS[sym]
                        fx = self.scratch_fx[r][c]
                        is_win_tile = (self.win_sym is not None and sym == self.win_sym)
                        if fx > 0.35:
                            txt = f"▒░{sym}░▒" if is_mid_sub else "▒░▒░▒"
                            body = txt.center(cell_w)[:cell_w]
                            fg_u, bg_u = (240, 245, 255), (62, 68, 86)
                        else:
                            if is_win_tile:
                                if is_mid_sub:
                                    add_glow(rr, cx + cell_w // 2, fg_s, 1, 4, 0.46 * (0.6 + 0.4 * pulse))
                                fg_u = _lerp_rgb(fg_s, (255, 255, 255), 0.45 * pulse)
                                bg_u = _lerp_rgb(bg_s, (95, 78, 22), 0.45 * pulse)
                                if is_mid_sub:
                                    body = f"✦ {sym} ✦".center(cell_w)[:cell_w]
                                elif cell_h == 3 and sub == 2 and mult_s > 0:
                                    body = f"{mult_s}x WIN".center(cell_w)[:cell_w]
                                else:
                                    body = ("· " * (cell_w // 2)).center(cell_w)[:cell_w]
                            else:
                                if is_mid_sub and sym != "✕":
                                    add_glow(rr, cx + cell_w // 2, fg_s, 1, 3, 0.22)
                                fg_u, bg_u = fg_s, bg_s
                                if is_mid_sub:
                                    core = f"▸ {sym} ◂" if sel else sym
                                    body = core.center(cell_w)[:cell_w]
                                elif cell_h == 3 and sub == 2 and mult_s > 0:
                                    body = f"{mult_s}x".center(cell_w)[:cell_w]
                                else:
                                    body = " " * cell_w
                        for i, ch in enumerate(body):
                            put(rr, cx + i, ch, fg_u, bg_override=bg_u)
                    else:
                        # Shimmering diagonal holographic silver foil!
                        sheen = 0.5 + 0.5 * math.sin(self.t * 4.8 + r * 0.9 + c * 1.1 + sub * 0.5)
                        foil_fg = _lerp_rgb((148, 160, 184), (242, 248, 255), sheen)
                        foil_bg = _lerp_rgb((50, 56, 72), (94, 102, 126), sheen)
                        if sel:
                            coin_c = _lerp_rgb((255, 215, 75), (255, 252, 175), pulse)
                            if is_mid_sub:
                                add_glow(rr, cx + cell_w // 2, coin_c, 1, 4, 0.36)
                            if is_mid_sub:
                                pad = "▓" * max(1, (cell_w - 5) // 2)
                                body = f"▸{pad}◎{pad}◂".center(cell_w, "▓")[:cell_w]
                            else:
                                body = ("▓" * (cell_w - 2)).center(cell_w, " ")
                            for i, ch in enumerate(body):
                                ch_fg = coin_c if ch in ("▸", "◂", "◎") else foil_fg
                                put(rr, cx + i, ch, ch_fg, bg_override=(70, 62, 40))
                        else:
                            body = ("▓" * (cell_w - 2)).center(cell_w, " ") if cell_h == 1 else ("▓" * cell_w)
                            for i, ch in enumerate(body):
                                put(rr, cx + i, ch, foil_fg, bg_override=foil_bg)
                    put(rr, cx + cell_w, "║", frame_c)
            if sep_h and r < 2:
                sep_r = row_start + cell_h
                for i, ch in enumerate(mid_b):
                    put(sep_r, card_x0 + i, ch, frame_c)

        bot_r = card_top + 1 + 3 * cell_h + 2 * sep_h
        for i, ch in enumerate(bot_b):
            put(bot_r, card_x0 + i, ch, frame_c)

        # Right Luxury Prize Legend, Live Match-3 Tracker & Session Stats!
        px0 = card_x0 + card_total_w + 3
        compact = (w - px0) < 21
        rev_counts = {k: 0 for k in _PAY_KEYS}
        for r in range(3):
            for c in range(3):
                if self.scratched[r][c] and self.grid[r][c] in rev_counts:
                    rev_counts[self.grid[r][c]] += 1

        side_rows = [
            ("MATCH 3 PRIZE LEGEND:", (135, 220, 250)),
            ("7 7 7 -> 25x" if compact else "7 7 7 -> 25x (2500 CR)", (255, 235, 85)),
            ("★ ★ ★ -> 10x" if compact else "★ ★ ★ -> 10x (1000 CR)", (255, 95, 225)),
            ("◆ ◆ ◆ ->  5x" if compact else "◆ ◆ ◆ ->  5x  (500 CR)", (95, 255, 175)),
            ("♣ ♣ ♣ ->  2x" if compact else "♣ ♣ ♣ ->  2x  (200 CR)", (95, 225, 255)),
        ]
        if h >= 11:
            sep = "─" * max(8, w - px0 - 1)
            side_rows.append((sep, (42, 54, 86)))
            side_rows.append(("THIS CARD TRACKER:", (125, 215, 250)))
            for sym in _PAY_KEYS:
                cnt = rev_counts[sym]
                _, scol, _, sname = _SYMBOLS[sym]
                pips = ("●" * cnt) + ("○" * (3 - cnt))
                tag = " WIN!!" if cnt >= 3 else (" NEAR!" if cnt == 2 else "")
                side_rows.append((f" {sym} {pips} {cnt}/3{tag}", (255, 235, 95) if cnt == 2 else scol))
        if h >= 16:
            sep = "─" * max(8, w - px0 - 1)
            side_rows.extend([
                (sep, (42, 54, 86)),
                (f"CARDS: {self.cards_played:3d}  WINS: {self.cards_won:3d}", (160, 185, 225)),
                (f"BEST HIT:  {self.best_hit:4d} CR", (255, 230, 95)),
                ("PRIZE POOL RTP: 93.0%", (115, 240, 175)),
            ])

        panel_top = card_top if h >= 11 else 1
        for pi, (ptxt, pcol) in enumerate(side_rows):
            rr = panel_top + pi
            if rr < h - 1:
                for i, ch in enumerate(ptxt):
                    if px0 + i < w - 1:
                        put(rr, px0 + i, ch, pcol, shake=False)

        # Bottom playfield row: Dynamic status / jackpot banner
        stat_r = h - 1
        sx0 = max(1, (w - len(self.status_txt)) // 2)
        for i, ch in enumerate(self.status_txt[: w - 2]):
            put(stat_r, sx0 + i, ch, self.status_rgb, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"SCRATCH PF#{self.commit_short} #{self.nonce}" if not self.auto_mode else "AUTO DEMO · SCRATCH 3x3"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (120, 225, 250), shake=False)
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

        # Bottom foil-cleared progress bar
        cleared = sum(1 for r in range(3) for c in range(3) if self.scratched[r][c])
        fill = int(round((cleared / 9.0) * w))
        rail = []
        for i in range(w):
            if i < fill:
                fg = _lerp_rgb((175, 195, 225), (255, 230, 85), i / float(max(1, w - 1)))
                rail.append(("━", fg, (26, 28, 40)))
            else:
                rail.append(("░", (95, 105, 130), (14, 16, 26)))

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
