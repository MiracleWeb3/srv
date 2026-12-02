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


# Risk profiles: (label, center_floor, edge_amp, power, theme_rgb)
_RISK_SPECS = (
    ("LOW", 0.52, 4.6, 2.3, (95, 245, 165)),
    ("MED", 0.26, 20.0, 3.6, (255, 205, 75)),
    ("HIGH", 0.12, 95.0, 5.1, (255, 80, 105)),
)


def _calibrate_bins(num_rows, risk_idx):
    """Exact binomial RTP calibrator: guarantees ~99.0% theoretical RTP for any peg depth 6..14."""
    _, floor_v, amp, pwr, _ = _RISK_SPECS[risk_idx]
    n_bins = num_rows + 1
    half = num_rows * 0.5
    raw = []
    for j in range(n_bins):
        d = abs(j - half) / max(1.0, half)
        raw.append(floor_v + amp * (d ** pwr))
    denom = float(1 << num_rows)
    weights = [math.comb(num_rows, j) / denom for j in range(n_bins)]
    ev = sum(w * v for w, v in zip(weights, raw))
    scale = 0.99 / max(1e-9, ev)
    mults = []
    for v in raw:
        m = v * scale
        if m >= 20.0:
            mults.append(round(m, 0))
        elif m >= 5.0:
            mults.append(round(m, 1))
        else:
            mults.append(max(0.1, round(m, 1)))
    # Fine-tune symmetric outermost bins to lock exact RTP near 99.0%
    cur_ev = sum(w * m for w, m in zip(weights, mults))
    w_edge = weights[0] * 2.0
    if w_edge > 0.0:
        delta = (0.99 - cur_ev) / w_edge
        adj = max(1.2, round(mults[0] + delta, 1))
        mults[0] = adj
        mults[-1] = adj
    rtp = sum(w * m for w, m in zip(weights, mults))
    return tuple(mults), rtp


