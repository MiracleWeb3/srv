import hashlib
import hmac
import math
import random
import secrets
import time


_SENTINEL = object()

_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)

_BET_TIERS = (25, 50, 100, 250, 500, 1000)
_DICE_PRESETS = (10.0, 25.0, 50.0, 75.0, 90.0)
_LIMBO_TARGETS = (1.10, 1.25, 1.50, 2.00, 3.00, 5.00, 10.0, 25.0, 50.0, 100.0)
_LIMBO_PRESET_IDXS = (2, 3, 5, 6, 8)  # 1.5x, 2x, 5x, 10x, 50x
_MODES = ("DICE_UNDER", "DICE_OVER", "LIMBO")

_DEFAULT_THEME = {
    "key": "quantum",
    "name": "QUANTUM LAB",
    "bg": (7, 11, 18),
    "bg2": (12, 18, 29),
    "panel": (15, 23, 38),
    "border": (48, 86, 124),
    "text": (236, 246, 255),
    "muted": (122, 152, 184),
    "accent": (54, 238, 255),
    "accent2": (166, 128, 255),
    "good": (82, 244, 162),
    "warn": (250, 206, 78),
    "bad": (252, 74, 102),
    "gold": (255, 230, 104),
}

_FONT_BIG = {
    "0": ("████", "█  █", "█  █", "█  █", "████"),
    "1": (" ▄█ ", "  █ ", "  █ ", "  █ ", " ███"),
    "2": ("████", "   █", "████", "█   ", "████"),
    "3": ("████", "   █", " ▀██", "   █", "████"),
    "4": ("█  █", "█  █", "████", "   █", "   █"),
    "5": ("████", "█   ", "████", "   █", "████"),
    "6": ("████", "█   ", "████", "█  █", "████"),
    "7": ("████", "   █", "  █ ", " █  ", " █  "),
    "8": ("████", "█  █", "████", "█  █", "████"),
    "9": ("████", "█  █", "████", "   █", "████"),
    ".": ("  ", "  ", "  ", "  ", "██"),
    "x": ("    ", "▀▄▄▀", " ██ ", "▄▀▀▄", "    "),
}

