import hashlib
import hmac
import math
import random
import secrets
import time


_SENTINEL = object()
_NUM_ROWS = 12
_N_BINS = _NUM_ROWS + 1
_BET_TIERS = (25, 50, 100, 250, 500)

# Risk profiles: (label, color_key, center_floor, edge_amp, power)
_RISK_SPECS = (
    ("LOW", "good", 0.54, 5.2, 2.25),
    ("MED", "gold", 0.28, 24.0, 3.55),
    ("HIGH", "bad", 0.14, 118.0, 5.10),
)

_DEFAULT_THEME = {
    "key": "pachinko",
    "name": "NEON PACHINKO",
    "bg": (10, 8, 22),
    "bg2": (16, 12, 34),
    "panel": (21, 17, 44),
    "border": (78, 68, 136),
    "text": (240, 242, 255),
    "muted": (136, 138, 182),
    "accent": (46, 240, 255),
    "accent2": (255, 76, 186),
    "good": (88, 248, 166),
    "warn": (255, 204, 72),
    "bad": (255, 74, 114),
    "gold": (255, 230, 102),
}


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(r, g, b):
    return (_clamp(r), _clamp(g), _clamp(b))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _calibrate_bins(num_rows, risk_idx):
    """Exact binomial RTP calibrator: smooth, strictly monotonic center->edge, ~99.0% RTP."""
    _, _, floor_v, amp, pwr = _RISK_SPECS[risk_idx]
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
        if m >= 30.0:
            mults.append(float(int(round(m))))
        elif m >= 5.0:
            mults.append(round(m, 1))
        else:
            mults.append(max(0.1, round(m, 1)))

    # Enforce strict symmetry & monotonicity from center outward
    mid = num_rows // 2
    for j in range(mid - 1, -1, -1):
        if mults[j] < mults[j + 1]:
            mults[j] = mults[j + 1]
        mults[n_bins - 1 - j] = mults[j]

    # Fine-tune RTP on HIGH-WEIGHT inner bins (NEVER dump error into 10^-4 outer edges!)
    for _ in range(12):
        cur_ev = sum(w * m for w, m in zip(weights, mults))
        err = 0.99 - cur_ev
        if abs(err) < 0.004:
            break
        step = 0.1 if err > 0 else -0.1
        # Try adjusting high-weight inner pairs first while preserving monotonicity
        adjusted = False
        for k_off in (1, 2, 0, 3):
            li = mid - k_off
            ri = mid + k_off
            if li < 1 or ri >= n_bins - 1:
                continue
            cand = round(mults[li] + step, 1)
            if cand < 0.1:
                continue
            lo_ok = True if li == mid else (cand >= mults[li + 1])
            hi_ok = cand <= mults[li - 1]
            if lo_ok and hi_ok:
                old_l, old_r = mults[li], mults[ri]
                mults[li] = cand
                mults[ri] = cand
                new_ev = sum(w * m for w, m in zip(weights, mults))
                if abs(0.99 - new_ev) < abs(err):
                    adjusted = True
                    break
                mults[li], mults[ri] = old_l, old_r
        if not adjusted:
            break

    rtp = sum(w * m for w, m in zip(weights, mults))
    return tuple(mults), rtp, tuple(weights)


