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

_DEFAULT_THEME = {
    "key": "orbital",
    "name": "ORBITAL LAUNCHPAD",
    "bg": (7, 10, 19),
    "bg2": (12, 17, 32),
    "panel": (15, 22, 40),
    "border": (50, 82, 126),
    "text": (236, 244, 255),
    "muted": (122, 148, 186),
    "accent": (56, 232, 255),
    "accent2": (255, 138, 72),
    "good": (86, 244, 164),
    "warn": (255, 206, 76),
    "bad": (252, 74, 100),
    "gold": (255, 228, 104),
}

# 7-row giant orbital telemetry digits (for tall wide screens)
_FONT_XL = {
    "0": (" █████ ", "██   ██", "██  ███", "██ █ ██", "███  ██", "██   ██", " █████ "),
    "1": ("   ██  ", " ████  ", "   ██  ", "   ██  ", "   ██  ", "   ██  ", " ██████"),
    "2": (" █████ ", "██   ██", "     ██", "  ████ ", " ██    ", "██     ", "███████"),
    "3": (" █████ ", "██   ██", "     ██", "  ████ ", "     ██", "██   ██", " █████ "),
    "4": ("██   ██", "██   ██", "██   ██", "███████", "     ██", "     ██", "     ██"),
    "5": ("███████", "██     ", "██████ ", "     ██", "     ██", "██   ██", " █████ "),
    "6": (" █████ ", "██     ", "██████ ", "██   ██", "██   ██", "██   ██", " █████ "),
    "7": ("███████", "     ██", "    ██ ", "   ██  ", "  ██   ", "  ██   ", "  ██   "),
    "8": (" █████ ", "██   ██", "██   ██", " █████ ", "██   ██", "██   ██", " █████ "),
    "9": (" █████ ", "██   ██", "██   ██", " ██████", "     ██", "    ██ ", " ████  "),
    ".": ("   ", "   ", "   ", "   ", "   ", "██ ", "██ "),
    "x": ("       ", "       ", "██   ██", " ██ ██ ", "  ███  ", " ██ ██ ", "██   ██"),
}

# 5-row big digits (medium viewports)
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

# 3-row compact digits (80x20 viewports)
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