class Game:
    TITLE = "PLINKO PYRAMID"
    CONTROLS = "[Space] Шар · [↑/↓] Риск · [←/→] Ставка · [c/x] Залп ×3 · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales for height 7..22, width 56..112!
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-plinko"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        # Dynamic pyramid depth: 6 rows on compact 7-row view, up to 14 rows on tall viewports!
        panel_w = 24 if width >= 78 else 19
        arena_w = max(31, width - panel_w)
        step_x = 5 if (width >= 96 and height >= 16) else 4
        max_by_w = max(6, (arena_w - 4) // step_x)
        if height <= 8:
            self.num_rows = min(6, max_by_w)
            self.top_peg_r = 1
            self.show_buckets_in_field = False
        elif height <= 11:
            self.num_rows = min(height - 2, max_by_w)
            self.top_peg_r = 1
            self.show_buckets_in_field = True
        else:
            self.num_rows = max(8, min(14, height - 4, max_by_w))
            self.top_peg_r = 2  # Leaves room for glowing drop nozzle funnel on row 1!
            self.show_buckets_in_field = True

        self.arena_w = arena_w
        self.step_x = step_x
        self.cx = arena_w // 2
        self.n_bins = self.num_rows + 1

        self.mult_tables = []
        self.rtp_tables = []
        for r_i in range(len(_RISK_SPECS)):
            m_tbl, rtp = _calibrate_bins(self.num_rows, r_i)
            self.mult_tables.append(m_tbl)
            self.rtp_tables.append(rtp)

        self.bankroll = 1000
        self.bet_tiers = (25, 50, 100, 250)
        self.bet_idx = 1
        self.risk_idx = 1  # MED default
        self.best = 1000
        self.score = 1000.0
        self.total_drops = 0
        self.total_bet = 0
        self.total_won = 0
        self.max_mult_hit = 0.0

        self.balls = []
        self.peg_glow = {}
        self.bin_flash = [0.0] * self.n_bins
        self.bin_hits = [0] * self.n_bins
        self.last_mult = 0.0
        self.last_hit_rgb = (140, 185, 225)
        self.history = []

        self.auto_drop_cd = 0.22
        self.auto_risk_cd = 8.0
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

        # Starter balls so autopilot preview is immediately kinetic
        self._drop_ball(from_user=False)
        if self.num_rows >= 8:
            if self._drop_ball(from_user=False):
                self.balls[-1]["prog"] = -0.55

    def _peg_x(self, row_idx, peg_idx):
        return self.cx + (peg_idx - row_idx * 0.5) * self.step_x

    def _bin_x(self, bin_idx):
        return self.cx + (bin_idx - self.num_rows * 0.5) * self.step_x

    def _pf_path(self):
        """Real HMAC-SHA256 Provably Fair binomial path (num_rows unbiased bits)."""
        self.nonce += 1
        msg = f"{self.client_seed}:{self.nonce}".encode()
        dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        bits = [(dig[i // 8] >> (i % 8)) & 1 for i in range(self.num_rows)]
        pegs = []
        pos = 0
        for b in bits:
            pegs.append(pos)
            pos += b
        return bits, pegs, pos

    def _sparks(self, x, y, count, rgb0, rgb1=(245, 115, 40)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.52)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-15.0, 15.0),
                random.uniform(-6.5, 2.5),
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
            self.total_drops = 0
            self.total_bet = 0
            self.total_won = 0
            self.max_mult_hit = 0.0
            self.bin_hits = [0] * self.n_bins
            self.balls.clear()
            self.popups.clear()

    def _drop_ball(self, from_user=False):
        if len(self.balls) >= 24:
            return False
        bet = self.bet_tiers[self.bet_idx]
        if self.bankroll < bet:
            if not self.balls:
                self.bankroll = 1000
            else:
                bet = self.bankroll
                if bet <= 0:
                    return False
        self.bankroll -= bet
        bits, pegs, final_bin = self._pf_path()
        self.balls.append({
            "bits": bits,
            "pegs": pegs,
            "bin": final_bin,
            "bet": bet,
            "risk": self.risk_idx,
            "prog": 0.0,
            "last_row": -1,
            "trail": [],
            "from_user": from_user,
        })
        if from_user:
            self.sfx.play("jump")
        return True

    def on_key(self, action):
        self._take_control()
        if action == "jump":
            self.risk_idx = min(len(_RISK_SPECS) - 1, self.risk_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.risk_idx = max(0, self.risk_idx - 1)
            self.sfx.play("select")
        elif action == "right":
            self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
            self.sfx.play("select")
        elif action == "left":
            self.bet_idx = max(0, self.bet_idx - 1)
            self.sfx.play("select")
        elif action == "action":
            self._drop_ball(from_user=True)
        elif action == "slow":
            dropped = 0
            for idx in range(3):
                if self._drop_ball(from_user=True):
                    self.balls[-1]["prog"] = -0.24 * idx
                    dropped += 1
            if dropped >= 2:
                self.sfx.play("boost")

    def _ball_xy(self, b):
        p = max(0.0, b["prog"])
        nr = self.num_rows
        row_i = min(nr - 1, int(p))
        frac = p - row_i
        if p < float(nr):
            x0 = self._peg_x(row_i, b["pegs"][row_i])
            nxt_idx = b["pegs"][row_i] + b["bits"][row_i]
            if row_i < nr - 1:
                x1 = self._peg_x(row_i + 1, nxt_idx)
            else:
                x1 = self._bin_x(b["bin"])
            e = frac * frac * (3.0 - 2.0 * frac)
            bx = x0 + (x1 - x0) * e
            by = float(self.top_peg_r) + row_i + frac - math.sin(frac * math.pi) * 0.28
        else:
            bx = self._bin_x(b["bin"])
            by = float(min(self.h - 1, self.top_peg_r + nr))
        return bx, by

    def _settle_ball(self, b, download_done):
        b_idx = b["bin"]
        mult = self.mult_tables[b["risk"]][b_idx]
        payout = int(round(b["bet"] * mult))
        self.bankroll += payout
        self.score = float(self.bankroll)
        self.total_drops += 1
        self.total_bet += b["bet"]
        self.total_won += payout
        self.max_mult_hit = max(self.max_mult_hit, mult)
        self.bin_hits[b_idx] += 1
        self.bin_flash[b_idx] = 1.0
        self.last_mult = mult
        self.history.insert(0, (mult, payout, b["risk"]))
        self.history = self.history[:12]

        bx = self._bin_x(b_idx)
        by = float(min(self.h - 1, self.top_peg_r + self.num_rows))
        if mult >= 5.0:
            col = (255, 235, 95)
            self.last_hit_rgb = col
            self.border_flash = 0.32
            self.border_flash_col = 226
            self.shake_t = 0.25
            self.shake_mag = 1.4
            self._sparks(bx, by, 22, (255, 250, 175), (255, 115, 45))
            if b["from_user"] and not self.auto_mode:
                self.sfx.play("win")
                self._popup(bx, max(2.0, by - 1.5), f"JACKPOT {mult:.1f}x! +{payout}", col)
        elif mult >= 1.0:
            col = (115, 255, 165)
            self.last_hit_rgb = col
            self.border_flash = 0.16
            self.border_flash_col = 82
            self._sparks(bx, by, 10, (145, 255, 190), (45, 195, 130))
            if b["from_user"] and not self.auto_mode:
                self.sfx.play("coin")
                self._popup(bx, max(2.0, by - 1.0), f"{mult:.1f}x (+{payout})", col)
        else:
            col = (255, 105, 125)
            self.last_hit_rgb = col
            self._sparks(bx, by, 5, (255, 140, 120), (140, 35, 55))
            if b["from_user"] and not self.auto_mode:
                self.sfx.play("select")
                if download_done and self.bankroll < 25 and not self.balls:
                    self.crashed_after_done = True

        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        dead_pegs = []
        for k, v in self.peg_glow.items():
            nv = v - dt * 3.0
            if nv <= 0.0:
                dead_pegs.append(k)
            else:
                self.peg_glow[k] = nv
        for k in dead_pegs:
            del self.peg_glow[k]
        for i in range(self.n_bins):
            self.bin_flash[i] = max(0.0, self.bin_flash[i] - dt * 2.2)

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] + 10.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.9, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        fall_spd = 4.4 + (self.num_rows - 6) * 0.25
        remaining = []
        for b in self.balls:
            b["prog"] += dt * fall_spd
            if b["prog"] < 0.0:
                remaining.append(b)
                continue
            cur_row = min(self.num_rows - 1, int(b["prog"]))
            if cur_row > b["last_row"] and b["prog"] < float(self.num_rows):
                b["last_row"] = cur_row
                peg_i = b["pegs"][cur_row]
                self.peg_glow[(cur_row, peg_i)] = 1.0
                px = self._peg_x(cur_row, peg_i)
                self._sparks(px, float(self.top_peg_r + cur_row), 3, (255, 240, 145), (95, 215, 255))
            bx, by = self._ball_xy(b)
            b["trail"].append((bx, by))
            if len(b["trail"]) > 6:
                b["trail"].pop(0)
            if b["prog"] >= float(self.num_rows):
                self._settle_ball(b, download_done)
            else:
                remaining.append(b)
        self.balls = remaining

        if self.auto_mode:
            self.auto_drop_cd -= dt
            if self.auto_drop_cd <= 0.0:
                self.auto_drop_cd = random.uniform(0.28, 0.50)
                self._drop_ball(from_user=False)
            self.auto_risk_cd -= dt
            if self.auto_risk_cd <= 0.0:
                self.auto_risk_cd = 7.5
                self.risk_idx = (self.risk_idx + 1) % len(_RISK_SPECS)

    @staticmethod
    def _bin_token(mv, width_budget):
        if width_budget >= 4:
            if mv >= 100.0:
                return f"{int(round(mv)):3d}x"
            if mv >= 10.0:
                return f"{int(round(mv)):2d}x "
            return f"{mv:3.1f}x"
        if mv >= 100.0:
            return f"{int(round(mv)):3d}"
        if mv >= 10.0:
            return f"{int(round(mv)):2d}x"
        if mv >= 1.0:
            return f"{mv:3.1f}"
        return f".{int(round(mv * 10))}x"

    @staticmethod
    def _bin_colors(mv):
        if mv >= 10.0:
            return (255, 235, 95), (68, 22, 18)
        if mv >= 2.5:
            return (255, 195, 75), (48, 30, 14)
        if mv >= 1.0:
            return (115, 245, 165), (16, 42, 28)
        return (155, 175, 215), (20, 26, 44)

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 4.5)
        nr = self.num_rows
        top_r = self.top_peg_r
        mults = self.mult_tables[self.risk_idx]

        # Tall-mode glowing drop nozzle chute on row 1
        if top_r >= 2:
            nozzle = "╲ ▼ ╱"
            nx0 = self.cx - len(nozzle) // 2
            add_glow(1, self.cx, (255, 220, 85), 1, 4, 0.25 + 0.12 * pulse)
            for i, ch in enumerate(nozzle):
                col = (255, 240, 125) if ch == "▼" else (95, 165, 225)
                put(1, nx0 + i, ch, col, shake=False)

        # Pyramid side boundary rails
        for r_i in range(nr):
            rr = top_r + r_i
            if rr >= h:
                break
            lx = int(round(self._peg_x(r_i, 0))) - 2
            rx = int(round(self._peg_x(r_i, r_i))) + 2
            put(rr, lx, "╱", (34, 48, 82), shake=False)
            put(rr, rx, "╲", (34, 48, 82), shake=False)

        # Glowing binomial peg pyramid (6..14 rows dynamically!)
        for r_i in range(nr):
            rr = top_r + r_i
            if rr >= h:
                break
            for p_i in range(r_i + 1):
                px = int(round(self._peg_x(r_i, p_i)))
                g = self.peg_glow.get((r_i, p_i), 0.0)
                if g > 0.0:
                    pcol = _lerp_rgb((115, 225, 255), (255, 245, 130), g)
                    add_glow(rr, px, pcol, 1, 2, 0.36 * g)
                    put(rr, px, "◦" if g > 0.45 else "·", pcol)
                else:
                    base_c = _lerp_rgb((82, 118, 175), (132, 180, 238), 0.35 * pulse)
                    put(rr, px, "·", base_c)

        # In-playfield multiplier buckets + live empirical hit bars on tall viewports (height >= 9)
        bucket_r = top_r + nr
        if self.show_buckets_in_field and bucket_r < h:
            tok_w = 4 if self.step_x >= 5 else 3
            max_hits = max(1, max(self.bin_hits))
            for j, mv in enumerate(mults):
                bx = int(round(self._bin_x(j)))
                fl = self.bin_flash[j]
                fg0, bg0 = self._bin_colors(mv)
                fg = _lerp_rgb(fg0, (255, 255, 255), fl)
                bg = _lerp_rgb(bg0, (135, 110, 30) if mv >= 1.0 else (80, 32, 42), fl)
                if fl > 0.05:
                    add_glow(bucket_r, bx, fg0, 1, 3, 0.45 * fl)
                tok = self._bin_token(mv, tok_w)
                x0 = bx - len(tok) // 2
                for i, ch in enumerate(tok):
                    if 0 <= x0 + i < self.arena_w:
                        put(bucket_r, x0 + i, ch, fg, shake=False, bg_override=bg)
                # Multi-row live empirical binomial hit-distribution histogram below buckets!
                hist_rows = max(0, h - (bucket_r + 1))
                if hist_rows > 0:
                    h_cnt = self.bin_hits[j]
                    frac = (h_cnt / float(max_hits)) if h_cnt > 0 else 0.0
                    bar_c = _lerp_rgb((55, 85, 138), fg0, frac) if h_cnt > 0 else (30, 38, 60)
                    levels = int(round(frac * hist_rows * 2.0))
                    for hr in range(hist_rows):
                        rr_h = (h - 1) - hr
                        lvl_here = levels - hr * 2
                        if lvl_here >= 2:
                            h_ch = "█"
                        elif lvl_here == 1:
                            h_ch = "▄"
                        elif hr == 0:
                            h_ch = "·"
                        else:
                            continue
                        put(rr_h, bx, h_ch, bar_c, shake=False)

        # Cascading neon golden balls with radial glow trails
        for b in self.balls:
            if b["prog"] < 0.0:
                continue
            tr = b["trail"]
            for ti, (tx, ty) in enumerate(tr[:-1]):
                frac = (ti + 1) / float(max(1, len(tr)))
                tcol = _lerp_rgb((165, 82, 24), (255, 215, 75), frac)
                tch = "·" if frac < 0.55 else "°"
                put(int(round(ty)), int(round(tx)), tch, tcol)
            bx, by = self._ball_xy(b)
            ri, ci = max(1, min(h - 1, int(round(by)))), int(round(bx))
            add_glow(ri, ci, (255, 205, 65), 1, 3, 0.46)
            put(ri, ci, "●", (255, 250, 160))

        # Divider between pyramid and telemetry panel
        div_x = self.arena_w
        for r in range(1, h):
            put(r, div_x, "│", (38, 50, 82), shake=False)

        # Right telemetry panel (scales dynamically with height!)
        px0 = div_x + 2
        r_name, _, _, _, r_col = _RISK_SPECS[self.risk_idx]
        rtp_pct = self.rtp_tables[self.risk_idx] * 100.0
        cur_bet = self.bet_tiers[self.bet_idx]
        last_s = f"{self.last_mult:5.1f}x" if self.last_mult > 0 else "  -- "
        panel = [
            (f"RISK  {r_name:<4s} [↑↓]", r_col),
            (f"ROWS  {nr:2d} ({self.n_bins} BINS)", (125, 200, 245)),
            (f"BET   {cur_bet:3d}  [←→]", (115, 225, 255)),
            (f"BALLS {len(self.balls):2d} ACT", (255, 225, 95)),
            (f"LAST {last_s}", self.last_hit_rgb),
            (f"RTP  {rtp_pct:4.1f}% PF", (120, 235, 175)),
        ]
        if h >= 10:
            emp = (self.total_won / float(self.total_bet) * 100.0) if self.total_bet > 0 else 0.0
            panel.extend([
                ("─" * max(8, w - px0 - 1), (40, 52, 82)),
                (f"DROPS {self.total_drops:4d}", (160, 185, 225)),
                (f"MAX   {self.max_mult_hit:5.1f}x", (255, 235, 95)),
                (f"REAL  {emp:5.1f}%" if self.total_bet > 0 else "REAL   -- %", (120, 245, 175) if emp >= 95.0 else (255, 165, 85)),
            ])
        if h >= 14:
            panel.append(("─" * max(8, w - px0 - 1), (40, 52, 82)))
            panel.append(("RECENT DROPS:", (125, 215, 250)))
            for hv, hpay, _ in self.history[: max(1, h - 13)]:
                hc = (255, 230, 90) if hv >= 5.0 else ((115, 245, 165) if hv >= 1.0 else (255, 95, 115))
                panel.append((f" {hv:5.1f}x  +{hpay:4d} CR", hc))
        elif h <= 8:
            # Compact 6-line panel fits rows 1..6 cleanly
            panel = [
                (f"RISK  {r_name:<4s} [↑↓]", r_col),
                (f"BET   {cur_bet:3d}  [←→]", (115, 225, 255)),
                (f"BALLS {len(self.balls):2d} ACT", (255, 225, 95)),
                (f"LAST {last_s}", self.last_hit_rgb),
                (f"RTP  {rtp_pct:4.1f}% PF", (120, 235, 175)),
                ("[Space] DROP", (255, 240, 125)),
            ]

        for pi, (ptxt, pcol) in enumerate(panel):
            rr = 1 + pi
            if rr < h:
                for i, ch in enumerate(ptxt):
                    if px0 + i < w:
                        put(rr, px0 + i, ch, pcol, shake=False)

        # Sparks & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"PLINKO {nr}R · PF#{self.commit_short} #{self.nonce}" if not self.auto_mode else f"AUTO DEMO · PLINKO {nr}R PF"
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

        # Bottom rail: aligned multiplier bins on compact height, or glowing live hit history strip on tall viewports
        rail = [(" ", (50, 62, 92), (10, 12, 22)) for _ in range(w)]
        if not self.show_buckets_in_field:
            for j, mv in enumerate(mults):
                bx = int(round(self._bin_x(j)))
                fl = self.bin_flash[j]
                fg0, bg0 = self._bin_colors(mv)
                fg = _lerp_rgb(fg0, (255, 255, 255), fl)
                bg = _lerp_rgb(bg0, (125, 105, 28) if mv >= 1.0 else (75, 32, 42), fl)
                tok = self._bin_token(mv, 3)
                x0 = bx - len(tok) // 2
                for i, ch in enumerate(tok):
                    if 0 <= x0 + i < self.arena_w:
                        rail[x0 + i] = (ch, fg, bg)
            if div_x < w:
                rail[div_x] = ("│", (42, 54, 84), (10, 12, 22))
            hx = div_x + 2
        else:
            lbl = " HITS: "
            for i, ch in enumerate(lbl):
                if i < w:
                    rail[i] = (ch, (130, 150, 190), (10, 12, 22))
            hx = len(lbl)

        for hv, _, _ in self.history:
            tok = f"{hv:.1f}x" if hv < 10.0 else f"{int(round(hv))}x"
            if hx + len(tok) + 1 >= w:
                break
            hc = (255, 230, 90) if hv >= 5.0 else ((115, 245, 165) if hv >= 1.0 else (255, 95, 115))
            hb = (36, 28, 12) if hv >= 5.0 else ((14, 34, 24) if hv >= 1.0 else (36, 14, 20))
            for ch in tok:
                rail[hx] = (ch, hc, hb)
                hx += 1
            hx += 1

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