_FONT_MED = {
    "0": ("█▀█", "█ █", "█▄█"),
    "1": ("▄█ ", " █ ", "▄█▄"),
    "2": ("▀▀█", "▄▀ ", "█▄▄"),
    "3": ("▀▀█", " ▀█", "▄▄█"),
    "4": ("█ █", "▀▀█", "  █"),
    "5": ("█▀▀", "▀▀█", "▄▄█"),
    "6": ("█▀▀", "█▀█", "█▄█"),
    "7": ("▀▀█", "  █", "  █"),
    "8": ("█▀█", "█▄█", "█▄█"),
    "9": ("█▀█", "▀▀█", "▄▄█"),
    ".": (" ", " ", "▄"),
    "x": ("   ", "▀▄▀", "▄▀▄"),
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


class Game:
    V2_KEYS = True
    TITLE = "DICE // LIMBO LAB"
    CONTROLS = "[Space/Enter] Бросок · [←/→] Цель · [↑/↓] Ставка · [1-5] Пресеты · [6/e] Режим · [c] SIM 10K · [r] Сброс · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-quantum"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:10]

        self.bankroll = 1000
        self.bet_idx = 2  # 100 CR
        self.best = 1000
        self.score = 1000.0
        self.total_rolls = 0
        self.total_wins = 0

        self.mode_idx = 0  # DICE_UNDER | DICE_OVER | LIMBO
        self.dice_target = 50.0  # 2..98
        self.limbo_idx = 3       # 2.00x

        # Honest non-spoiling roll animation state
        self.rolling = False
        self.roll_anim_t = 0.0
        self.roll_anim_dur = 0.16
        self.roll_start_val = 50.0
        self.pending_roll = None  # dict with finalized outcome until anim completes

        self.last_roll = 42.18
        self.disp_roll = 42.18
        self.last_limbo = 2.34
        self.disp_limbo = 2.34
        self.last_win = None  # None = ready, True = win, False = miss
        self.last_delta = 0
        self.recent_dice = [42.18, 71.04, 18.65, 63.40, 29.10]
        self.history = [
            (42.18, True, "DICE_UNDER"),
            (71.04, False, "DICE_UNDER"),
            (18.65, True, "DICE_UNDER"),
            (63.40, False, "DICE_UNDER"),
        ]

        # 10,000-round Martingale Backtester (debounced so ←/→ never stalls!)
        self.sim_curve = []
        self.sim_ruin_pct = 0.0
        self.sim_max_streak = 0
        self.sim_avg_end = 0
        self.sim_peak_bal = 1000
        self.sim_buckets = [0, 0, 0, 0]
        self.sim_flash = 0.0
        self.sim_reveal = 1.0
        self.sim_runs = 0
        self.sim_dirty_t = -1.0

        self.status_msg = "QUANTUM CHAMBER ARMED · [Space] ROLL · [←→] TARGET · [↑↓] BET"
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
        self._run_martingale_10k(from_user=False)
        self._log("QUANTUM LAB ONLINE · 1000 CR · UNDER 50.0", "accent")

    @property
    def mode(self):
        return _MODES[self.mode_idx]

    @property
    def bet(self):
        return _BET_TIERS[self.bet_idx]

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
        # Upper half = Quantum Probability Chamber (~52% height)
        # Lower half = Telemetry & Martingale Backtest Bay (~44% height)
        if h >= 32:
            upper_h = max(16, int((h - 2) * 0.53))
        elif h >= 24:
            upper_h = max(12, int((h - 2) * 0.52))
        else:
            upper_h = max(8, min(10, (h - 2) // 2 + 1))
        upper_top = 1
        upper_bot = upper_top + upper_h - 1
        lower_top = upper_bot + 1
        lower_bot = h - 2
        lower_h = max(4, lower_bot - lower_top + 1)

        # Lower 3-bay widths (or 2-bay on compact)
        if wide:
            bay_sim_w = int(w * 0.45)
            bay_diag_w = int(w * 0.25)
            bay_log_w = max(24, w - bay_sim_w - bay_diag_w - 2)
        elif w >= 88:
            bay_sim_w = int(w * 0.44)
            bay_diag_w = int(w * 0.26)
            bay_log_w = max(20, w - bay_sim_w - bay_diag_w - 2)
        else:
            bay_sim_w = max(24, int(w * 0.46))
            bay_diag_w = max(18, int(w * 0.28))
            bay_log_w = max(14, w - bay_sim_w - bay_diag_w - 2)

        return {
            "wide": wide,
            "upper_top": upper_top,
            "upper_bot": upper_bot,
            "upper_h": upper_h,
            "lower_top": lower_top,
            "lower_bot": lower_bot,
            "lower_h": lower_h,
            "bay_sim_x0": 1,
            "bay_sim_w": bay_sim_w,
            "bay_diag_x0": 1 + bay_sim_w,
            "bay_diag_w": bay_diag_w,
            "bay_log_x0": 1 + bay_sim_w + bay_diag_w,
            "bay_log_w": bay_log_w,
        }

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]

        self._lay = self._compute_layout()
        ch_buf = [[" "] * w for _ in range(h)]
        fg_buf = [[None] * w for _ in range(h)]
        bg_buf = [[bg] * w for _ in range(h)]

        for r in range(h):
            if r == 0:
                bg_buf[r] = [panel] * w
            elif r == h - 1:
                bg_buf[r] = [bg2] * w
            else:
                frac = r / float(max(1, h - 2))
                bg_buf[r] = [_lerp_rgb(bg, bg2, frac)] * w

        self._bg_ch = ch_buf
        self._bg_fg = fg_buf
        self._bg_bg = bg_buf

    def _pf_float(self, tag="roll"):
        self.nonce += 1
        msg = f"{self.client_seed}:{tag}:{self.nonce}".encode()
        dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        bits52 = int.from_bytes(dig[:7], "big") >> 4
        return bits52 / float(1 << 52)

    def _current_prob_mult(self):
        m = self.mode
        if m == "DICE_UNDER":
            prob = self.dice_target / 100.0
            mult = math.floor((99.0 / max(1.0, self.dice_target)) * 100.0) / 100.0
            return prob, mult
        if m == "DICE_OVER":
            win_span = max(1.0, 100.0 - self.dice_target)
            prob = win_span / 100.0
            mult = math.floor((99.0 / win_span) * 100.0) / 100.0
            return prob, mult
        mult = _LIMBO_TARGETS[self.limbo_idx]
        prob = min(0.99, 0.99 / mult)
        return prob, mult

    def _run_martingale_10k(self, from_user=False):
        """Fast 10,000-round Martingale Backtester (20 sessions x 500 rounds)."""
        prob, mult = self._current_prob_mult()
        self.sim_runs += 1
        seed_int = int.from_bytes(
            hmac.new(
                self.server_seed.encode(),
                f"sim10k:{self.sim_runs}:{self.nonce}".encode(),
                hashlib.sha256,
            ).digest()[:8],
            "big",
        )
        rng = random.Random(seed_int)
        base_bet = 15.0
        table_cap = 640.0
        start_bal = 1000.0
        sessions = 20
        rds_per = 500

        ruins = 0
        max_streak = 0
        end_total = 0.0
        peak_bal = start_bal
        buckets = [0, 0, 0, 0]
        best_curve = None
        rnd = rng.random
        mult_m1 = mult - 1.0

        for _ in range(sessions):
            bal = start_bal
            bet = base_bet
            streak = 0
            trace = [bal]
            ruined = False
            for r_i in range(rds_per):
                if bal < base_bet:
                    ruined = True
                    bal = 0.0
                    if (r_i & 1) == 0:
                        trace.append(0.0)
                    continue
                wager = bet if bet < bal else bal
                if wager > table_cap:
                    wager = table_cap
                if rnd() < prob:
                    bal += wager * mult_m1
                    if bal > peak_bal:
                        peak_bal = bal
                    bet = base_bet
                    streak = 0
                else:
                    bal -= wager
                    streak += 1
                    if streak > max_streak:
                        max_streak = streak
                    bet *= 2.0
                    if bet > table_cap:
                        bet = table_cap
                if (r_i & 1) == 0:
                    trace.append(bal)
            if ruined or bal < base_bet:
                ruins += 1
                buckets[0] += 1
            elif bal < start_bal:
                buckets[1] += 1
            elif bal < start_bal * 2.0:
                buckets[2] += 1
            else:
                buckets[3] += 1
            end_total += bal
            if best_curve is None or (ruined and best_curve[-1] > 0.0):
                best_curve = trace

        self.sim_curve = best_curve or [start_bal]
        self.sim_ruin_pct = (ruins / float(sessions)) * 100.0
        self.sim_max_streak = max_streak
        self.sim_avg_end = int(round(end_total / sessions))
        self.sim_peak_bal = int(round(peak_bal))
        self.sim_buckets = buckets
        self.sim_flash = 0.50
        self.sim_reveal = 0.10 if from_user else 0.40
        self.sim_dirty_t = -1.0
        if from_user:
            self.border_flash = 0.24
            self.border_flash_col = 51
            self.sfx.play("laser")
            self._set_status(
                f"SIM 10K #{self.sim_runs}: RUIN {self.sim_ruin_pct:.0f}% · MAX {max_streak}L · AVG {self.sim_avg_end} CR",
                "accent",
            )
            self._log(f"SIM 10K #{self.sim_runs}: RUIN {self.sim_ruin_pct:.0f}% MAX {max_streak}L", "accent2")

    def _finish_pending_roll(self):
        p = self.pending_roll
        if p is None:
            return
        self.pending_roll = None
        self.rolling = False
        self.roll_anim_t = 0.0

        rmode = p["mode"]
        val = p["val"]
        won = p["won"]
        mult = p["mult"]
        stake = p["stake"]
        tgt_s = p["tgt_s"]
        nonce = p["nonce"]

        if rmode == "LIMBO":
            self.last_limbo = val
            self.disp_limbo = val
        else:
            self.last_roll = val
            self.disp_roll = val
            self.recent_dice.insert(0, val)
            self.recent_dice = self.recent_dice[:5]

        self.last_win = won
        self.history.insert(0, (val, won, rmode))
        self.history = self.history[:24]
        self.total_rolls += 1

        if won:
            payout = int(round(stake * mult))
            profit = payout - stake
            self.bankroll += payout
            self.total_wins += 1
            self.last_delta = profit
            self.score = float(self.bankroll)
            self.best = max(self.best, self.bankroll)
            self.border_flash = 0.24
            self.border_flash_col = 226 if mult >= 3.0 else 82
            self.sfx.play("win" if mult >= 3.0 else "coin")
            self._flash_delta(f"+{profit} CR ({mult:.2f}x)", "good")
            if rmode == "LIMBO":
                self._set_status(f"LIMBO {val:.2f}x >= {tgt_s} · HIT +{profit} CR ({mult:.2f}x)!", "good")
                self._log(f"#{nonce} LIMBO {val:6.2f}x >={tgt_s} +{profit} CR", "good")
            else:
                op = "<" if rmode == "DICE_UNDER" else ">"
                self._set_status(f"ROLL {val:05.2f} {op} {tgt_s} · WIN +{profit} CR ({mult:.2f}x)!", "good")
                self._log(f"#{nonce} DICE {val:05.2f} {op}{tgt_s} +{profit} CR", "good")
        else:
            self.last_delta = -stake
            self.score = float(self.bankroll)
            self.shake_t = 0.16
            self.shake_mag = 1.0
            self.border_flash = 0.18
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._flash_delta(f"-{stake} CR", "bad")
            if rmode == "LIMBO":
                self._set_status(f"LIMBO {val:.2f}x < {tgt_s} · MISS -{stake} CR", "bad")
                self._log(f"#{nonce} LIMBO {val:6.2f}x <{tgt_s} -{stake} CR", "bad")
            else:
                op = ">=" if rmode == "DICE_UNDER" else "<="
                self._set_status(f"ROLL {val:05.2f} {op} {tgt_s} · MISS -{stake} CR", "bad")
                self._log(f"#{nonce} DICE {val:05.2f} {op}{tgt_s} -{stake} CR", "bad")

    def _start_roll(self):
        # If previous roll animation is still running, finish it cleanly right now (zero lag spam!)
        if self.rolling:
            self._finish_pending_roll()

        if self.bankroll < _BET_TIERS[0]:
            self.bankroll = 1000
            self.score = float(self.bankroll)
            self._flash_delta("RELOAD +1000 CR", "gold")
            self._log("RELOAD +1000 CR (Lab Grant)", "gold")
            self.border_flash = 0.28
            self.border_flash_col = 226
            self.sfx.play("boost")

        stake = self.bet
        if stake > self.bankroll:
            best_i = 0
            for i, bv in enumerate(_BET_TIERS):
                if bv <= self.bankroll:
                    best_i = i
            self.bet_idx = best_i
            stake = _BET_TIERS[best_i]
            self._log(f"BET AUTO-FIT -> {stake} CR", "warn")

        self.bankroll -= stake
        self.score = float(self.bankroll)

        rmode = self.mode
        _, mult = self._current_prob_mult()
        u = self._pf_float("limbo" if rmode == "LIMBO" else "dice")

        if rmode == "LIMBO":
            raw = 0.99 / max(1e-6, 1.0 - min(0.9999, u))
            val = min(999.99, max(1.00, math.floor(raw * 100.0) / 100.0))
            won = val >= mult
            tgt_s = f"{mult:.2f}x"
            self.roll_start_val = self.disp_limbo
        else:
            val = math.floor(u * 10000.0) / 100.0
            won = (val < self.dice_target) if rmode == "DICE_UNDER" else (val > self.dice_target)
            tgt_s = f"{self.dice_target:.0f}"
            self.roll_start_val = self.disp_roll

        self.pending_roll = {
            "mode": rmode,
            "val": val,
            "won": won,
            "mult": mult,
            "stake": stake,
            "tgt_s": tgt_s,
            "nonce": self.nonce,
        }
        self.rolling = True
        self.roll_anim_t = self.roll_anim_dur
        self.sfx.play("select")
        self._set_status(f"QUANTUM ROLLING #{self.nonce} (STAKE {stake} CR)...", "accent")

    def _adjust_target(self, delta):
        if self.mode == "LIMBO":
            self.limbo_idx = max(0, min(len(_LIMBO_TARGETS) - 1, self.limbo_idx + delta))
            prob, mult = self._current_prob_mult()
            self._set_status(f"LIMBO TARGET -> {mult:.2f}x (WIN {prob * 100:.1f}%)", "gold")
        else:
            self.dice_target = max(2.0, min(98.0, self.dice_target + delta))
            prob, mult = self._current_prob_mult()
            dir_s = "UNDER" if self.mode == "DICE_UNDER" else "OVER"
            self._set_status(f"DICE {dir_s} {self.dice_target:.0f} -> {mult:.2f}x (WIN {prob * 100:.1f}%)", "accent")
        self.sim_dirty_t = 0.25  # Debounced! Zero frame stall while adjusting!
        self.sfx.play("select")

    def _cycle_mode(self):
        if self.rolling:
            self._finish_pending_roll()
        self.mode_idx = (self.mode_idx + 1) % len(_MODES)
        self.last_win = None
        self.last_delta = 0
        prob, mult = self._current_prob_mult()
        self.sim_dirty_t = 0.20
        self.sfx.play("deflect")
        lbl = self.mode.replace("_", " ")
        self._set_status(f"MODE -> {lbl} ({mult:.2f}x · WIN {prob * 100:.1f}%)", "accent2")
        self._log(f"MODE -> {lbl}", "accent2")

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
            if self.rolling:
                self._finish_pending_roll()
            self.total_rolls = 0
            self.total_wins = 0
            self.history.clear()
            self.recent_dice.clear()
            self.sfx.play("select")
            self._run_martingale_10k(from_user=False)
            self._set_status("LAB COUNTERS CLEARED · READY TO ROLL!", "accent")
            self._log("SESSION RESET", "muted")
            return

        # [↑/↓] Bet Size Management (the #1 missing feature fixed!)
        if action in ("up", "jump", "8"):
            self.bet_idx = min(len(_BET_TIERS) - 1, self.bet_idx + 1)
            self.sfx.play("select")
            self._set_status(f"STAKE SET -> {self.bet} CR", "accent")
            self._log(f"STAKE -> {self.bet} CR", "accent")
            return
        if action in ("down", "7"):
            self.bet_idx = max(0, self.bet_idx - 1)
            self.sfx.play("select")
            self._set_status(f"STAKE SET -> {self.bet} CR", "accent")
            self._log(f"STAKE -> {self.bet} CR", "accent")
            return

        # [←/→] Precision 1% Dice step (or Limbo tier step)
        if action == "left":
            self._adjust_target(-1)
            return
        if action == "right":
            self._adjust_target(1)
            return

        # [1-5] Quick win-chance / multiplier presets
        if action in ("1", "2", "3", "4", "5"):
            pi = int(action) - 1
            if self.mode == "LIMBO":
                self.limbo_idx = _LIMBO_PRESET_IDXS[pi]
            else:
                pct = _DICE_PRESETS[pi]
                self.dice_target = pct if self.mode == "DICE_UNDER" else (100.0 - pct)
            prob, mult = self._current_prob_mult()
            self.sim_dirty_t = 0.22
            self.sfx.play("select")
            self._set_status(f"PRESET [{action}] -> {mult:.2f}x (WIN {prob * 100:.1f}%)", "gold")
            return

        # [6] or [e]/[z]/[f] ("action") -> Cycle DICE UNDER / DICE OVER / LIMBO
        if action in ("6", "action"):
            self._cycle_mode()
            return

        # [Space]/[Enter] -> Execute Quantum Roll!
        if action in ("space", "enter"):
            self._start_roll()
            return

        # [c]/[x] -> Run fresh Martingale 10K simulation immediately
        if action == "slow":
            self._run_martingale_10k(from_user=True)
            return

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.sim_flash = max(0.0, self.sim_flash - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        if self.sim_reveal < 1.0:
            self.sim_reveal = min(1.0, self.sim_reveal + dt * 2.4)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        # Debounced Martingale 10K refresh after slider stops moving
        if self.sim_dirty_t > 0.0:
            self.sim_dirty_t -= dt
            if self.sim_dirty_t <= 0.0:
                self._run_martingale_10k(from_user=False)

        # Honest non-spoiling roll animation (smooth quantum sweep -> settles exactly at 0.0!)
        if self.rolling and self.pending_roll is not None:
            self.roll_anim_t -= dt
            if self.roll_anim_t <= 0.0:
                self._finish_pending_roll()
            else:
                frac = 1.0 - (self.roll_anim_t / max(0.01, self.roll_anim_dur))
                ease = 1.0 - (1.0 - frac) * (1.0 - frac)
                target_v = self.pending_roll["val"]
                jitter = (1.0 - ease) * math.sin(self.t * 65.0)
                if self.pending_roll["mode"] == "LIMBO":
                    base = self.roll_start_val + (min(25.0, target_v) - self.roll_start_val) * ease
                    self.disp_limbo = max(1.00, round(base + jitter * 1.8, 2))
                else:
                    base = self.roll_start_val + (target_v - self.roll_start_val) * ease
                    self.disp_roll = max(0.0, min(99.99, base + jitter * 14.0))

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

    def _draw_help_overlay(self, ch_buf, fg_buf, bg_buf):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("DICE // LIMBO LAB — QUANTUM PROBABILITY CHAMBER", th["gold"]),
            ("", th["text"]),
            ("MODES (press [6] or [e] to cycle):", th["accent"]),
            ("  DICE UNDER  Roll 0.00..99.99 < Target  (Mult = 99 / Target)", th["good"]),
            ("  DICE OVER   Roll 0.00..99.99 > Target  (Mult = 99 / (100-T))", th["accent"]),
            ("  LIMBO       Hit crash mult >= Target   (1.10x up to 100.0x)", th["gold"]),
            ("", th["text"]),
            ("SYMBOLS:", th["accent"]),
            ("  ███ / ░░░   Emerald WIN ZONE vs Ruby MISS ZONE", th["good"]),
            ("  ┃           Laser target threshold gate", th["gold"]),
            ("  ▼ ◆ ▲       Quantum roll needle (cyan while rolling!)", th["accent"]),
            ("  ⣿/⣶         Martingale 10,000-round backtest equity curve", th["accent2"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [Space / Enter] Execute Quantum Roll", th["good"]),
            ("  [↑ / ↓]         Adjust stake (25/50/100/250/500/1000 CR)", th["text"]),
            ("  [← / →]         Fine-tune target (1% Dice / tier Limbo)", th["text"]),
            ("  [1 .. 5]        Quick presets (10/25/50/75/90% or Limbo)", th["warn"]),
            ("  [6 / e]         Switch Mode (UNDER / OVER / LIMBO)", th["accent2"]),
            ("  [c / x]         Run fresh Martingale 10K backtest", th["accent"]),
            ("  [r] Reset log   [t] Theme   [?] Close Manual", th["muted"]),
        ]
        bw = min(w - 4, 68)
        bh = min(h - 2, len(lines) + 2)
        r0 = max(1, (h - bh) // 2)
        c0 = max(2, (w - bw) // 2)
        modal_bg = _lerp_rgb(th["bg"], th["panel"], 0.92)
        self._render_box(ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, "QUANTUM LAB MANUAL [?]", th["accent"], th["gold"], modal_bg)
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
        prob, mult = self._current_prob_mult()
        profit_on_win = int(round(self.bet * mult)) - self.bet
        hud_bg = _lerp_rgb(th["bg"], th["panel"], 0.72)

        # =====================================================================
        # UPPER TIER: QUANTUM PROBABILITY CHAMBER (THE MAIN HERO!)
        # =====================================================================
        ut = lay["upper_top"]
        uh = lay["upper_h"]
        mode_lbl = "DICE · ROLL UNDER" if self.mode == "DICE_UNDER" else ("DICE · ROLL OVER" if self.mode == "DICE_OVER" else "LIMBO · EXPONENTIAL TARGET")
        self._render_box(ch_buf, fg_buf, bg_buf, ut, 1, uh, w - 2, f"QUANTUM PROBABILITY CHAMBER │ {mode_lbl}", th["border"], th["accent"], hud_bg)

        # Honest visual state color (NEVER spoils outcome while rolling!)
        if self.rolling:
            res_col = th["accent"]
            badge_txt = " ◉ ROLLING... "
            badge_bg = _lerp_rgb(hud_bg, th["accent"], 0.22)
        elif self.last_win is None:
            res_col = th["accent"]
            badge_txt = " ◆ READY · [Space] "
            badge_bg = _lerp_rgb(hud_bg, th["accent"], 0.18)
        elif self.last_win:
            res_col = th["good"]
            badge_txt = f" ★ WIN +{max(0, self.last_delta)} CR "
            badge_bg = _lerp_rgb(hud_bg, th["good"], 0.22)
        else:
            res_col = th["bad"]
            badge_txt = f" ✕ MISS {self.last_delta} CR "
            badge_bg = _lerp_rgb(hud_bg, th["bad"], 0.24)

        val_str = f"{self.disp_limbo:.2f}x" if self.mode == "LIMBO" else f"{self.disp_roll:05.2f}"

        # Upper Hero Row: Giant Result Display + 3 KPI Cards on tall screens (uh >= 12)
        if uh >= 12 and w >= 86:
            font = _FONT_BIG if uh >= 15 else _FONT_MED
            f_h = 5 if uh >= 15 else 3
            art = [""] * f_h
            for gi, ch in enumerate(val_str):
                gl = font.get(ch, font["0"])
                sep = " " if gi > 0 else ""
                for lr in range(f_h):
                    art[lr] += sep + gl[lr]
            aw = len(art[0])
            res_w = max(aw + 6, 30)
            res_h = f_h + 3
            res_r0 = ut + 1
            res_c0 = 3
            res_bg = _lerp_rgb(th["bg"], res_col, 0.10)
            self._render_box(ch_buf, fg_buf, bg_buf, res_r0, res_c0, res_h, res_w, "QUANTUM READOUT", res_col, res_col, res_bg)
            ax0 = res_c0 + max(2, (res_w - aw) // 2)
            for lr, line in enumerate(art):
                lcol = _lerp_rgb(res_col, th["text"], 0.22 if lr == 0 else 0.0)
                for ci, ch in enumerate(line):
                    if ch != " " and ax0 + ci < res_c0 + res_w - 1:
                        ch_buf[res_r0 + 1 + lr][ax0 + ci] = ch
                        fg_buf[res_r0 + 1 + lr][ax0 + ci] = lcol
            bx_b = res_c0 + max(2, (res_w - len(badge_txt)) // 2)
            self._put_str(ch_buf, fg_buf, bg_buf, res_r0 + f_h + 1, bx_b, badge_txt, th["text"], badge_bg, max_x=res_c0 + res_w - 1)

            # 3 Sculpted KPI Cards right beside the giant readout
            kpi_x0 = res_c0 + res_w + 2
            kpi_avail = (w - 3) - kpi_x0
            if kpi_avail >= 36:
                card_w = (kpi_avail - 4) // 3
                card_h = res_h
                cards = [
                    ("WIN CHANCE", f"{prob * 100:5.1f}%", f"HOUSE EDGE 1.0%", "[←/→] TUNE TARGET", th["good"]),
                    ("MULTIPLIER", f"{mult:6.2f}x", f"MODE: {self.mode.replace('_', ' ')}", "[6/e] SWITCH MODE", th["gold"]),
                    ("STAKE & PROFIT", f"{self.bet:4d} CR", f"WIN NET +{profit_on_win} CR", "[↑/↓] ADJUST STAKE", th["accent"]),
                ]
                for ci, (ctitle, cbig, csub, chint, ccol) in enumerate(cards):
                    cx0 = kpi_x0 + ci * (card_w + 2)
                    cbg = _lerp_rgb(th["bg"], th["panel"], 0.85)
                    self._render_box(ch_buf, fg_buf, bg_buf, res_r0, cx0, card_h, card_w, ctitle, th["border"], ccol, cbg)
                    mid_y = res_r0 + max(1, (card_h - 3) // 2)
                    self._put_str(ch_buf, fg_buf, bg_buf, mid_y, cx0 + max(2, (card_w - len(cbig)) // 2), cbig, ccol, cbg, max_x=cx0 + card_w - 1)
                    self._put_str(ch_buf, fg_buf, bg_buf, mid_y + 1, cx0 + max(2, (card_w - len(csub)) // 2), csub[: card_w - 3], th["text"], cbg, max_x=cx0 + card_w - 1)
                    if mid_y + 2 < res_r0 + card_h - 1:
                        self._put_str(ch_buf, fg_buf, bg_buf, mid_y + 2, cx0 + max(2, (card_w - len(chint)) // 2), chint[: card_w - 3], th["muted"], cbg, max_x=cx0 + card_w - 1)

            slider_r = res_r0 + res_h + (1 if uh >= res_h + 9 else 0)
        else:
            # Compact Upper Header for 80x20
            hdr_line = (
                f"RESULT: {val_str} {badge_txt} │ WIN {prob * 100:4.1f}% │ MULT {mult:.2f}x │ BET {self.bet} CR (+{profit_on_win})"
            )
            self._put_str(ch_buf, fg_buf, bg_buf, ut + 1, 3, hdr_line, res_col, hud_bg, max_x=w - 2)
            slider_r = ut + 2

        # HUGE Precision Quantum Slider (5 rows tall on wide/med, 3 rows on compact!)
        bar_x0 = 5
        bar_w = max(24, w - 10)
        tall_slider = (lay["upper_bot"] - slider_r) >= 5

        if self.mode in ("DICE_UNDER", "DICE_OVER"):
            is_under = self.mode == "DICE_UNDER"
            split_c = bar_x0 + int(round((self.dice_target / 100.0) * (bar_w - 1)))
            needle_c = bar_x0 + int(round((self.disp_roll / 100.0) * (bar_w - 1))) + sh_x
            needle_c = max(bar_x0, min(bar_x0 + bar_w - 1, needle_c))

            # Ruler row (marks every 10 + recent 5 roll dots!)
            ruler_r = slider_r
            step_m = 10 if bar_w >= 60 else 25
            for mark in range(0, 101, step_m):
                mx = bar_x0 + int(round((mark / 100.0) * (bar_w - 1)))
                ml = str(mark)
                tx = min(bar_x0 + bar_w - len(ml), mx)
                self._put_str(ch_buf, fg_buf, bg_buf, ruler_r, tx, ml, th["muted"], hud_bg, max_x=w - 2)
            # Recent roll trail markers along ruler
            for rv in self.recent_dice:
                rx = bar_x0 + int(round((rv / 100.0) * (bar_w - 1)))
                if bar_x0 <= rx < bar_x0 + bar_w:
                    rwon = (rv < self.dice_target) if is_under else (rv > self.dice_target)
                    ch_buf[ruler_r][rx] = "▾"
                    fg_buf[ruler_r][rx] = th["good"] if rwon else th["bad"]

            # Luminous 3-row (or 1-row compact) Quantum Tube!
            tube_top = ruler_r + 1
            tube_rows = 3 if tall_slider else 1
            win_bg = _lerp_rgb(th["bg"], th["good"], 0.24)
            miss_bg = _lerp_rgb(th["bg"], th["bad"], 0.20)
            gate_bg = _lerp_rgb(th["bg"], th["gold"], 0.34)
            for dr in range(tube_rows):
                rr = tube_top + dr
                if rr >= lay["upper_bot"]:
                    break
                cr = ch_buf[rr]
                fr = fg_buf[rr]
                br = bg_buf[rr]
                cr[bar_x0 - 1] = "║"
                fr[bar_x0 - 1] = th["border"]
                cr[bar_x0 + bar_w] = "║"
                fr[bar_x0 + bar_w] = th["border"]
                is_mid = (tube_rows == 1) or (dr == 1)
                for cx in range(bar_x0, bar_x0 + bar_w):
                    if cx == split_c:
                        cr[cx] = "┃"
                        fr[cx] = th["gold"]
                        br[cx] = gate_bg
                    else:
                        in_win = (cx < split_c) if is_under else (cx > split_c)
                        if in_win:
                            cr[cx] = "█" if is_mid else "▓"
                            fr[cx] = th["good"]
                            br[cx] = win_bg
                        else:
                            cr[cx] = "▒" if is_mid else "░"
                            fr[cx] = _lerp_rgb(th["bg"], th["bad"], 0.72)
                            br[cx] = miss_bg

            # Rolling Quantum Needle ▼ ◆ ▲
            if tube_rows == 3:
                ch_buf[tube_top][needle_c] = "▼"
                fg_buf[tube_top][needle_c] = th["text"]
                bg_buf[tube_top][needle_c] = _lerp_rgb(th["bg"], res_col, 0.45)
                ch_buf[tube_top + 1][needle_c] = "◆"
                fg_buf[tube_top + 1][needle_c] = th["text"]
                bg_buf[tube_top + 1][needle_c] = _lerp_rgb(th["bg"], res_col, 0.55)
                ch_buf[tube_top + 2][needle_c] = "▲"
                fg_buf[tube_top + 2][needle_c] = th["text"]
                bg_buf[tube_top + 2][needle_c] = _lerp_rgb(th["bg"], res_col, 0.45)
            else:
                ch_buf[tube_top][needle_c] = "◆"
                fg_buf[tube_top][needle_c] = th["text"]

            # Target Threshold Callout & Presets row below tube
            ptr_r = tube_top + tube_rows
            if ptr_r < lay["upper_bot"]:
                t_lbl = f"▲ {'UNDER' if is_under else 'OVER'} {self.dice_target:4.1f} ({mult:.2f}x)"
                tx_t = max(bar_x0, min(bar_x0 + bar_w - len(t_lbl), split_c - len(t_lbl) // 2))
                self._put_str(ch_buf, fg_buf, bg_buf, ptr_r, tx_t, t_lbl, th["gold"], hud_bg, max_x=w - 2)
        else:
            # LIMBO Logarithmic Accelerator Chamber!
            max_log = math.log(max(3.0, mult * 3.0))
            ratio = min(1.0, math.log(max(1.0, self.disp_limbo)) / max_log)
            tgt_c = bar_x0 + int(round((math.log(max(1.0, mult)) / max_log) * (bar_w - 1)))
            fill_c = bar_x0 + int(round(ratio * (bar_w - 1)))

            ruler_r = slider_r
            for lm in (1.0, 1.5, 2.0, 5.0, 10.0, 25.0, 50.0, 100.0):
                if lm <= math.exp(max_log) * 1.02:
                    mx = bar_x0 + int(round((math.log(lm) / max_log) * (bar_w - 1)))
                    ml = f"{lm:.0f}x" if lm >= 2.0 else f"{lm:.1f}x"
                    if bar_x0 <= mx <= bar_x0 + bar_w - len(ml):
                        self._put_str(ch_buf, fg_buf, bg_buf, ruler_r, mx, ml, th["muted"], hud_bg, max_x=w - 2)

            tube_top = ruler_r + 1
            tube_rows = 3 if tall_slider else 1
            fill_bg = _lerp_rgb(th["bg"], res_col, 0.25)
            empty_bg = _lerp_rgb(th["bg"], th["panel"], 0.85)
            for dr in range(tube_rows):
                rr = tube_top + dr
                if rr >= lay["upper_bot"]:
                    break
                cr = ch_buf[rr]
                fr = fg_buf[rr]
                br = bg_buf[rr]
                cr[bar_x0 - 1] = "║"
                fr[bar_x0 - 1] = th["border"]
                cr[bar_x0 + bar_w] = "║"
                fr[bar_x0 + bar_w] = th["border"]
                is_mid = (tube_rows == 1) or (dr == 1)
                for cx in range(bar_x0, bar_x0 + bar_w):
                    if cx == tgt_c:
                        cr[cx] = "┃"
                        fr[cx] = th["gold"]
                        br[cx] = _lerp_rgb(th["bg"], th["gold"], 0.34)
                    elif cx <= fill_c:
                        cr[cx] = "█" if is_mid else "▓"
                        fr[cx] = res_col
                        br[cx] = fill_bg
                    else:
                        cr[cx] = "░"
                        fr[cx] = th["border"]
                        br[cx] = empty_bg

            ptr_r = tube_top + tube_rows
            if ptr_r < lay["upper_bot"]:
                t_lbl = f"▲ TARGET >= {mult:.2f}x (WIN {prob * 100:.1f}%)"
                tx_t = max(bar_x0, min(bar_x0 + bar_w - len(t_lbl), tgt_c - len(t_lbl) // 2))
                self._put_str(ch_buf, fg_buf, bg_buf, ptr_r, tx_t, t_lbl, th["gold"], hud_bg, max_x=w - 2)

        # Status & Presets Strip along bottom inside Upper Chamber
        st_r = lay["upper_bot"] - 1
        if st_r > slider_r + (3 if tall_slider else 1):
            st_col = th.get(self.status_kind, th["accent"])
            if self.mode == "LIMBO":
                pres = "[1]1.5x [2]2x [3]5x [4]10x [5]50x │ [6]MODE"
            else:
                pres = "[1]10% [2]25% [3]50% [4]75% [5]90% │ [6]UNDER/OVER/LIMBO"
            self._put_str(ch_buf, fg_buf, bg_buf, st_r, 3, self.status_msg, st_col, hud_bg, max_x=max(10, w - len(pres) - 4))
            self._put_str(ch_buf, fg_buf, bg_buf, st_r, max(4, w - len(pres) - 3), pres, th["muted"], hud_bg, max_x=w - 2)

        # =====================================================================
        # LOWER TIER: 3-BAY TELEMETRY & MARTINGALE 10K BACKTEST BAY
        # =====================================================================
        lt = lay["lower_top"]
        lh = lay["lower_h"]

        # BAY 1 (LEFT): MARTINGALE 10K BRAILLE SPARKLINE
        sx0, sw = lay["bay_sim_x0"], lay["bay_sim_w"]
        self._render_box(
            ch_buf, fg_buf, bg_buf, lt, sx0, lh, sw,
            f"MARTINGALE 10K BACKTEST (#{self.sim_runs} · [c] RE-RUN)",
            th["border"], th["accent2"], hud_bg,
        )
        y_ax = 6 if sw >= 32 else 0
        cx0 = sx0 + 1 + y_ax
        cw = max(12, sw - y_ax - 3)
        ch_g = max(2, lh - 2)
        curve = self.sim_curve
        n_pts = len(curve)
        peak_v = max(1400.0, max(curve) if curve else 1400.0)

        if y_ax > 0 and ch_g >= 3:
            for tr, tv in ((0, peak_v), (ch_g // 2, peak_v * 0.5), (ch_g - 1, 0.0)):
                self._put_str(ch_buf, fg_buf, bg_buf, lt + 1 + tr, sx0 + 1, f"{int(round(tv)):4d}", th["muted"], hud_bg, max_x=cx0 - 1)
                ch_buf[lt + 1 + tr][cx0 - 1] = "┤"
                fg_buf[lt + 1 + tr][cx0 - 1] = th["border"]
            for rr in range(ch_g):
                if ch_buf[lt + 1 + rr][cx0 - 1] == " ":
                    ch_buf[lt + 1 + rr][cx0 - 1] = "│"
                    fg_buf[lt + 1 + rr][cx0 - 1] = th["border"]

        # 1000 CR start reference line
        base_rr = max(0, min(ch_g - 1, int((1.0 - 1000.0 / peak_v) * (ch_g - 1))))
        ref_fg = _lerp_rgb(hud_bg, th["muted"], 0.45)
        for cc in range(0, cw, 2):
            ch_buf[lt + 1 + base_rr][cx0 + cc] = "·"
            fg_buf[lt + 1 + base_rr][cx0 + cc] = ref_fg

        # Braille sub-pixel curve
        if n_pts >= 2 and ch_g >= 2:
            b_bits = [[0] * cw for _ in range(ch_g)]
            max_px = cw * 2
            tot_px = max(2, min(max_px, int(round(max_px * self.sim_reveal))))
            inv_max_px = (n_pts - 1) / float(max(1, max_px - 1))
            ch4 = ch_g * 4 - 1
            prev_py = None
            for px in range(tot_px):
                idx_f = px * inv_max_px
                i0 = int(idx_f)
                i1 = i0 + 1 if i0 + 1 < n_pts else i0
                val = curve[i0] + (curve[i1] - curve[i0]) * (idx_f - i0)
                ny = val / peak_v
                if ny < 0.0:
                    ny = 0.0
                elif ny > 1.0:
                    ny = 1.0
                py = int((1.0 - ny) * ch4 + 0.5)
                if prev_py is not None and abs(py - prev_py) > 1:
                    lo_y, hi_y = (py, prev_py) if py < prev_py else (prev_py, py)
                    col_c = px >> 1
                    bit_x = px & 1
                    for yy in range(lo_y, hi_y + 1):
                        b_bits[yy >> 2][col_c] |= _BRAILLE_BITS[yy & 3][bit_x]
                b_bits[py >> 2][px >> 1] |= _BRAILLE_BITS[py & 3][px & 1]
                prev_py = py

            for rr in range(ch_g):
                b_row = b_bits[rr]
                cr = ch_buf[lt + 1 + rr]
                fr = fg_buf[lt + 1 + rr]
                for cc in range(cw):
                    bits = b_row[cc]
                    if bits:
                        idx_s = min(n_pts - 1, (cc * n_pts) // max(1, cw))
                        v = curve[idx_s]
                        if v <= 20.0:
                            col = th["bad"]
                        elif v < 900.0:
                            col = th["warn"]
                        else:
                            col = th["good"]
                        if self.sim_flash > 0.0:
                            col = _lerp_rgb(col, th["text"], min(0.6, self.sim_flash))
                        cr[cx0 + cc] = chr(0x2800 | bits)
                        fr[cx0 + cc] = col

        # BAY 2 (CENTER): LAB DIAGNOSTICS & 20-RUN HISTOGRAM
        dx0, dw = lay["bay_diag_x0"], lay["bay_diag_w"]
        self._render_box(ch_buf, fg_buf, bg_buf, lt, dx0, lh, dw, "LAB DIAGNOSTICS", th["border"], th["warn"], hud_bg)
        dix, dmax = dx0 + 2, dx0 + dw - 2
        ruin_c = th["bad"] if self.sim_ruin_pct >= 40.0 else th["warn"]
        diag_lines = [
            (f"RUIN RATE  {self.sim_ruin_pct:5.1f}%", ruin_c),
            (f"MAX LOSS   {self.sim_max_streak:2d} IN A ROW", th["warn"]),
            (f"AVG END    {self.sim_avg_end:5d} CR", th["good"] if self.sim_avg_end >= 1000 else th["bad"]),
            (f"PEAK BAL   {self.sim_peak_bal:5d} CR", th["gold"]),
        ]
        if lh >= 10:
            diag_lines.append(("─" * max(6, dmax - dix), th["border"]))
            diag_lines.append(("20-SESSION OUTCOMES:", th["accent"]))
            bar_max = max(4, dmax - dix - 10)
            for blbl, bcnt, bcol in (
                ("RUIN", self.sim_buckets[0], th["bad"]),
                ("LOSS", self.sim_buckets[1], th["warn"]),
                ("WIN ", self.sim_buckets[2], th["good"]),
                ("2x+ ", self.sim_buckets[3], th["gold"]),
            ):
                bf = int(round((bcnt / 20.0) * bar_max))
                diag_lines.append((f"{blbl} {'█' * bf}{'░' * (bar_max - bf)} {bcnt:2d}", bcol))
        if lh >= 15:
            diag_lines.append(("─" * max(6, dmax - dix), th["border"]))
            diag_lines.append(("MATH: EV = -1.0% EDGE", th["muted"]))
            diag_lines.append(("CAP BREAKS DOUBLING!", th["bad"]))
            diag_lines.append((f"PF {self.commit_short[:8]} #{self.nonce}", th["accent2"]))
        for di, (dtxt, dcol) in enumerate(diag_lines[: lh - 2]):
            self._put_str(ch_buf, fg_buf, bg_buf, lt + 1 + di, dix, dtxt, dcol, hud_bg, max_x=dmax)

        # BAY 3 (RIGHT): PERSISTENT ROLL & P&L LOG
        lx0, lw = lay["bay_log_x0"], lay["bay_log_w"]
        self._render_box(ch_buf, fg_buf, bg_buf, lt, lx0, lh, lw, "ROLL & P&L LOG", th["border"], th["gold"], hud_bg)
        lix, lmax = lx0 + 2, lx0 + lw - 2
        for li, (ltxt, lkind) in enumerate(self.log_lines[: lh - 2]):
            lcol = th.get(lkind, th["text"])
            if li >= 3:
                lcol = _lerp_rgb(lcol, th["muted"], 0.35)
            self._put_str(ch_buf, fg_buf, bg_buf, lt + 1 + li, lix, f"▸ {ltxt}", lcol, hud_bg, max_x=lmax)

        # === TOP HUD BAR (Row 0) ===
        wr = (self.total_wins / float(self.total_rolls) * 100.0) if self.total_rolls > 0 else 0.0
        left_h = f" ◆ QUANTUM PROBABILITY LAB │ {self.mode.replace('_', ' ')} │ ROLLS {self.total_rolls} ({wr:.0f}% W) │ PF #{self.nonce}"
        delta_s = f" ({self.delta_txt})" if (self.delta_t > 0.0 and self.delta_txt) else ""
        right_h = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} │ [?] HELP "
        rhx = max(2, w - len(right_h))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, 0, left_h, th["accent"], th["panel"], max_x=max(2, rhx - 1))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, rhx, right_h, th["gold"], th["panel"], max_x=w)

        # === BOTTOM RECENT ROLLS CHIPS STRIP (Row h-1, strictly INSIDE h!) ===
        bot_r = h - 1
        cx_h = 1
        self._put_str(ch_buf, fg_buf, bg_buf, bot_r, cx_h, "ROLLS: ", th["muted"], th["bg2"], max_x=w)
        cx_h += 7
        hint_r = " [Space]Roll [↑↓]Bet [←→]Target [6]Mode [c]10K [?]Help "
        lim_r = max(cx_h, w - len(hint_r) - 1)
        for val, won, rmode in self.history:
            tok = f" {val:.2f}x " if rmode == "LIMBO" else f" {val:05.2f} "
            if cx_h + len(tok) + 1 >= lim_r:
                break
            hc = th["good"] if won else th["bad"]
            hb = _lerp_rgb(th["bg2"], hc, 0.20)
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, cx_h, tok, hc, hb, max_x=lim_r)
            cx_h += len(tok) + 1
        if lim_r < w:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, max(cx_h, w - len(hint_r)), hint_r, th["muted"], th["bg2"], max_x=w)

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