_BET_TIERS = (50, 100, 250, 500, 1000)
_AUTO_TARGETS = (None, 1.5, 2.0, 3.0, 5.0, 10.0)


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
    TITLE = "CRASH // ASCENT"
    CONTROLS = "[Space/Enter] Старт/CashOut/Warp · [↑/↓] Ставка · [←/→/1-6] Auto-Out · [c] Dual A+B · [r] Сброс · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-orbital"
        self.nonce = 0
        self.server_seed_hash = hashlib.sha256(self.server_seed.encode()).hexdigest()
        self.commit_short = self.server_seed_hash[:10]
        self.last_proof_digest = ""

        self.bankroll = 1000
        self.bet_idx = 1  # 100 CR
        self.auto_idx = 2  # 2.0x default
        self.dual_enabled = False

        self.bet_a = 0
        self.bet_b = 0
        self.cashed_a = False
        self.cashed_b = False
        self.cashout_mult_a = 0.0
        self.cashout_mult_b = 0.0
        self.round_profit = 0
        self.round_staked = 0

        self.streak = 0
        self.best_streak = 0
        self.best = 1000
        self.score = 1000.0
        self.flights = 0

        # States: LAUNCHPAD | FLYING | CRASHED
        self.state = "LAUNCHPAD"
        self.state_t = 0.0
        self.flight_t = 0.0
        self.warp_fast = False
        self.mult = 1.00
        self.crash_point = 2.40
        self.history = [2.14, 1.38, 6.85, 1.07, 3.42, 1.89, 12.40, 2.55, 1.22, 4.10]

        self.status_msg = "LAUNCHPAD ARMED · PRESS [Space] TO IGNITE & LAUNCH"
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
        self._log("ORBITAL PAD READY · 1000 CR · AUTO 2.0x", "accent")

    @property
    def active_bet(self):
        return self.bet_a + self.bet_b

    @property
    def cashed_out(self):
        if self.bet_b > 0:
            return self.cashed_a and self.cashed_b
        return self.cashed_a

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

    def _streak_bonus_pct(self):
        if self.streak >= 5:
            return 20
        if self.streak >= 3:
            return 10
        if self.streak >= 2:
            return 5
        return 0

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
            panel_w = max(36, min(64, int(w * 0.29)))
        elif w >= 88:
            panel_w = 28
        else:
            panel_w = 24
        stage_w = max(38, w - panel_w - 2)
        hud_x0 = stage_w + 1
        hud_w = max(20, w - hud_x0 - 1)

        y_axis_w = 7
        x_left = y_axis_w
        x_right = stage_w - 1
        chart_w = max(20, x_right - x_left)
        # Rows 1..h-3 = chart, Row h-2 = X time axis, Row h-1 = Crash History Pills
        chart_top = 2 if h >= 22 else 1
        chart_bot = h - 3 if h >= 18 else h - 2
        chart_h = max(6, chart_bot - chart_top + 1)

        return {
            "wide": wide,
            "stage_w": stage_w,
            "hud_x0": hud_x0,
            "hud_w": hud_w,
            "x_left": x_left,
            "x_right": x_right,
            "chart_w": chart_w,
            "chart_top": chart_top,
            "chart_bot": chart_bot,
            "chart_h": chart_h,
        }

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        accent = th["accent"]

        self._lay = self._compute_layout()
        lay = self._lay
        stage_w = lay["stage_w"]
        hud_x0 = lay["hud_x0"]
        x_left = lay["x_left"]
        x_right = lay["x_right"]
        chart_top = lay["chart_top"]
        chart_bot = lay["chart_bot"]

        ch_buf = [[" "] * w for _ in range(h)]
        fg_buf = [[None] * w for _ in range(h)]
        bg_buf = [[bg] * w for _ in range(h)]

        hud_bg = _lerp_rgb(bg, panel, 0.45)
        star_dim = _lerp_rgb(bg, muted, 0.38)
        star_mid = _lerp_rgb(bg, accent, 0.45)

        # Sky-to-space atmospheric gradient (precomputed ONCE)
        for r in range(h):
            if r == 0:
                bg_buf[r] = [panel] * w
                continue
            if r == h - 1:
                bg_buf[r] = [bg2] * w
                continue
            # Deep space at top, faint launchpad horizon glow at bottom
            frac = r / float(max(1, h - 2))
            row_bg = _lerp_rgb(bg, bg2, frac * frac)
            br = bg_buf[r]
            for c in range(stage_w):
                br[c] = row_bg
            br[stage_w] = bg
            for c in range(hud_x0, w):
                br[c] = hud_bg

        # Deterministic starfield in upper 70% of orbital viewport
        rng = random.Random(w * 997 + h * 31)
        n_stars = max(18, (lay["chart_w"] * lay["chart_h"]) // 65)
        for _ in range(n_stars):
            sr = rng.randint(chart_top, max(chart_top, chart_top + int(lay["chart_h"] * 0.72)))
            sc = rng.randint(x_left + 1, max(x_left + 1, x_right - 2))
            ch_buf[sr][sc] = rng.choice(("·", "·", "·", "✧", "."))
            fg_buf[sr][sc] = star_mid if ch_buf[sr][sc] == "✧" else star_dim

        # Stage header banner on row 1 (when tall enough)
        if chart_top >= 2:
            hdr = "═══ ORBITAL TELEMETRY LAUNCHPAD ═══" if stage_w >= 54 else "══ ORBITAL LAUNCHPAD ══"
            hx = max(2, (stage_w - len(hdr)) // 2)
            for c in range(1, stage_w - 1):
                ch_buf[1][c] = "─"
                fg_buf[1][c] = border
            for i, ch in enumerate(hdr):
                if 1 <= hx + i < stage_w - 1:
                    ch_buf[1][hx + i] = ch
                    fg_buf[1][hx + i] = accent if ch not in "═─ " else border

        # Y-axis rail & X-axis rail & vertical HUD divider
        for r in range(chart_top, chart_bot + 1):
            ch_buf[r][x_left - 1] = "│"
            fg_buf[r][x_left - 1] = border
        if chart_bot + 1 < h - 1:
            ch_buf[chart_bot + 1][x_left - 1] = "└"
            fg_buf[chart_bot + 1][x_left - 1] = border
            for c in range(x_left, x_right):
                ch_buf[chart_bot + 1][c] = "─"
                fg_buf[chart_bot + 1][c] = border

        for r in range(1, h - 1):
            ch_buf[r][stage_w] = "║"
            fg_buf[r][stage_w] = border

        # Launchpad steel gantry tower on far left of chart (rows bottom-4..bottom)
        if lay["chart_h"] >= 10:
            gx = x_left
            for gr in range(max(chart_top, chart_bot - 5), chart_bot + 1):
                g_str = "╔═╗" if gr == chart_bot - 5 else ("╩═╩" if gr == chart_bot else "╠═╣")
                for i, ch in enumerate(g_str):
                    if gx + i < x_right:
                        ch_buf[gr][gx + i] = ch
                        fg_buf[gr][gx + i] = muted

        self._bg_ch = ch_buf
        self._bg_fg = fg_buf
        self._bg_bg = bg_buf

    def _provably_fair_crash(self):
        self.nonce += 1
        msg = f"{self.client_seed}:{self.nonce}".encode()
        digest = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        self.last_proof_digest = digest.hex()[:12]
        bits52 = int.from_bytes(digest[:7], "big") >> 4
        u = bits52 / float(1 << 52)
        if u >= 0.9999:
            u = 0.9999
        raw = 0.99 / (1.0 - u)
        cp = max(1.00, math.floor(raw * 100.0) / 100.0)
        return min(50.0, cp)

    def _ensure_bankroll(self):
        if self.bankroll < _BET_TIERS[0]:
            self.bankroll = 1000
            self.score = float(self.bankroll)
            self._flash_delta("RELOAD +1000 CR", "gold")
            self._log("RELOAD +1000 CR (Flight Credit)", "gold")
            self.border_flash = 0.28
            self.border_flash_col = 226
            self.sfx.play("boost")

    def _launch_flight(self):
        self._ensure_bankroll()
        unit = _BET_TIERS[self.bet_idx]
        if self.dual_enabled and self.bankroll >= _BET_TIERS[0] * 2:
            half = min(unit, self.bankroll // 2)
            self.bankroll -= half * 2
            self.bet_a = half
            self.bet_b = half
        else:
            bet = min(self.bankroll, unit)
            self.bankroll -= bet
            self.bet_a = bet
            self.bet_b = 0

        self.round_staked = self.bet_a + self.bet_b
        self.cashed_a = False
        self.cashed_b = False
        self.cashout_mult_a = 0.0
        self.cashout_mult_b = 0.0
        self.round_profit = 0
        self.state = "FLYING"
        self.state_t = 0.0
        self.flight_t = 0.0
        self.warp_fast = False
        self.mult = 1.00
        self.crash_point = self._provably_fair_crash()
        self.flights += 1
        self.score = float(self.bankroll)

        th = self.theme
        lay = self._lay
        self._sparks(lay["x_left"] + 2, lay["chart_bot"], 14, th["gold"], th["accent2"])
        self._flash_delta(f"-{self.round_staked} CR", "warn")
        self.sfx.play("jump")
        mode_s = f"DUAL {self.bet_a}+{self.bet_b}" if self.bet_b > 0 else f"BET {self.bet_a}"
        self._set_status(f"IGNITION! FLIGHT #{self.nonce} ({mode_s} CR) · [Space] CASH OUT", "good")

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.56)
            self.particles.append([
                float(x) + random.uniform(-1.5, 1.5),
                float(y) + random.uniform(-0.6, 0.6),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.5, 6.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _cash_out(self, slot="ALL", is_auto=False):
        if self.state != "FLYING":
            return
        bonus_pct = self._streak_bonus_pct()
        paid_any = False
        total_pay = 0
        total_profit = 0
        mult_used = self.mult

        if slot in ("A", "ALL") and self.bet_a > 0 and not self.cashed_a:
            self.cashed_a = True
            self.cashout_mult_a = mult_used
            base_pay = int(round(self.bet_a * mult_used))
            profit = max(0, base_pay - self.bet_a)
            bonus = int(round(profit * (bonus_pct / 100.0)))
            self.bankroll += base_pay + bonus
            total_pay += base_pay + bonus
            total_profit += profit + bonus
            self.round_profit += profit + bonus
            paid_any = True

        if slot in ("B", "ALL") and self.bet_b > 0 and not self.cashed_b:
            self.cashed_b = True
            self.cashout_mult_b = mult_used
            base_pay = int(round(self.bet_b * mult_used))
            profit = max(0, base_pay - self.bet_b)
            bonus = int(round(profit * (bonus_pct / 100.0)))
            self.bankroll += base_pay + bonus
            total_pay += base_pay + bonus
            total_profit += profit + bonus
            self.round_profit += profit + bonus
            paid_any = True

        if not paid_any:
            return

        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)
        if self.cashed_out and mult_used >= 1.25:
            self.streak += 1
            self.best_streak = max(self.best_streak, self.streak)

        self.border_flash = 0.28
        self.border_flash_col = 226 if is_auto else 82
        self.sfx.play("win" if mult_used >= 2.0 else "coin")
        self._flash_delta(f"+{total_pay} CR", "good")

        tag = "AUTO-OUT" if is_auto else ("LOCK A" if (slot == "A" and self.bet_b > 0 and not self.cashed_b) else "CASHED")
        if self.cashed_out:
            self._set_status(
                f"{tag} @ {mult_used:.2f}x (+{total_profit} CR) · [Space] WARP 8x TO CRASH",
                "gold" if is_auto else "good",
            )
        else:
            self._set_status(
                f"SLOT A LOCKED @ {mult_used:.2f}x (+{total_profit} CR) · SLOT B STILL RIDING!",
                "accent",
            )
        self._log(f"#{self.nonce} {tag} @{mult_used:.2f}x +{total_profit} CR", "good")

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
            if self.state == "FLYING" and self.active_bet > 0 and not self.cashed_out:
                # Refund only if not yet launched; mid-flight restart abandons to pad cleanly
                self._log(f"#{self.nonce} ABORTED @{self.mult:.2f}x", "muted")
            self.state = "LAUNCHPAD"
            self.state_t = 0.0
            self.flight_t = 0.0
            self.mult = 1.00
            self.warp_fast = False
            self.bet_a = 0
            self.bet_b = 0
            self.cashed_a = False
            self.cashed_b = False
            self.sfx.play("select")
            self._set_status("LAUNCHPAD RESET · PRESS [Space] TO LAUNCH", "accent")
            return

        # Bet selection [↑/↓] — ALWAYS visible via NEXT BET + status flash!
        if action in ("up", "jump"):
            self.bet_idx = min(len(_BET_TIERS) - 1, self.bet_idx + 1)
            nb = _BET_TIERS[self.bet_idx]
            self.sfx.play("select")
            self._set_status(f"NEXT BET -> {nb} CR" + (" (x2 DUAL)" if self.dual_enabled else ""), "accent")
            self._log(f"BET TIER -> {nb} CR", "accent")
            return
        if action == "down":
            self.bet_idx = max(0, self.bet_idx - 1)
            nb = _BET_TIERS[self.bet_idx]
            self.sfx.play("select")
            self._set_status(f"NEXT BET -> {nb} CR" + (" (x2 DUAL)" if self.dual_enabled else ""), "accent")
            self._log(f"BET TIER -> {nb} CR", "accent")
            return

        # Auto-Out quick presets [1-6] or cycle [←/→]
        if action in ("1", "2", "3", "4", "5", "6"):
            self.auto_idx = int(action) - 1
            tgt = _AUTO_TARGETS[self.auto_idx]
            self.sfx.play("select")
            lbl = f"{tgt:.1f}x" if tgt else "OFF"
            self._set_status(f"AUTO-OUT SET -> {lbl}", "gold" if tgt else "muted")
            self._log(f"AUTO-OUT -> {lbl}", "warn" if tgt else "muted")
            return
        if action == "left":
            self.auto_idx = (self.auto_idx - 1) % len(_AUTO_TARGETS)
            tgt = _AUTO_TARGETS[self.auto_idx]
            self.sfx.play("select")
            lbl = f"{tgt:.1f}x" if tgt else "OFF"
            self._set_status(f"AUTO-OUT -> {lbl}", "gold" if tgt else "muted")
            return
        if action == "right":
            self.auto_idx = (self.auto_idx + 1) % len(_AUTO_TARGETS)
            tgt = _AUTO_TARGETS[self.auto_idx]
            self.sfx.play("select")
            lbl = f"{tgt:.1f}x" if tgt else "OFF"
            self._set_status(f"AUTO-OUT -> {lbl}", "gold" if tgt else "muted")
            return

        # [c]/[x]: Lock Slot A in dual flight, OR toggle Dual Bet mode cleanly!
        if action == "slow":
            if self.state == "FLYING" and self.bet_a > 0 and self.bet_b > 0 and not self.cashed_a:
                self._cash_out(slot="A")
            else:
                self.dual_enabled = not self.dual_enabled
                self.sfx.play("boost" if self.dual_enabled else "select")
                tag = "ON (A+B NEXT FLIGHT)" if (self.dual_enabled and self.state == "FLYING") else ("ON (A+B)" if self.dual_enabled else "OFF")
                self._set_status(f"DUAL BET -> {tag}", "accent" if self.dual_enabled else "muted")
                self._log(f"DUAL BET -> {tag}", "accent" if self.dual_enabled else "muted")
            return

        # Primary [Space]/[Enter]/[action]: Launch -> Cash Out -> Warp 8x -> Re-Launch!
        if action in ("space", "enter", "action"):
            if self.state in ("LAUNCHPAD", "CRASHED"):
                self._launch_flight()
            elif self.state == "FLYING":
                if self.flight_t < 0.12 and not self.cashed_out:
                    return
                if self.bet_a > 0 and not self.cashed_a:
                    if self.bet_b > 0 and not self.cashed_b:
                        self._cash_out(slot="A")
                    else:
                        self._cash_out(slot="ALL")
                elif self.bet_b > 0 and not self.cashed_b:
                    self._cash_out(slot="B")
                else:
                    # Already cashed out! Engage 8x FAST-FORWARD so player never waits 20 seconds!
                    self.warp_fast = not self.warp_fast
                    self.sfx.play("boost")
                    self._set_status(
                        "WARP 8x ENGAGED — JUMPING TO CRASH POINT!" if self.warp_fast else "NORMAL TELEMETRY SPEED (1x)",
                        "accent",
                    )

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.particles:
            w, h = self.w, self.h
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1 <= nx < w - 1 and 1 <= ny < h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        self.state_t += dt

        # Gentle launchpad steam vents while idling (strictly to the right of the rocket!)
        if self.state == "LAUNCHPAD":
            if random.random() < dt * 7.0:
                lay = self._lay
                th = self.theme
                self.particles.append([
                    float(lay["x_left"] + 10),
                    float(lay["chart_bot"]),
                    random.uniform(3.0, 10.0),
                    random.uniform(-2.0, -0.3),
                    random.choice(["·", "░", "°"]),
                    0.45,
                    0.45,
                    th["muted"],
                    th["bg2"],
                ])
            return

        if self.state == "FLYING":
            sim_dt = dt * (8.0 if self.warp_fast else 1.0)
            self.flight_t += sim_dt
            self.mult = round(math.exp(0.19 * self.flight_t), 2)

            tgt = _AUTO_TARGETS[self.auto_idx]
            if tgt is not None and self.mult >= tgt and self.mult < self.crash_point:
                if self.bet_a > 0 and not self.cashed_a:
                    self._cash_out(slot="A" if self.bet_b > 0 else "ALL", is_auto=True)

            if self.mult >= self.crash_point:
                self.mult = self.crash_point
                self.state = "CRASHED"
                self.state_t = 0.0
                self.warp_fast = False
                self.history.insert(0, self.crash_point)
                self.history = self.history[:24]
                self.shake_t = 0.30
                self.shake_mag = 1.5
                th = self.theme
                lay = self._lay
                self._sparks(lay["x_left"] + lay["chart_w"] * 0.65, lay["chart_top"] + lay["chart_h"] * 0.4, 22, th["gold"], th["bad"])
                lost_any = (self.bet_a > 0 and not self.cashed_a) or (self.bet_b > 0 and not self.cashed_b)
                if lost_any:
                    if not (self.cashed_a or self.cashed_b):
                        self.streak = 0
                    self.border_flash = 0.32
                    self.border_flash_col = 196
                    self.sfx.play("crash")
                    lost_amt = (self.bet_a if not self.cashed_a else 0) + (self.bet_b if not self.cashed_b else 0)
                    self._flash_delta(f"-{lost_amt} CR BUST", "bad")
                    self._set_status(
                        f"SIGNAL LOST @ {self.crash_point:.2f}x (-{lost_amt} CR) · [Space] RE-LAUNCH",
                        "bad",
                    )
                    self._log(f"#{self.nonce} CRASH @{self.crash_point:.2f}x BUST -{lost_amt} CR", "bad")
                else:
                    self.sfx.play("select")
                    self._set_status(
                        f"CRASHED @ {self.crash_point:.2f}x · YOU ESCAPED +{self.round_profit} CR! [Space] NEW",
                        "good",
                    )
                    self._log(f"#{self.nonce} CRASH @{self.crash_point:.2f}x (SAFE +{self.round_profit})", "muted")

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
            ("CRASH // ASCENT — ORBITAL TELEMETRY LAUNCHPAD", th["gold"]),
            ("", th["text"]),
            ("GOAL: Launch the orbital craft and Cash Out BEFORE signal loss!", th["text"]),
            ("Multiplier climbs exponentially: M(t) = exp(0.19 * t).", th["text"]),
            ("", th["text"]),
            ("SYMBOLS:", th["accent"]),
            ("  ⣿/⣶     High-resolution 2x4 Braille rocket trajectory", th["good"]),
            ("  ═▶/▲    Active orbital spacecraft nose & exhaust trail", th["gold"]),
            ("  ╌╌╌     Auto-Cashout threshold (triggers Slot A or All)", th["warn"]),
            ("  ✕/◉     Crash detonation point (signal lost)", th["bad"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [Space / Enter] Launch  ->  Cash Out  ->  Warp 8x  ->  New", th["good"]),
            ("  [↑ / ↓]         Adjust stake (50 / 100 / 250 / 500 / 1000)", th["text"]),
            ("  [← / →]         Cycle Auto-Out target", th["text"]),
            ("  [1 .. 6]        Direct Auto-Out: OFF / 1.5 / 2 / 3 / 5 / 10x", th["warn"]),
            ("  [c / x]         Lock Slot A mid-flight / Toggle Dual Bet A+B", th["accent"]),
            ("  [r] Reset to pad   [t] Theme   [?] Close Manual", th["muted"]),
            ("", th["text"]),
            ("HOT STREAK: 2+ wins >=1.25x add +5% / +10% / +20% profit bonus!", th["gold"]),
            ("  Press [?], [Esc], or [Space] to return to Launchpad.", th["gold"]),
        ]
        bw = min(w - 4, 68)
        bh = min(h - 2, len(lines) + 2)
        r0 = max(1, (h - bh) // 2)
        c0 = max(2, (w - bw) // 2)
        modal_bg = _lerp_rgb(th["bg"], th["panel"], 0.92)
        self._render_box(ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, "ORBITAL FLIGHT MANUAL [?]", th["accent"], th["gold"], modal_bg)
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

        x_left = lay["x_left"]
        x_right = lay["x_right"]
        chart_w = lay["chart_w"]
        chart_top = lay["chart_top"]
        chart_bot = lay["chart_bot"]
        chart_h = lay["chart_h"]
        pulse = 0.5 + 0.5 * math.sin(self.t * 7.5)

        auto_tgt = _AUTO_TARGETS[self.auto_idx]
        max_t = max(5.0, self.flight_t * 1.18)
        base_max_m = max(2.5, self.mult * 1.28)
        if auto_tgt is not None and auto_tgt <= base_max_m * 1.55:
            max_m = max(base_max_m, auto_tgt * 1.20)
        else:
            max_m = base_max_m

        # Dynamic Y-axis ticks & faint horizontal altitude strata guides
        n_ticks = 8 if chart_h >= 28 else (6 if chart_h >= 16 else 4)
        grid_fg = _lerp_rgb(th["bg"], th["border"], 0.36)
        tick_rows = sorted(set(chart_top + int(round(i * (chart_h - 1) / max(1, n_ticks - 1))) for i in range(n_ticks)))
        for row_i in tick_rows:
            frac = 1.0 - (row_i - chart_top) / max(1.0, float(chart_h - 1))
            val = 1.0 + (max_m - 1.0) * frac
            lbl = f"{val:5.1f}x" if val < 10.0 else f"{val:5.0f}x"
            self._put_str(ch_buf, fg_buf, bg_buf, row_i, 0, lbl, th["muted"], max_x=x_left - 1)
            ch_buf[row_i][x_left - 1] = "┤"
            fg_buf[row_i][x_left - 1] = th["border"]
            if row_i != chart_bot:
                cr = ch_buf[row_i]
                fr = fg_buf[row_i]
                for cc in range(x_left + 4, x_right, 5):
                    if cr[cc] == " ":
                        cr[cc] = "·"
                        fr[cc] = grid_fg

        # Atmospheric strata milestone labels on right edge of chart
        if chart_w >= 48 and chart_h >= 16:
            for alt_m, alt_lbl in ((2.0, "TROPO 2x"), (5.0, "STRATO 5x"), (10.0, "ORBIT 10x"), (25.0, "DEEP 25x")):
                if 1.05 < alt_m < max_m * 0.96:
                    ny_a = (alt_m - 1.0) / max(0.01, max_m - 1.0)
                    ar = chart_top + int(round((1.0 - ny_a) * (chart_h - 1)))
                    if chart_top < ar < chart_bot:
                        self._put_str(ch_buf, fg_buf, bg_buf, ar, x_right - len(alt_lbl) - 1, alt_lbl, _lerp_rgb(th["bg"], th["muted"], 0.65), max_x=x_right)

        # X-axis time scale ticks along row chart_bot + 1
        if chart_bot + 1 < h - 1:
            n_xt = 6 if chart_w >= 80 else 4
            for xi in range(n_xt):
                xf = xi / float(max(1, n_xt - 1))
                xc = x_left + int(round(xf * (chart_w - 7)))
                t_val = xf * max_t
                tlbl = f"T+{t_val:04.1f}s"
                self._put_str(ch_buf, fg_buf, bg_buf, chart_bot + 1, xc, tlbl, th["muted"], max_x=x_right)

        # Curve color based on state & altitude
        if self.state == "CRASHED":
            curve_col = th["bad"]
        elif self.state == "LAUNCHPAD":
            curve_col = th["accent"]
        else:
            curve_col = _lerp_rgb(th["good"], th["gold"], min(1.0, (self.mult - 1.0) / 4.0))

        # Plot high-res Braille trajectory curve + super-fast precomputed under-curve fill
        b_bits = [[0] * chart_w for _ in range(chart_h)]
        col_top_row = [chart_h] * chart_w
        tip_rc = (chart_bot, x_left + 3)

        if self.state != "LAUNCHPAD":
            samples = max(60, chart_w * 3)
            cw2 = chart_w * 2 - 1
            ch4 = chart_h * 4 - 1
            inv_max_t = 1.0 / max_t
            inv_span_m = 1.0 / max(0.01, max_m - 1.0)
            ft_step = self.flight_t / float(samples)
            cur_m_cap = self.mult
            for s_i in range(samples + 1):
                ft = ft_step * s_i
                mv = math.exp(0.19 * ft)
                if mv > cur_m_cap:
                    mv = cur_m_cap
                px = int(ft * inv_max_t * cw2 + 0.5)
                py = int((1.0 - (mv - 1.0) * inv_span_m) * ch4 + 0.5)
                if px < 0:
                    px = 0
                elif px > cw2:
                    px = cw2
                if py < 0:
                    py = 0
                elif py > ch4:
                    py = ch4
                cc = px >> 1
                rr = py >> 2
                b_bits[rr][cc] |= _BRAILLE_BITS[py & 3][px & 1]
                if rr < col_top_row[cc]:
                    col_top_row[cc] = rr
                if s_i == samples:
                    tip_rc = (chart_top + rr, x_left + cc)

            # Fast 4-band under-curve tint using immutable tuple refs (ZERO per-cell math!)
            if use_color:
                fill_src = th["bad"] if self.state == "CRASHED" else curve_col
                shades = (
                    _lerp_rgb(th["bg"], fill_src, 0.17),
                    _lerp_rgb(th["bg"], fill_src, 0.12),
                    _lerp_rgb(th["bg"], fill_src, 0.08),
                    _lerp_rgb(th["bg"], fill_src, 0.05),
                )
                for cc in range(chart_w):
                    top_r = col_top_row[cc]
                    if top_r < chart_h:
                        span_r = max(1, chart_h - top_r)
                        sc = x_left + cc
                        for rr in range(top_r, chart_h):
                            band = ((rr - top_r) * 4) // span_r
                            if band > 3:
                                band = 3
                            bg_buf[chart_top + rr][sc] = shades[band]

        # Auto-Cashout Target horizontal dashed line across chart
        if auto_tgt is not None:
            ny_t = (auto_tgt - 1.0) / max(0.01, max_m - 1.0)
            if 0.0 <= ny_t <= 1.0:
                tr_auto = chart_top + max(0, min(chart_h - 1, int(round((1.0 - ny_t) * (chart_h - 1)))))
                reached = self.state != "LAUNCHPAD" and self.mult >= auto_tgt
                near = self.state == "FLYING" and self.mult >= auto_tgt * 0.82
                line_col = th["good"] if reached else _lerp_rgb(th["warn"], th["gold"], 0.35 + (0.65 * pulse if near else 0.2))
                cr = ch_buf[tr_auto]
                fr = fg_buf[tr_auto]
                for cc in range(x_left, x_right, 2):
                    cr[cc] = "╌"
                    fr[cc] = line_col
                badge = f" AUTO {auto_tgt:.1f}x "
                badge_bg = _lerp_rgb(th["bg"], th["good"] if reached else th["gold"], 0.22)
                self._put_str(ch_buf, fg_buf, bg_buf, tr_auto, max(x_left + 1, x_right - len(badge) - 1), badge, th["good"] if reached else th["gold"], badge_bg, max_x=x_right)
            elif ny_t > 1.0:
                badge = f" ▲ AUTO {auto_tgt:.1f}x "
                self._put_str(ch_buf, fg_buf, bg_buf, chart_top, max(x_left + 1, x_right - len(badge) - 1), badge, th["gold"], _lerp_rgb(th["bg"], th["gold"], 0.18), max_x=x_right)

        # Draw Braille trajectory curve
        if self.state != "LAUNCHPAD":
            for rr in range(chart_h):
                b_row = b_bits[rr]
                cr = ch_buf[chart_top + rr]
                fr = fg_buf[chart_top + rr]
                for cc in range(chart_w):
                    bits = b_row[cc]
                    if bits:
                        cr[x_left + cc] = chr(0x2800 | bits)
                        fr[x_left + cc] = curve_col

        # Draw Spacecraft Silhouette / Exhaust Plume / Launchpad Rocket / Crash Detonation
        tr, tc = tip_rc
        tr_s = max(chart_top, min(chart_bot, tr + sh_y))
        tc_s = max(x_left, min(x_right - 1, tc + sh_x))
        if self.state == "LAUNCHPAD":
            # Standing illuminated rocket beside gantry ready to ignite!
            rx = x_left + 4
            ry = chart_bot
            if chart_h >= 8 and rx + 4 < x_right:
                self._put_str(ch_buf, fg_buf, bg_buf, ry - 3, rx, "  ▲  ", th["text"], max_x=x_right)
                self._put_str(ch_buf, fg_buf, bg_buf, ry - 2, rx, " ╱█╲ ", th["accent"], max_x=x_right)
                self._put_str(ch_buf, fg_buf, bg_buf, ry - 1, rx, " │█│ ", th["text"], max_x=x_right)
                self._put_str(ch_buf, fg_buf, bg_buf, ry, rx, "╱═╩═╲", _lerp_rgb(th["warn"], th["accent2"], pulse), max_x=x_right)
        elif self.state == "CRASHED":
            # Multi-line explosion burst at crash tip
            self._put_str(ch_buf, fg_buf, bg_buf, tr_s - 1, tc_s - 2, "╲ ✦ ╱", th["gold"], max_x=x_right)
            self._put_str(ch_buf, fg_buf, bg_buf, tr_s, tc_s - 2, "─◉✕◉─", th["bad"], max_x=x_right)
            self._put_str(ch_buf, fg_buf, bg_buf, tr_s + 1, tc_s - 2, "╱ ✦ ╲", th["gold"], max_x=x_right)
        else:
            # Multi-char orbital spacecraft + glowing exhaust trail!
            exhaust = "░▒▓" if pulse > 0.5 else "·░▒"
            self._put_str(ch_buf, fg_buf, bg_buf, tr_s, tc_s - 4, exhaust, th["accent2"], max_x=x_right)
            nose = "═▶" if self.mult < 3.5 else "╱▲"
            self._put_str(ch_buf, fg_buf, bg_buf, tr_s, tc_s - 1, nose, th["text"], max_x=x_right)
            if tr_s - 1 >= chart_top and self.mult >= 2.0:
                self._put_str(ch_buf, fg_buf, bg_buf, tr_s - 1, tc_s, "✦", th["gold"], max_x=x_right)

        # Giant Centered Multiplier Telemetry Pod (protected bounding box!)
        mid_c = x_left + chart_w // 2
        if self.state == "LAUNCHPAD":
            mcol = th["accent"]
            sub_txt = "LAUNCHPAD READY · PRESS [Space] TO LAUNCH"
            sub_col = th["gold"]
        elif self.state == "CRASHED":
            mcol = th["bad"]
            sub_txt = f"SIGNAL LOST @ {self.mult:.2f}x · [Space] RE-LAUNCH"
            sub_col = th["bad"]
        elif self.cashed_out:
            mcol = th["good"]
            w_tag = "WARP 8x ACTIVE" if self.warp_fast else "[Space] WARP 8x"
            sub_txt = f"SAFE +{self.round_profit} CR · {w_tag}"
            sub_col = th["gold"] if self.warp_fast else th["good"]
        elif self.bet_b > 0 and self.cashed_a and not self.cashed_b:
            mcol = th["gold"]
            sub_txt = f"A LOCKED {self.cashout_mult_a:.2f}x · B RIDING! [Space] CASH B"
            sub_col = th["accent"]
        else:
            mcol = _lerp_rgb(th["good"], th["gold"], min(1.0, (self.mult - 1.0) / 3.5))
            sub_txt = (
                "DUAL BET A+B · [c] LOCK A · [Space] CASH"
                if self.bet_b > 0
                else (f"HOT STREAK x{self.streak} (+{self._streak_bonus_pct()}%) · [Space] CASH OUT"
                      if self.streak >= 2 else "ASCENDING · PRESS [Space] TO CASH OUT")
            )
            sub_col = th["accent"] if self.bet_b > 0 else th["text"]

        m_digits = f"{self.mult:.2f}x"
        if chart_h >= 24 and chart_w >= 62:
            font, f_h = _FONT_XL, 7
        elif chart_h >= 14 and chart_w >= 38:
            font, f_h = _FONT_BIG, 5
        elif chart_h >= 9 and chart_w >= 28:
            font, f_h = _FONT_MED, 3
        else:
            font, f_h = None, 1

        pod_r0 = pod_r1 = pod_c0 = pod_c1 = -1
        if font is not None:
            art_lines = [""] * f_h
            for gi, ch in enumerate(m_digits):
                glyph = font.get(ch, font["0"])
                sep = " " if gi > 0 else ""
                for lr in range(f_h):
                    art_lines[lr] += sep + glyph[lr]
            aw = len(art_lines[0])
            pod_w = min(chart_w - 4, max(aw + 6, len(sub_txt) + 4))
            pod_h = f_h + 4
            pod_r0 = max(chart_top + 1, chart_top + (chart_h - pod_h) // 3)
            pod_c0 = max(x_left + 1, mid_c - pod_w // 2)
            pod_r1 = min(chart_bot - 1, pod_r0 + pod_h - 1)
            pod_c1 = min(x_right - 1, pod_c0 + pod_w - 1)
            pod_bg = _lerp_rgb(th["bg"], th["panel"], 0.85)
            pod_border = th["bad"] if self.state == "CRASHED" else (th["good"] if self.cashed_out else th["border"])
            pod_title = "CRASHED" if self.state == "CRASHED" else ("WARP 8x" if self.warp_fast else ("IN FLIGHT" if self.state == "FLYING" else "PREFLIGHT"))
            self._render_box(ch_buf, fg_buf, bg_buf, pod_r0, pod_c0, pod_r1 - pod_r0 + 1, pod_c1 - pod_c0 + 1, pod_title, pod_border, mcol, pod_bg)
            left_b = pod_c0 + max(2, (pod_w - aw) // 2)
            for lr, line in enumerate(art_lines):
                r_draw = pod_r0 + 1 + lr
                if r_draw < pod_r1:
                    row_col = _lerp_rgb(mcol, th["text"], 0.22 if lr == 0 else 0.0)
                    for ci, ch in enumerate(line):
                        if ch != " " and left_b + ci < pod_c1:
                            ch_buf[r_draw][left_b + ci] = ch
                            fg_buf[r_draw][left_b + ci] = row_col
            sub_r = pod_r0 + 1 + f_h + (1 if pod_h >= f_h + 4 else 0)
            if sub_r < pod_r1:
                st = sub_txt[: max(4, pod_w - 4)]
                sx = pod_c0 + max(2, (pod_w - len(st)) // 2)
                self._put_str(ch_buf, fg_buf, bg_buf, sub_r, sx, st, sub_col, pod_bg, max_x=pod_c1)
        else:
            mtxt = f" {m_digits} │ {sub_txt[:24]} "
            mx = max(x_left + 1, mid_c - len(mtxt) // 2)
            self._put_str(ch_buf, fg_buf, bg_buf, chart_top + 1, mx, mtxt, mcol, th["panel"], max_x=x_right)

        # Sparks strictly clipped OUTSIDE multiplier pod so digits are NEVER corrupted!
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            ri = int(round(py))
            ci = int(round(px))
            if chart_top <= ri <= chart_bot and x_left <= ci < x_right:
                if pod_r0 <= ri <= pod_r1 and pod_c0 <= ci <= pod_c1:
                    continue
                ch_buf[ri][ci] = pch
                fg_buf[ri][ci] = _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # === RIGHT MISSION CONTROL HUD ===
        hx0 = lay["hud_x0"]
        hw = lay["hud_w"]
        hud_bg = _lerp_rgb(th["bg"], th["panel"], 0.72)
        unit = _BET_TIERS[self.bet_idx]
        next_bet = unit * 2 if self.dual_enabled else unit
        live_a = int(round(self.bet_a * self.mult)) if (self.bet_a > 0 and not self.cashed_a and self.state == "FLYING") else 0
        live_b = int(round(self.bet_b * self.mult)) if (self.bet_b > 0 and not self.cashed_b and self.state == "FLYING") else 0
        live_profit = max(0, (live_a - (self.bet_a if live_a else 0)) + (live_b - (self.bet_b if live_b else 0)))
        auto_lbl = f"{auto_tgt:.1f}x" if auto_tgt is not None else "OFF"

        # Conditional crash probabilities
        surv_next = min(99.9, (self.mult / (self.mult + 0.5)) * 100.0)
        crash_next = max(0.1, 100.0 - surv_next)
        tgt_for_p = auto_tgt if (auto_tgt is not None and auto_tgt > self.mult) else max(2.0, math.ceil(self.mult) + 1.0)
        p_hit_tgt = min(99.0, (self.mult / max(self.mult + 0.01, tgt_for_p)) * 100.0)

        if h >= 22:
            cur_y = 1
            # 1) FLIGHT CONTROL BOX
            b1_h = 10 if h >= 32 else 8
            self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b1_h, hw, "FLIGHT CONTROL", th["border"], th["accent"], hud_bg)
            ix, imax = hx0 + 2, hx0 + hw - 2

            bk_s = f"BANK  {self.bankroll:6d} CR"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, bk_s, th["gold"], hud_bg, max_x=imax)
            if self.delta_t > 0.0 and self.delta_txt:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, self.delta_txt, th.get(self.delta_kind, th["good"]), hud_bg, max_x=imax)
            else:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, f"PEAK {self.best}", th["muted"], hud_bg, max_x=imax)

            # Active Bet vs Next Bet (always transparent!)
            act_b_str = f"ACTIVE {self.active_bet:5d} CR" if self.state == "FLYING" else "ACTIVE    -- CR"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, f"{act_b_str}  │  NEXT {next_bet:4d} CR [↑↓]", th["text"], hud_bg, max_x=imax)

            # Dual Bet slots A & B
            a_st = f"A:{self.cashout_mult_a:.2f}x OK" if self.cashed_a else (f"A:{self.bet_a} LIVE" if self.bet_a else "A:--")
            b_st = f"B:{self.cashout_mult_b:.2f}x OK" if self.cashed_b else (f"B:{self.bet_b} LIVE" if self.bet_b else ("B:NEXT" if self.dual_enabled else "B:OFF"))
            self._put_str(
                ch_buf, fg_buf, bg_buf, cur_y + 3, ix,
                f"DUAL [c]: {'ON ' if self.dual_enabled else 'OFF'} │ {a_st}  {b_st}",
                th["accent"] if self.dual_enabled else th["muted"], hud_bg, max_x=imax,
            )

            # Auto-Out quick selector pills [1]OFF .. [6]10x
            ax = ix
            for ai, at in enumerate(_AUTO_TARGETS):
                tok = f"[{ai + 1}]{'OFF' if at is None else (f'{at:.0f}x' if at >= 5 else f'{at:.1f}')}"
                if ax + len(tok) > imax:
                    break
                if ai == self.auto_idx:
                    afg, abg = th["gold"], _lerp_rgb(hud_bg, th["gold"], 0.22)
                else:
                    afg, abg = th["muted"], hud_bg
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 4, ax, tok, afg, abg, max_x=imax)
                ax += len(tok) + 1

            # Live profit & Streak (always visible separately!)
            if self.state == "FLYING" and live_profit > 0:
                lp_s, lp_c = f"LIVE PROFIT +{live_profit:5d} CR", th["good"]
            elif self.round_profit > 0:
                lp_s, lp_c = f"SAFE LOCKED +{self.round_profit:5d} CR", th["gold"]
            else:
                lp_s, lp_c = "LIVE PROFIT     +0 CR", th["muted"]
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 5, ix, lp_s, lp_c, hud_bg, max_x=imax)

            self._put_str(
                ch_buf, fg_buf, bg_buf, cur_y + 6, ix,
                f"HOT STREAK: x{self.streak} (+{self._streak_bonus_pct()}% BONUS) │ BEST x{self.best_streak}",
                th["gold"] if self.streak >= 2 else th["muted"], hud_bg, max_x=imax,
            )

            if b1_h >= 10:
                # Action button pill
                if self.state in ("LAUNCHPAD", "CRASHED"):
                    act_lbl, ac, ab = " ▶ [Space] LAUNCH ROCKET ", th["good"], _lerp_rgb(hud_bg, th["good"], 0.22)
                elif not self.cashed_out:
                    act_lbl, ac, ab = f" ★ [Space] CASH OUT @{self.mult:.2f}x ", th["gold"], _lerp_rgb(hud_bg, th["gold"], 0.24)
                else:
                    act_lbl, ac, ab = " » [Space] WARP 8x TO CRASH ", th["accent"], _lerp_rgb(hud_bg, th["accent"], 0.22)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 8, ix, act_lbl, ac, ab, max_x=imax)
            cur_y += b1_h

            # 2) PROBABILITY & RISK GAUGE BOX
            b2_h = 5 if h >= 28 else 4
            if cur_y + b2_h < h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b2_h, hw, "PROBABILITY & TELEMETRY", th["border"], th["warn"], hud_bg)
                self._put_str(
                    ch_buf, fg_buf, bg_buf, cur_y + 1, ix,
                    f"SURV +0.5x: {surv_next:4.1f}%  │  CRASH RISK: {crash_next:4.1f}%",
                    th["good"] if crash_next < 22 else th["warn"], hud_bg, max_x=imax,
                )
                bar_len = max(10, imax - ix - 1)
                sn = max(0, min(bar_len, int(round((surv_next / 100.0) * bar_len))))
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, "█" * sn, th["good"], hud_bg, max_x=imax)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix + sn, "▓" * (bar_len - sn), th["bad"], hud_bg, max_x=imax)
                if b2_h >= 5:
                    self._put_str(
                        ch_buf, fg_buf, bg_buf, cur_y + 3, ix,
                        f"P(HIT {tgt_for_p:.1f}x) = {p_hit_tgt:4.1f}% │ RTP 99.0% │ {'WARP 8x' if self.warp_fast else 'SPEED 1x'}",
                        th["accent"], hud_bg, max_x=imax,
                    )
                cur_y += b2_h

            # 3) PROVABLY FAIR BOX
            b3_h = 4 if (h - 1) - cur_y >= 11 else 0
            if b3_h >= 4:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b3_h, hw, "PROVABLY FAIR HMAC-SHA256", th["border"], th["accent2"], hud_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, f"COMMIT {self.commit_short}.. · NONCE #{self.nonce}", th["text"], hud_bg, max_x=imax)
                dig_s = self.last_proof_digest if self.last_proof_digest else "ARMED PRE-LAUNCH"
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, f"HMAC   {dig_s} · CLIENT {self.client_seed}", th["muted"], hud_bg, max_x=imax)
                cur_y += b3_h

            # 4) PERSISTENT MISSION & CASHOUT LOG
            log_h = (h - 1) - cur_y
            if log_h >= 4:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, log_h, hw, "MISSION & CASHOUT LOG", th["border"], th["gold"], hud_bg)
                for li, (ltxt, lkind) in enumerate(self.log_lines[: log_h - 2]):
                    lcol = th.get(lkind, th["text"])
                    if li >= 3:
                        lcol = _lerp_rgb(lcol, th["muted"], 0.35)
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1 + li, ix, f"▸ {ltxt}", lcol, hud_bg, max_x=imax)
        else:
            # Compact HUD for 80x20 screens
            ix, imax = hx0 + 1, w - 1
            act_s = (
                "[Space] LAUNCH" if self.state in ("LAUNCHPAD", "CRASHED")
                else ("[Space] CASH OUT!" if not self.cashed_out else "[Space] WARP 8x")
            )
            compact = [
                (f"BANK {self.bankroll} CR", th["gold"]),
                (f"BET {self.active_bet or next_bet} · NEXT {next_bet}", th["accent"]),
                (f"AUTO {auto_lbl} [1-6]", th["warn"] if auto_tgt else th["muted"]),
                (f"DUAL {'ON' if self.dual_enabled else 'OFF'} [c] · STRK x{self.streak}", th["accent"]),
                (f"LIVE +{live_profit} CR" if live_profit > 0 else f"SAFE +{self.round_profit} CR", th["good"]),
                (act_s, th["gold"]),
                (f"RISK+0.5: {crash_next:4.1f}%", th["warn"]),
                (f"PF {self.commit_short[:8]} #{self.nonce}", th["muted"]),
                ("─" * max(8, imax - ix), th["border"]),
            ]
            for ltxt, lkind in self.log_lines[:8]:
                compact.append((f"▸ {ltxt}", th.get(lkind, th["text"])))
            for li, (txt, col) in enumerate(compact):
                if 1 + li < h - 1:
                    self._put_str(ch_buf, fg_buf, bg_buf, 1 + li, ix, txt, col, hud_bg, max_x=imax)

        # === TOP HUD BAR (Row 0) ===
        strk_tag = f" │ STRK x{self.streak}" if self.streak >= 2 else ""
        left_h = f" ▲ ORBITAL TELEMETRY LAUNCHPAD │ PF #{self.nonce}{strk_tag}"
        delta_s = f" ({self.delta_txt})" if (self.delta_t > 0.0 and self.delta_txt) else ""
        right_h = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} │ [?] HELP "
        rhx = max(2, w - len(right_h))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, 0, left_h, th["accent"], th["panel"], max_x=max(2, rhx - 1))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, rhx, right_h, th["gold"], th["panel"], max_x=w)

        # === BOTTOM CRASH HISTORY STRIP (Row h-1, strictly INSIDE h!) ===
        bot_r = h - 1
        cx_h = 1
        self._put_str(ch_buf, fg_buf, bg_buf, bot_r, cx_h, "LAST CRASHES: ", th["muted"], th["bg2"], max_x=w)
        cx_h += 14
        hint_r = " [↑↓]Bet [1-6]Auto [c]Dual [r]Pad [?]Help "
        lim_pills = max(cx_h, w - len(hint_r) - 1)
        for hv in self.history:
            tok = f" {hv:.2f}x "
            if cx_h + len(tok) + 1 >= lim_pills:
                break
            if hv >= 5.0:
                hc, hb = th["gold"], _lerp_rgb(th["bg2"], th["gold"], 0.20)
            elif hv >= 2.0:
                hc, hb = th["good"], _lerp_rgb(th["bg2"], th["good"], 0.18)
            elif hv >= 1.5:
                hc, hb = th["accent"], _lerp_rgb(th["bg2"], th["accent"], 0.16)
            else:
                hc, hb = th["bad"], _lerp_rgb(th["bg2"], th["bad"], 0.20)
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, cx_h, tok, hc, hb, max_x=lim_pills)
            cx_h += len(tok) + 1
        if lim_pills < w:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, w - len(hint_r), hint_r, th["muted"], th["bg2"], max_x=w)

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