class Game:
    V2_KEYS = True
    TITLE = "PLINKO PYRAMID"
    CONTROLS = "[Space/Enter] Шар · [c] Залп ×3 · [5] Залп ×5 · [↑/↓] Ставка · [←/→/1-3] Риск · [r] Сброс · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-plinko"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:10]

        self.num_rows = _NUM_ROWS
        self.n_bins = _N_BINS
        self.mult_tables = []
        self.rtp_tables = []
        self.bin_weights = ()
        for r_i in range(len(_RISK_SPECS)):
            m_tbl, rtp, wts = _calibrate_bins(self.num_rows, r_i)
            self.mult_tables.append(m_tbl)
            self.rtp_tables.append(rtp)
            self.bin_weights = wts

        self.bankroll = 1000
        self.bet_idx = 1  # 50 CR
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
        self.last_hit_kind = "accent"
        self.history = []

        self.status_msg = "CABINET READY · [Space] DROP · [c] VOLLEY x3 · [1-3] RISK"
        self.status_kind = "accent"
        self.delta_txt = ""
        self.delta_kind = "good"
        self.delta_t = 0.0

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.auto_mode = False
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.show_help = False
        self.t = 0.0

        self.log_lines = []
        self.particles = []
        self._ansi_cache = {}
        self.theme = dict(_DEFAULT_THEME)
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self._rebuild_bg()
        self._log("PACHINKO READY · 1000 CR · MED RISK", "accent")

    def _log(self, text, kind="text"):
        self.log_lines.insert(0, (text, kind))
        if len(self.log_lines) > 24:
            self.log_lines = self.log_lines[:24]

    def _flash_delta(self, text, kind="good"):
        self.delta_txt = text
        self.delta_kind = kind
        self.delta_t = 2.4

    def _set_status(self, msg, kind="accent"):
        self.status_msg = msg
        self.status_kind = kind

    def set_theme(self, theme):
        merged = dict(_DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v[0], v[1], v[2])
                else:
                    merged[k] = v
        self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        nw = max(40, int(width))
        nh = max(12, int(height))
        if nw == self.w and nh == self.h:
            return
        self.w = nw
        self.h = nh
        self.particles = [
            p for p in self.particles if 0 <= p[0] < nw and 1 <= p[1] < nh - 1
        ]
        self._rebuild_bg()

    def _compute_layout(self):
        w, h = self.w, self.h
        wide = w >= 110 and h >= 24
        if wide:
            hud_w = max(36, min(68, int(w * 0.30)))
        elif w >= 88:
            hud_w = 28
        else:
            hud_w = 22
        stage_w = max(54, w - hud_w - 2)
        hud_x0 = stage_w + 1
        hud_w = max(18, w - hud_x0 - 1)

        # Horizontal pitch for 13 bins across stage_w
        # Total span = (n_bins - 1) * step_x + step_x = n_bins * step_x
        step_x = max(4, min(12, (stage_w - 4) // self.n_bins))
        if step_x % 2 == 1 and step_x > 4:
            step_x -= 1  # Even step_x makes row offsets exact integers!
        cx = stage_w // 2

        # Vertical pitch scales cleanly across 20..56 rows!
        if h >= 50:
            step_y = 3
            nozzle_r = 2
            top_peg_r = 5
            bucket_h = 3
        elif h >= 34:
            step_y = 2
            nozzle_r = 2
            top_peg_r = 4
            bucket_h = 3
        elif h >= 24:
            step_y = 1
            nozzle_r = 2
            top_peg_r = 4
            bucket_h = 3
        else:
            step_y = 1
            nozzle_r = 1
            top_peg_r = 2
            bucket_h = 1

        bucket_top = top_peg_r + (self.num_rows - 1) * step_y + max(1, step_y)
        # Ensure bucket_top + bucket_h fits cleanly above h-1
        if bucket_top + bucket_h > h - 1:
            overflow = (bucket_top + bucket_h) - (h - 1)
            top_peg_r = max(2, top_peg_r - overflow)
            bucket_top = min(h - 1 - bucket_h, top_peg_r + self.num_rows * step_y)

        hist_top = bucket_top + bucket_h
        hist_bot = h - 2
        hist_h = max(0, hist_bot - hist_top + 1)

        return {
            "wide": wide,
            "stage_w": stage_w,
            "hud_x0": hud_x0,
            "hud_w": hud_w,
            "step_x": step_x,
            "step_y": step_y,
            "cx": cx,
            "nozzle_r": nozzle_r,
            "top_peg_r": top_peg_r,
            "bucket_top": bucket_top,
            "bucket_h": bucket_h,
            "hist_top": hist_top,
            "hist_bot": hist_bot,
            "hist_h": hist_h,
        }

    def _peg_xy(self, row_idx, peg_idx):
        lay = self._lay
        px = lay["cx"] + (peg_idx - row_idx * 0.5) * lay["step_x"]
        py = lay["top_peg_r"] + row_idx * lay["step_y"]
        return px, py

    def _bin_x(self, bin_idx):
        lay = self._lay
        return lay["cx"] + (bin_idx - self.num_rows * 0.5) * lay["step_x"]

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]
        accent2 = th["accent2"]

        self._lay = self._compute_layout()
        lay = self._lay
        stage_w = lay["stage_w"]
        hud_x0 = lay["hud_x0"]

        ch_buf = [[" "] * w for _ in range(h)]
        fg_buf = [[None] * w for _ in range(h)]
        bg_buf = [[bg] * w for _ in range(h)]

        hud_bg = _lerp_rgb(bg, panel, 0.45)
        rail_fg = _lerp_rgb(border, accent2, 0.42)
        bg_dot = _lerp_rgb(bg, border, 0.28)

        for r in range(h):
            if r == 0:
                bg_buf[r] = [panel] * w
                continue
            if r == h - 1:
                bg_buf[r] = [bg2] * w
                continue
            frac = r / float(max(1, h - 2))
            row_bg = _lerp_rgb(bg, bg2, frac)
            br = bg_buf[r]
            for c in range(stage_w):
                br[c] = row_bg
            br[stage_w] = bg
            for c in range(hud_x0, w):
                br[c] = hud_bg
            # Neon arcade cabinet left trim on wide screens
            if lay["wide"]:
                ch_buf[r][0] = "║"
                fg_buf[r][0] = rail_fg

        # Neon Pachinko Cabinet Crown on row 1 (when nozzle_r >= 2)
        if lay["nozzle_r"] >= 2:
            hdr = "═══ NEON PACHINKO PYRAMID ═══" if stage_w >= 44 else "══ PACHINKO ══"
            hx = max(2, (stage_w - len(hdr)) // 2)
            for c in range(1, stage_w - 1):
                ch_buf[1][c] = "═"
                fg_buf[1][c] = border
            for i, ch in enumerate(hdr):
                if 1 <= hx + i < stage_w - 1:
                    ch_buf[1][hx + i] = ch
                    fg_buf[1][hx + i] = accent2 if ch not in "═ " else border

        # Main HUD vertical divider
        for r in range(1, h - 1):
            ch_buf[r][stage_w] = "║"
            fg_buf[r][stage_w] = border

        # Sloped neon bumper side rails along the pyramid flanks!
        nr = self.num_rows
        step_x = lay["step_x"]
        step_y = lay["step_y"]
        bump_off = max(2, step_x // 2 + 1)
        for r_i in range(nr):
            lx0, py0 = self._peg_xy(r_i, 0)
            rx0, _ = self._peg_xy(r_i, r_i)
            for dy in range(step_y):
                rr = int(py0) + dy
                if 1 <= rr < lay["bucket_top"]:
                    shift = int(round((dy / float(max(1, step_y))) * (step_x * 0.5)))
                    lx = int(round(lx0)) - bump_off - shift
                    rx = int(round(rx0)) + bump_off + shift
                    if 1 <= lx < stage_w - 1:
                        ch_buf[rr][lx] = "╱"
                        fg_buf[rr][lx] = rail_fg
                    if 1 <= rx < stage_w - 1:
                        ch_buf[rr][rx] = "╲"
                        fg_buf[rr][rx] = rail_fg

        # Histogram divider header line if room
        if lay["hist_h"] >= 4:
            hr = lay["hist_top"]
            lbl = " LIVE DISTRIBUTION vs BINOMIAL BELL "
            lx = max(2, lay["cx"] - len(lbl) // 2)
            for i, ch in enumerate(lbl):
                if 1 <= lx + i < stage_w - 1:
                    ch_buf[hr][lx + i] = ch
                    fg_buf[hr][lx + i] = th["muted"]

        self._bg_ch = ch_buf
        self._bg_fg = fg_buf
        self._bg_bg = bg_buf

    def _pf_path(self):
        """Real HMAC-SHA256 Provably Fair binomial path (12 unbiased bits)."""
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

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.45)
            self.particles.append([
                float(x) + random.uniform(-1.0, 1.0),
                float(y) + random.uniform(-0.3, 0.3),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.5, 2.0),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _drop_ball(self, delay=0.0):
        if len(self.balls) >= 24:
            self.sfx.play("crash")
            self._set_status("MAX 24 BALLS IN FLIGHT — WAIT A MOMENT!", "warn")
            return False
        bet = _BET_TIERS[self.bet_idx]
        if self.bankroll < bet:
            if not self.balls:
                self.bankroll = 1000
                self.score = float(self.bankroll)
                self._flash_delta("RELOAD +1000 CR", "gold")
                self._log("RELOAD +1000 CR (Cabinet Credit)", "gold")
                self.border_flash = 0.28
                self.border_flash_col = 226
                self.sfx.play("boost")
            elif self.bankroll > 0:
                bet = self.bankroll
                self._set_status(f"ALL-IN BALL DROPPED ({bet} CR)!", "warn")
                self._log(f"ALL-IN DROP {bet} CR", "warn")
            else:
                self.sfx.play("crash")
                self._set_status("BANKROLL 0 CR — WAITING FOR BALLS TO SETTLE", "bad")
                return False

        self.bankroll -= bet
        self.score = float(self.bankroll)
        bits, pegs, final_bin = self._pf_path()
        self.balls.append({
            "bits": bits,
            "pegs": pegs,
            "bin": final_bin,
            "bet": bet,
            "risk": self.risk_idx,
            "nonce": self.nonce,
            "prog": -delay,
            "last_row": -1,
            "trail": [],
        })
        return True

    def _select_risk(self, new_idx):
        new_idx = max(0, min(len(_RISK_SPECS) - 1, new_idx))
        self.risk_idx = new_idx
        r_name, r_ck, _, _, _ = _RISK_SPECS[self.risk_idx]
        edge_m = self.mult_tables[self.risk_idx][0]
        self.sfx.play("select")
        self.border_flash = 0.14
        self.border_flash_col = 82 if new_idx == 0 else (226 if new_idx == 1 else 196)
        self._set_status(f"RISK -> {r_name} (EDGE {edge_m:.0f}x · BALLS COLOR-CODED BY RISK)", r_ck)
        self._log(f"RISK -> {r_name} (EDGE {edge_m:.1f}x)", r_ck)

    def _select_bet(self, delta):
        old_i = self.bet_idx
        self.bet_idx = max(0, min(len(_BET_TIERS) - 1, self.bet_idx + delta))
        if self.bet_idx != old_i:
            self.sfx.play("select")
            b = _BET_TIERS[self.bet_idx]
            self._set_status(f"STAKE SET -> {b} CR PER BALL", "accent")
            self._log(f"STAKE -> {b} CR", "accent")
        else:
            self.sfx.play("select")

    def on_key(self, action):
        self.last_input_t = time.monotonic()
        if action == "help":
            self.show_help = not self.show_help
            self.sfx.play("select")
            return
        if self.show_help:
            if action in ("esc", "space", "enter", "action"):
                self.show_help = False
                self.sfx.play("select")
            return

        self.ever_played = True
        if action == "restart":
            # Refund any in-flight balls cleanly and reset session stats
            refund = sum(b["bet"] for b in self.balls)
            if refund > 0:
                self.bankroll += refund
            self.balls.clear()
            self.particles.clear()
            self.peg_glow.clear()
            self.bin_hits = [0] * self.n_bins
            self.bin_flash = [0.0] * self.n_bins
            self.total_drops = 0
            self.total_bet = 0
            self.total_won = 0
            self.max_mult_hit = 0.0
            self.last_mult = 0.0
            self.score = float(self.bankroll)
            self.sfx.play("select")
            self._set_status("SESSION HISTOGRAM CLEARED · PRESS [Space] TO DROP!", "accent")
            self._log("CABINET RESET (STATS CLEARED)", "muted")
            return

        # Unified controls: [↑/↓] Stake, [←/→] Risk, [1-3] Direct Risk
        if action in ("up", "jump"):
            self._select_bet(1)
            return
        if action == "down":
            self._select_bet(-1)
            return
        if action == "left":
            self._select_risk(self.risk_idx - 1)
            return
        if action == "right":
            self._select_risk(self.risk_idx + 1)
            return
        if action in ("1", "2", "3"):
            self._select_risk(int(action) - 1)
            return

        if action in ("space", "enter", "action"):
            if self._drop_ball(0.0):
                self.sfx.play("jump")
            return

        if action == "slow":
            dropped = 0
            for i in range(3):
                if self._drop_ball(0.28 * i):
                    dropped += 1
            if dropped >= 2:
                self.sfx.play("boost")
                self._set_status(f"VOLLEY x{dropped} LAUNCHED!", "gold")
            elif dropped == 1:
                self.sfx.play("jump")
            return

        if action == "5":
            dropped = 0
            for i in range(5):
                if self._drop_ball(0.22 * i):
                    dropped += 1
            if dropped >= 2:
                self.sfx.play("boost")
                self._set_status(f"MEGA-VOLLEY x{dropped} LAUNCHED!", "accent2")
            elif dropped == 1:
                self.sfx.play("jump")
            return

    def _ball_xy(self, b):
        lay = self._lay
        p = max(0.0, b["prog"])
        nr = self.num_rows
        row_i = min(nr - 1, int(p))
        frac = p - row_i
        if p < float(nr):
            x0, y0 = self._peg_xy(row_i, b["pegs"][row_i])
            nxt_idx = b["pegs"][row_i] + b["bits"][row_i]
            if row_i < nr - 1:
                x1, y1 = self._peg_xy(row_i + 1, nxt_idx)
            else:
                x1 = self._bin_x(b["bin"])
                y1 = float(lay["bucket_top"])
            e = frac * frac * (3.0 - 2.0 * frac)
            bx = x0 + (x1 - x0) * e
            arc = math.sin(frac * math.pi) * (0.38 * lay["step_y"])
            by = y0 + (y1 - y0) * frac - arc
        else:
            bx = self._bin_x(b["bin"])
            by = float(lay["bucket_top"])
        return bx, by

    def _settle_ball(self, b):
        b_idx = b["bin"]
        r_idx = b["risk"]
        r_name = _RISK_SPECS[r_idx][0]
        mult = self.mult_tables[r_idx][b_idx]
        bet = b["bet"]
        payout = int(round(bet * mult))
        net = payout - bet
        self.bankroll += payout
        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)
        self.total_drops += 1
        self.total_bet += bet
        self.total_won += payout
        self.max_mult_hit = max(self.max_mult_hit, mult)
        self.bin_hits[b_idx] += 1
        self.bin_flash[b_idx] = 1.0
        self.last_mult = mult
        self.history.insert(0, (mult, payout, r_idx))
        self.history = self.history[:24]

        bx = self._bin_x(b_idx)
        by = float(self._lay["bucket_top"])
        th = self.theme
        sign_s = f"+{net}" if net >= 0 else f"{net}"
        if mult >= 5.0:
            self.last_hit_kind = "gold"
            self.border_flash = 0.34
            self.border_flash_col = 226
            self.shake_t = 0.24
            self.shake_mag = 1.4
            self._sparks(bx, by, 18, th["gold"], th["accent2"])
            self.sfx.play("win")
            self._flash_delta(f"+{payout} CR ({mult:.1f}x!)", "gold")
            self._set_status(f"JACKPOT! BIN {b_idx + 1} · {mult:.1f}x [{r_name}] -> +{payout} CR ({sign_s})", "gold")
            self._log(f"#{b['nonce']} [{r_name}] B{b_idx + 1:02d} {mult:5.1f}x {bet}->{payout} ({sign_s})", "gold")
        elif mult >= 1.0:
            self.last_hit_kind = "good"
            self.border_flash = 0.14
            self.border_flash_col = 82
            self._sparks(bx, by, 8, th["good"], th["accent"])
            self.sfx.play("coin")
            self._flash_delta(f"{sign_s} CR ({mult:.1f}x)", "good")
            self._set_status(f"HIT BIN {b_idx + 1} · {mult:.1f}x [{r_name}] -> {payout} CR ({sign_s})", "good")
            self._log(f"#{b['nonce']} [{r_name}] B{b_idx + 1:02d} {mult:5.1f}x {bet}->{payout} ({sign_s})", "good")
        else:
            self.last_hit_kind = "bad"
            self._sparks(bx, by, 4, th["bad"], th["muted"])
            self.sfx.play("select")
            self._flash_delta(f"{sign_s} CR", "bad")
            self._log(f"#{b['nonce']} [{r_name}] B{b_idx + 1:02d} {mult:5.1f}x {bet}->{payout} ({sign_s})", "bad")

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.peg_glow:
            dead = []
            for k, v in self.peg_glow.items():
                nv = v - dt * 3.2
                if nv <= 0.0:
                    dead.append(k)
                else:
                    self.peg_glow[k] = nv
            for k in dead:
                del self.peg_glow[k]
        for i in range(self.n_bins):
            if self.bin_flash[i] > 0.0:
                self.bin_flash[i] = max(0.0, self.bin_flash[i] - dt * 2.0)

        if self.particles:
            w, h = self.w, self.h
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    p[3] += 10.0 * dt
                    if 1 <= nx < w - 1 and 1 <= ny < h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        fall_spd = 5.4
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
            bx, by = self._ball_xy(b)
            b["trail"].append((bx, by))
            if len(b["trail"]) > 7:
                b["trail"].pop(0)
            if b["prog"] >= float(self.num_rows):
                self._settle_ball(b)
            else:
                remaining.append(b)
        self.balls = remaining

    def _put_str(self, ch_buf, fg_buf, bg_buf, r, c, txt, fg, bg=None, max_x=None):
        if r < 0 or r >= self.h or not txt:
            return
        lim = self.w if max_x is None else min(self.w, max_x)
        if c >= lim:
            return
        cr = ch_buf[r]
        fr = fg_buf[r]
        br = bg_buf[r]
        i0 = 0
        if c < 0:
            i0 = -c
            c = 0
        n = min(len(txt) - i0, lim - c)
        if n <= 0:
            return
        for k in range(n):
            col = c + k
            cr[col] = txt[i0 + k]
            fr[col] = fg
            if bg is not None:
                br[col] = bg

    def _render_box(self, ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, title, border_fg, title_fg, fill_bg):
        w, h = self.w, self.h
        if bh < 2 or bw < 4:
            return
        r1 = min(h - 2, r0 + bh - 1)
        c1 = min(w - 1, c0 + bw - 1)
        if r1 <= r0 or c1 <= c0:
            return
        for r in range(r0, r1 + 1):
            cr = ch_buf[r]
            fr = fg_buf[r]
            br = bg_buf[r]
            if r == r0:
                cr[c0] = "╭"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = "─"
                    fr[c] = border_fg
                    br[c] = fill_bg
                cr[c1] = "╮"
                fr[c1] = border_fg
                br[c1] = fill_bg
            elif r == r1:
                cr[c0] = "╰"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = "─"
                    fr[c] = border_fg
                    br[c] = fill_bg
                cr[c1] = "╯"
                fr[c1] = border_fg
                br[c1] = fill_bg
            else:
                cr[c0] = "│"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = " "
                    fr[c] = None
                    br[c] = fill_bg
                cr[c1] = "│"
                fr[c1] = border_fg
                br[c1] = fill_bg
        if title:
            t_str = f" {title} "[: max(0, (c1 - c0) - 2)]
            cr = ch_buf[r0]
            fr = fg_buf[r0]
            for i, ch in enumerate(t_str):
                cr[c0 + 2 + i] = ch
                fr[c0 + 2 + i] = title_fg

    def _bin_colors(self, mv):
        th = self.theme
        bg0 = th["bg"]
        if mv >= 10.0:
            return th["gold"], _lerp_rgb(bg0, th["bad"], 0.30)
        if mv >= 2.5:
            return th["warn"], _lerp_rgb(bg0, th["warn"], 0.22)
        if mv >= 1.0:
            return th["good"], _lerp_rgb(bg0, th["good"], 0.18)
        return th["muted"], _lerp_rgb(bg0, th["panel"], 0.85)

    @staticmethod
    def _fmt_mult(mv, width):
        if mv >= 100.0:
            s = f"{int(round(mv))}x"
        elif mv >= 10.0:
            s = f"{int(round(mv))}x" if width <= 4 else f"{mv:.1f}x"
        else:
            s = f"{mv:.1f}x"
        if len(s) > width:
            s = f"{int(round(mv))}x"[:width]
        return s.center(width)

    def _draw_help_overlay(self, ch_buf, fg_buf, bg_buf):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("PLINKO PYRAMID — NEON PACHINKO CABINET", th["gold"]),
            ("", th["text"]),
            ("GOAL: Drop glowing spheres through 12 rows of binomial pins", th["text"]),
            ("into high-multiplier edge buckets (99.0% Provably Fair RTP).", th["text"]),
            ("", th["text"]),
            ("BALL RISK COLOR-CODING (preserved mid-flight!):", th["accent"]),
            ("  ● Emerald   LOW  risk  (steady ~0.6x center, ~7x edges)", th["good"]),
            ("  ● Gold      MED  risk  (balanced ~0.3x center, ~30x edges)", th["gold"]),
            ("  ● Ruby      HIGH risk  (extreme ~0.1x center, ~140x+ edges)", th["bad"]),
            ("  ◆ / ✦       Neon pin (flashes bright on bounce)", th["accent2"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [Space / Enter] Drop 1 sphere", th["text"]),
            ("  [c / x]         Rapid Volley x3 spheres", th["gold"]),
            ("  [5]             Mega-Volley x5 spheres", th["accent2"]),
            ("  [↑ / ↓]         Adjust stake (25 / 50 / 100 / 250 / 500)", th["text"]),
            ("  [← / → / 1-3]   Select Risk: [1]LOW  [2]MED  [3]HIGH", th["warn"]),
            ("  [r] Reset histogram   [t] Theme   [?] Close Manual", th["muted"]),
            ("", th["text"]),
            ("HISTOGRAM: Bars below buckets track live hits vs binomial curve.", th["muted"]),
            ("  Press [?], [Esc], or [Space] to return to the Pyramid.", th["gold"]),
        ]
        bw = min(w - 4, 68)
        bh = min(h - 2, len(lines) + 2)
        r0 = max(1, (h - bh) // 2)
        c0 = max(2, (w - bw) // 2)
        modal_bg = _lerp_rgb(th["bg"], th["panel"], 0.92)
        self._render_box(ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, "PACHINKO CABINET MANUAL [?]", th["accent2"], th["gold"], modal_bg)
        for i, (txt, col) in enumerate(lines[: bh - 2]):
            self._put_str(ch_buf, fg_buf, bg_buf, r0 + 1 + i, c0 + 2, txt, col, modal_bg, max_x=c0 + bw - 2)

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0.0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0.0 else 0

        stage_w = lay["stage_w"]
        step_x = lay["step_x"]
        cx = lay["cx"]
        pulse = 0.5 + 0.5 * math.sin(self.t * 5.0)
        mults = self.mult_tables[self.risk_idx]
        r_name, r_ck, _, _, _ = _RISK_SPECS[self.risk_idx]
        r_col = th[r_ck]

        # 1) Sculpted Neon Dispenser Funnel above Pyramid Apex
        nr_r = lay["nozzle_r"]
        if lay["top_peg_r"] - nr_r >= 2:
            q_cnt = len(self.balls)
            noz1 = f"╔═══ {q_cnt:2d} IN AIR ═══╗" if step_x >= 8 else "╔═══▼═══╗"
            noz2 = "╲       ▼       ╱" if step_x >= 8 else " ╲  ▼  ╱ "
            self._put_str(ch_buf, fg_buf, bg_buf, nr_r, cx - len(noz1) // 2, noz1, th["accent"], max_x=stage_w - 1)
            self._put_str(ch_buf, fg_buf, bg_buf, nr_r + 1, cx - len(noz2) // 2, noz2, _lerp_rgb(r_col, th["gold"], pulse), max_x=stage_w - 1)
        else:
            noz = "╲ ▼ ╱"
            self._put_str(ch_buf, fg_buf, bg_buf, nr_r, cx - len(noz) // 2, noz, _lerp_rgb(r_col, th["gold"], pulse), max_x=stage_w - 1)

        # 2) Glowing Sculpted Pachinko Pins (bold ◆ / ◉ instead of invisible tiny dots!)
        pin_idle_c = _lerp_rgb(th["accent"], th["accent2"], 0.25 + 0.25 * pulse)
        pin_sym = "◉" if step_x >= 8 else "◆"
        for r_i in range(self.num_rows):
            for p_i in range(r_i + 1):
                px, py = self._peg_xy(r_i, p_i)
                ri = int(round(py)) + sh_y
                ci = int(round(px)) + sh_x
                if 1 <= ri < lay["bucket_top"] and 1 <= ci < stage_w - 1:
                    g = self.peg_glow.get((r_i, p_i), 0.0)
                    if g > 0.0:
                        pcol = _lerp_rgb(th["accent"], th["gold"], g)
                        ch_buf[ri][ci] = "✦" if g > 0.45 else "◎"
                        fg_buf[ri][ci] = pcol
                    else:
                        ch_buf[ri][ci] = pin_sym
                        fg_buf[ri][ci] = pin_idle_c

        # 3) Color-Coded Multi-Row Sculpted Multiplier Buckets + Hit Counters!
        bt = lay["bucket_top"]
        bh = lay["bucket_h"]
        bw_cell = max(3, step_x - (1 if step_x >= 6 else 0))
        for j, mv in enumerate(mults):
            bx = int(round(self._bin_x(j)))
            x0 = bx - bw_cell // 2
            fl = self.bin_flash[j]
            fg0, bg0 = self._bin_colors(mv)
            fg = _lerp_rgb(fg0, th["text"], fl)
            bg_c = _lerp_rgb(bg0, th["gold"] if mv >= 1.0 else th["bad"], fl * 0.65)
            tok = self._fmt_mult(mv, bw_cell - (2 if bh >= 3 else 0))
            if bh >= 3 and bw_cell >= 5:
                in_w = bw_cell - 2
                top_s = "╭" + ("─" * in_w) + "╮"
                mid_s = "│" + tok + "│"
                hits_n = self.bin_hits[j]
                h_lbl = (f"{hits_n}h" if in_w < 5 else f"{hits_n} hit").center(in_w)
                bot_s = "╰" + h_lbl[:in_w] + "╯"
                self._put_str(ch_buf, fg_buf, bg_buf, bt, x0, top_s, fg, bg_c, max_x=stage_w - 1)
                self._put_str(ch_buf, fg_buf, bg_buf, bt + 1, x0, mid_s, th["text"] if fl > 0.25 else fg, bg_c, max_x=stage_w - 1)
                self._put_str(ch_buf, fg_buf, bg_buf, bt + 2, x0, bot_s, th["gold"] if hits_n > 0 else th["muted"], bg_c, max_x=stage_w - 1)
            else:
                self._put_str(ch_buf, fg_buf, bg_buf, bt, x0, tok, fg, bg_c, max_x=stage_w - 1)

        # 4) Wide Empirical Hit Distribution Histogram RIGHT below Buckets (ZERO void!)
        hh = lay["hist_h"]
        if hh >= 2:
            bar_top = lay["hist_top"] + (1 if hh >= 4 else 0)
            bar_bot = lay["hist_bot"]
            bar_rows = max(1, bar_bot - bar_top + 1)
            max_hits = max(1, max(self.bin_hits))
            max_wt = max(self.bin_weights)
            bar_w = max(1, min(6, bw_cell - 2)) if step_x >= 6 else 1
            for j, mv in enumerate(mults):
                bx = int(round(self._bin_x(j)))
                fg0, _ = self._bin_colors(mv)
                h_cnt = self.bin_hits[j]
                # Empirical bar height
                frac = (h_cnt / float(max_hits)) if h_cnt > 0 else 0.0
                levels = int(round(frac * bar_rows * 2.0))
                bar_col = _lerp_rgb(th["accent"], fg0, 0.55) if h_cnt > 0 else _lerp_rgb(th["bg"], th["border"], 0.45)
                bx0 = bx - bar_w // 2
                for hr in range(bar_rows):
                    rr_h = bar_bot - hr
                    lvl = levels - hr * 2
                    if lvl >= 2:
                        seg = "█" * bar_w
                        self._put_str(ch_buf, fg_buf, bg_buf, rr_h, bx0, seg, bar_col, max_x=stage_w - 1)
                    elif lvl == 1:
                        seg = "▄" * bar_w
                        self._put_str(ch_buf, fg_buf, bg_buf, rr_h, bx0, seg, bar_col, max_x=stage_w - 1)
                    elif hr == 0 and h_cnt == 0:
                        self._put_str(ch_buf, fg_buf, bg_buf, rr_h, bx0, "─" * bar_w, _lerp_rgb(th["bg"], th["border"], 0.55), max_x=stage_w - 1)

                # Theoretical Binomial Bell Curve marker (◆) overlaid cleanly!
                theo_r = bar_bot - int(round((self.bin_weights[j] / max_wt) * (bar_rows - 1)))
                if bar_top <= theo_r <= bar_bot and 1 <= bx < stage_w - 1:
                    if ch_buf[theo_r][bx] in (" ", "─"):
                        ch_buf[theo_r][bx] = "◇"
                        fg_buf[theo_r][bx] = th["accent2"]

        # 5) Subtle sparks (drawn BEFORE active balls so spheres stay crisp!)
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            ri = int(round(py))
            ci = int(round(px))
            if 2 <= ri < h - 1 and 1 <= ci < stage_w - 1:
                ch_buf[ri][ci] = pch
                fg_buf[ri][ci] = _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # 6) Smooth Risk-Color-Coded Spheres & Trails (crystal-clear tracking!)
        for b in self.balls:
            if b["prog"] < 0.0:
                continue
            b_ck = _RISK_SPECS[b["risk"]][1]
            b_col = th[b_ck]
            tr = b["trail"]
            n_tr = max(1, len(tr))
            for ti, (tx, ty) in enumerate(tr[:-1]):
                frac = (ti + 1) / float(n_tr)
                ri = int(round(ty)) + sh_y
                ci = int(round(tx)) + sh_x
                if 1 <= ri < lay["bucket_top"] and 1 <= ci < stage_w - 1:
                    tch = "○" if frac > 0.65 else ("°" if frac > 0.35 else "·")
                    ch_buf[ri][ci] = tch
                    fg_buf[ri][ci] = _lerp_rgb(th["bg2"], b_col, 0.35 + 0.65 * frac)
            bx, by = self._ball_xy(b)
            ri = max(1, min(lay["bucket_top"], int(round(by)) + sh_y))
            ci = max(1, min(stage_w - 2, int(round(bx)) + sh_x))
            ch_buf[ri][ci] = "●"
            fg_buf[ri][ci] = _lerp_rgb(b_col, th["text"], 0.35)

        # === RIGHT TELEMETRY HUD & PERSISTENT DROP LOG ===
        hx0 = lay["hud_x0"]
        hw = lay["hud_w"]
        hud_bg = _lerp_rgb(th["bg"], th["panel"], 0.72)
        cur_bet = _BET_TIERS[self.bet_idx]
        net_pl = self.total_won - self.total_bet
        emp_rtp = (self.total_won / float(self.total_bet) * 100.0) if self.total_bet > 0 else 0.0
        theo_rtp = self.rtp_tables[self.risk_idx] * 100.0

        if h >= 22:
            cur_y = 1
            # 1) PACHINKO CONTROL BOX
            b1_h = 9 if h >= 30 else 8
            self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b1_h, hw, "PACHINKO CONTROL", th["border"], th["accent2"], hud_bg)
            ix, imax = hx0 + 2, hx0 + hw - 2

            bk_s = f"BANK  {self.bankroll:6d} CR"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, bk_s, th["gold"], hud_bg, max_x=imax)
            if self.delta_t > 0.0 and self.delta_txt:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, self.delta_txt, th.get(self.delta_kind, th["good"]), hud_bg, max_x=imax)
            else:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, f"PEAK {self.best}", th["muted"], hud_bg, max_x=imax)

            # Risk Profile pills [1]LOW [2]MED [3]HIGH
            rx = ix
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, rx, "RISK:", th["muted"], hud_bg, max_x=imax)
            rx += 6
            for ri_i, (rn, rck, _, _, _) in enumerate(_RISK_SPECS):
                em = self.mult_tables[ri_i][0]
                tok = f"[{ri_i + 1}]{rn}({em:.0f}x)" if hw >= 42 else f"[{ri_i + 1}]{rn}"
                if rx + len(tok) > imax:
                    break
                rc = th[rck]
                if ri_i == self.risk_idx:
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, rx, tok, rc, _lerp_rgb(hud_bg, rc, 0.24), max_x=imax)
                else:
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, rx, tok, th["muted"], hud_bg, max_x=imax)
                rx += len(tok) + 1

            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, ix, f"STAKE {cur_bet:4d} CR [↑/↓] │ ACTIVE BALLS: {len(self.balls):2d}/24", th["accent"], hud_bg, max_x=imax)
            last_s = f"{self.last_mult:.1f}x" if self.last_mult > 0 else "--"
            pl_s = f"+{net_pl}" if net_pl >= 0 else f"{net_pl}"
            self._put_str(
                ch_buf, fg_buf, bg_buf, cur_y + 4, ix,
                f"LAST HIT: {last_s:<6s} │ NET P&L: {pl_s} CR",
                th.get(self.last_hit_kind, th["text"]), hud_bg, max_x=imax,
            )
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 5, ix, f"BALL COLOR: ●=LOW  ●=MED  ●=HIGH", th["muted"], hud_bg, max_x=imax)
            # Color the 3 legend bullets properly!
            b_leg = ix + 12
            if b_leg + 15 < imax:
                ch_buf[cur_y + 5][b_leg] = "●"
                fg_buf[cur_y + 5][b_leg] = th["good"]
                ch_buf[cur_y + 5][b_leg + 7] = "●"
                fg_buf[cur_y + 5][b_leg + 7] = th["gold"]
                ch_buf[cur_y + 5][b_leg + 14] = "●"
                fg_buf[cur_y + 5][b_leg + 14] = th["bad"]

            if b1_h >= 9:
                btn = " [Space] x1  [c] VOLLEY x3  [5] MEGA x5 "
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 7, ix, btn[: max(4, imax - ix)], th["gold"], _lerp_rgb(hud_bg, th["accent2"], 0.20), max_x=imax)
            cur_y += b1_h

            # 2) SESSION STATS & PROVABLY FAIR BOX
            b2_h = 6 if h >= 28 else 5
            if cur_y + b2_h < h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b2_h, hw, "TELEMETRY & PROVABLY FAIR", th["border"], th["accent"], hud_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, f"DROPS {self.total_drops:5d} │ MAX HIT {self.max_mult_hit:5.1f}x │ 12 ROWS", th["text"], hud_bg, max_x=imax)
                emp_s = f"{emp_rtp:5.1f}%" if self.total_bet > 0 else "  -- %"
                self._put_str(
                    ch_buf, fg_buf, bg_buf, cur_y + 2, ix,
                    f"THEO RTP {theo_rtp:4.1f}% │ LIVE RTP {emp_s}",
                    th["good"] if emp_rtp >= 95.0 or self.total_bet == 0 else th["warn"], hud_bg, max_x=imax,
                )
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, ix, f"COMMIT {self.commit_short}.. · NONCE #{self.nonce}", th["muted"], hud_bg, max_x=imax)
                if b2_h >= 6:
                    st_col = th.get(self.status_kind, th["accent"])
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 4, ix, self.status_msg, st_col, hud_bg, max_x=imax)
                cur_y += b2_h

            # 3) PERSISTENT DROP EVENT LOG
            log_h = (h - 1) - cur_y
            if log_h >= 4:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, log_h, hw, "DROP EVENT LOG", th["border"], th["gold"], hud_bg)
                for li, (ltxt, lkind) in enumerate(self.log_lines[: log_h - 2]):
                    lcol = th.get(lkind, th["text"])
                    if li >= 3:
                        lcol = _lerp_rgb(lcol, th["muted"], 0.35)
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1 + li, ix, f"▸ {ltxt}", lcol, hud_bg, max_x=imax)
        else:
            # Compact HUD for 80x20
            ix, imax = hx0 + 1, w - 1
            compact = [
                (f"BANK {self.bankroll} CR", th["gold"]),
                (f"RISK {r_name} [←→/1-3]", r_col),
                (f"BET  {cur_bet} [↑↓]", th["accent"]),
                (f"BALLS {len(self.balls):2d}/24", th["gold"]),
                (f"DROPS {self.total_drops} · MAX {self.max_mult_hit:.1f}x", th["text"]),
                (f"RTP {theo_rtp:.1f}% / {emp_rtp:.0f}%", th["good"]),
                ("[Space]x1 [c]x3 [5]x5", th["accent2"]),
                ("─" * max(8, imax - ix), th["border"]),
            ]
            for ltxt, lkind in self.log_lines[:9]:
                compact.append((f"▸ {ltxt}", th.get(lkind, th["text"])))
            for li, (txt, col) in enumerate(compact):
                if 1 + li < h - 1:
                    self._put_str(ch_buf, fg_buf, bg_buf, 1 + li, ix, txt, col, hud_bg, max_x=imax)

        # === TOP HUD BAR (Row 0) ===
        left_h = f" ◆ NEON PACHINKO PYRAMID │ 12 ROWS │ {r_name} RISK │ PF #{self.nonce}"
        delta_s = f" ({self.delta_txt})" if (self.delta_t > 0.0 and self.delta_txt) else ""
        right_h = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} │ [?] HELP "
        rhx = max(2, w - len(right_h))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, 0, left_h, th["accent2"], th["panel"], max_x=max(2, rhx - 1))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, rhx, right_h, th["gold"], th["panel"], max_x=w)

        # === BOTTOM HITS STRIP (Row h-1, strictly INSIDE h!) ===
        bot_r = h - 1
        hx = 1
        self._put_str(ch_buf, fg_buf, bg_buf, bot_r, hx, "HITS: ", th["muted"], th["bg2"], max_x=w)
        hx += 6
        hint_r = " [Space]x1 [c]x3 [5]x5 [↑↓]Bet [1-3]Risk [r]Clear [?]Help "
        lim_h = max(hx, w - len(hint_r) - 1)
        if not self.history:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, hx, "Press [Space] or [c] to drop glowing spheres...", th["muted"], th["bg2"], max_x=lim_h)
        else:
            for hv, _, _ in self.history:
                tok = f" {hv:.1f}x " if hv < 10.0 else f" {int(round(hv))}x "
                if hx + len(tok) + 1 >= lim_h:
                    break
                hc = th["gold"] if hv >= 5.0 else (th["good"] if hv >= 1.0 else th["bad"])
                hb = _lerp_rgb(th["bg2"], hc, 0.20)
                self._put_str(ch_buf, fg_buf, bg_buf, bot_r, hx, tok, hc, hb, max_x=lim_h)
                hx += len(tok) + 1
        if lim_h < w:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, max(hx, w - len(hint_r)), hint_r, th["muted"], th["bg2"], max_x=w)

        if self.show_help:
            self._draw_help_overlay(ch_buf, fg_buf, bg_buf)

        return self._encode_rle(ch_buf, fg_buf, bg_buf, use_color)

    def _encode_rle(self, ch_buf, fg_buf, bg_buf, use_color):
        if not use_color:
            return ["".join(row) for row in ch_buf]
        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()
        w = self.w
        rows = []
        for r in range(self.h):
            cr = ch_buf[r]
            fr = fg_buf[r]
            br = bg_buf[r]
            out = []
            append = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = fr[c]
                bg = br[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg or bg != cur_bg:
                        if c > run_start:
                            append("".join(cr[run_start:c]))
                        run_start = c
                        key = (fg, bg)
                        seq = cache.get(key)
                        if seq is None:
                            if fg is None:
                                seq = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            else:
                                seq = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            cache[key] = seq
                        append(seq)
                        cur_fg = fg
                        cur_bg = bg
            if run_start < w:
                append("".join(cr[run_start:w]))
            append("\x1b[0m")
            rows.append("".join(out))
        return rows
