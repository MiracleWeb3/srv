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


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return _rgb(c1)
    if t >= 1.0:
        return _rgb(c2)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _scale_rgb(c, f):
    return (_clamp(c[0] * f), _clamp(c[1] * f), _clamp(c[2] * f))


# HUGE 9x5 (9 wide x 5 tall) 3D-ready pipped casino dice
DIE_9x5 = {
    1: ("╭───────╮", "│       │", "│   ●   │", "│       │", "╰───────╯"),
    2: ("╭───────╮", "│ ●     │", "│       │", "│     ● │", "╰───────╯"),
    3: ("╭───────╮", "│ ●     │", "│   ●   │", "│     ● │", "╰───────╯"),
    4: ("╭───────╮", "│ ●   ● │", "│       │", "│ ●   ● │", "╰───────╯"),
    5: ("╭───────╮", "│ ●   ● │", "│   ●   │", "│ ●   ● │", "╰───────╯"),
    6: ("╭───────╮", "│ ●   ● │", "│ ●   ● │", "│ ●   ● │", "╰───────╯"),
}

# Compact 5x3 dice fallback for small terminals
DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

POINTS = (4, 5, 6, 8, 9, 10)
POINT_LABELS = {4: "4", 5: "5", 6: "SIX", 8: "8", 9: "NIN", 10: "10"}

# Vegas 3x-4x-5x Free Odds limits & true 0.00% HE ratios (pass_str, dont_str)
ODDS_INFO = {
    4: (3, "2:1", "1:2"),
    5: (4, "3:2", "2:3"),
    6: (5, "6:5", "5:6"),
    8: (5, "6:5", "5:6"),
    9: (4, "3:2", "2:3"),
    10: (3, "2:1", "1:2"),
}

# 6 authentic independent felt slots
ZONES = (
    ("PASS", "PASS LINE", "PASS", "1:1", 1.41, "Win 7/11 Come-Out or Point"),
    ("DONT", "DON'T PASS", "DON'T", "1:1", 1.36, "Win 2/3 (Bar 12) or 7-Out"),
    ("ODDS", "FREE ODDS", "ODDS", "TRUE", 0.00, "3x-4x-5x True Odds (0.00% HE!)"),
    ("FIELD", "FIELD 1-ROLL", "FIELD", "1-3x", 2.78, "2(2:1) 12(3:1) 3,4,9,10,11(1:1)"),
    ("PLACE6", "PLACE 6", "PL 6", "7:6", 1.52, "Works on Point ON · Wins on 6"),
    ("PLACE8", "PLACE 8", "PL 8", "7:6", 1.52, "Works on Point ON · Wins on 8"),
)

# Multiples of 60 so 2:1, 3:2, 6:5, 1:2, 2:3, 5:6, 7:6 ALL pay exact integers!
BET_SIZES = (60, 120, 240, 300)

DEFAULT_THEME = {
    "key": "vegas",
    "name": "VEGAS PIT",
    "bg": (6, 26, 17),
    "bg2": (10, 36, 23),
    "panel": (14, 24, 20),
    "border": (118, 148, 108),
    "text": (246, 243, 232),
    "muted": (152, 182, 162),
    "accent": (245, 204, 88),
    "accent2": (108, 224, 238),
    "good": (102, 236, 152),
    "warn": (248, 198, 76),
    "bad": (242, 82, 98),
    "gold": (255, 222, 98),
}

_SENTINEL = object()


def _dice_callout(d1, d2):
    tot = d1 + d2
    hard = (d1 == d2)
    if tot == 2:
        return "SNAKE EYES!"
    if tot == 3:
        return "ACE-DEUCE!"
    if tot == 11:
        return "YO-ELEVEN!"
    if tot == 12:
        return "BOXCARS!"
    if tot == 7:
        return "SEVEN!"
    if hard and tot in (4, 6, 8, 10):
        return f"HARD {tot}!"
    return f"EASY {tot}" if tot in (4, 6, 8, 10) else f"ROLL {tot}"


class Game:
    V2_KEYS = True
    TITLE = "DOWNTOWN VEGAS CRAPS PIT"
    CONTROLS = "[←/→] Зона · [↑/↓ или 1-4] Фишка · [Enter] Поставить · [Space] Бросок · [c] Снять · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        # Start with 1200 CR (20 x 60 — exact integer multiple for every Craps ratio!)
        self.bankroll = 1200
        self.best = 1200
        self.score = 1200.0
        self.zone_idx = 0
        self.size_idx = 1  # 120 CR
        self.rebuy_count = 0

        # Craps Table State Machine: COME_OUT (Puck OFF) <-> POINT_ON (Puck ON)
        self.phase = "COME_OUT"
        self.point = None
        self.line_type = None   # "PASS" | "DONT" | None
        self.line_bet = 0
        self.free_odds = 0      # 0.00% HE Free Odds (strictly multiple of 60)
        self.field_bet = 0      # 1-roll Field
        self.place6_bet = 0     # Place 6 (7:6, OFF on Come-Out, WORKING on Point ON)
        self.place8_bet = 0     # Place 8 (7:6, OFF on Come-Out, WORKING on Point ON)

        # Shooter Streak Meter
        self.shooter_rolls = 0
        self.points_made = 0
        self.best_streak = 0
        self.total_rolls = 0

        self.d1 = 4
        self.d2 = 3
        self.disp_d1 = 4
        self.disp_d2 = 3
        self.rolling = False
        self.roll_t = 0.0
        self.roll_dur = 0.64

        # Clean empty history (no fake pre-filled rolls!)
        self.history = []
        self.delta_val = 0
        self.delta_t = 0.0
        self.banner = "COME-OUT ROLL (PUCK OFF) · [Enter] PLACE PASS/DON'T · [Space] ROLL!"
        self.banner_rgb = self.theme["gold"]

        self.log_lines = []
        self.show_help = False
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.crashed_after_done = False
        self.crash_timer = 0.0

        self.t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        self._rebuild_bg()
        self._log(f"Downtown Vegas Pit · PF#{self.commit_short} · 1200 CR", self.c_gold)
        self._log("3x-4x-5x Free Odds = 0.00% House Edge!", self.c_accent2)

    def _log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.c_text
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 16:
            self.log_lines = self.log_lines[-16:]

    def _flash_delta(self, amount):
        if amount != 0:
            self.delta_val = amount
            self.delta_t = 2.4

    def _total_on_table(self):
        return self.line_bet + self.free_odds + self.field_bet + self.place6_bet + self.place8_bet

    def _sync_score(self):
        total_eq = self.bankroll + self._total_on_table()
        self.score = float(total_eq)
        self.best = max(self.best, int(self.bankroll))

    def _update_colors(self):
        th = self.theme
        self.c_bg = _rgb(th["bg"])
        self.c_bg2 = _rgb(th["bg2"])
        self.c_panel = _rgb(th["panel"])
        self.c_border = _rgb(th["border"])
        self.c_felt = _lerp_rgb(th["bg"], (8, 44, 24), 0.40)
        self.c_felt_hi = _lerp_rgb(th["bg2"], (14, 58, 32), 0.40)
        self.c_rail = _lerp_rgb(th["border"], (142, 82, 42), 0.45)
        self.c_rail_bg = _lerp_rgb(th["bg"], (52, 26, 14), 0.45)
        self.c_text = _rgb(th["text"])
        self.c_muted = _rgb(th["muted"])
        self.c_accent = _rgb(th["accent"])
        self.c_accent2 = _rgb(th["accent2"])
        self.c_good = _rgb(th["good"])
        self.c_warn = _rgb(th["warn"])
        self.c_bad = _rgb(th["bad"])
        self.c_gold = _rgb(th["gold"])

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.particles = [
            p for p in self.particles if 0 <= p[0] < self.w and 1 <= p[1] < self.h - 1
        ]
        self._rebuild_bg()

    def _layout_metrics(self):
        w, h = self.w, self.h
        wide = w >= 110
        hud_w = max(32, min(44, int(w * 0.28))) if wide else 0
        stage_w = (w - hud_w) if wide else w
        return wide, stage_w, hud_w

    def _rebuild_bg(self):
        self._update_colors()
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[self.c_muted] * w for _ in range(h)]
        bg_bg = [[self.c_bg] * w for _ in range(h)]

        for c in range(w):
            bg_bg[0][c] = self.c_panel
            bg_bg[h - 1][c] = self.c_panel

        # Vegas Craps Pit emerald table with padded mahogany/brass bumper wall
        tx0, ty0 = 1, 1
        tx1, ty1 = stage_w - 2, h - 2
        cx = (tx0 + tx1) * 0.5
        cy = (ty0 + ty1) * 0.46
        rx = max(8.0, (tx1 - tx0) * 0.54)
        ry = max(4.0, (ty1 - ty0) * 0.54)
        felt_mid = _lerp_rgb(self.c_felt, self.c_felt_hi, 0.55)
        felt_lit = _lerp_rgb(self.c_felt_hi, self.c_accent, 0.08)

        for r in range(ty0, ty1 + 1):
            dy = (r - cy) / ry
            dy2 = dy * dy
            rb, rc, rf = bg_bg[r], bg_ch[r], bg_fg[r]
            for c in range(tx0, tx1 + 1):
                if r == ty0 or r == ty1 or c == tx0 or c == tx1:
                    rb[c] = self.c_rail_bg
                    rf[c] = self.c_rail
                    if r == ty0 and c == tx0:
                        rc[c] = "╔"
                    elif r == ty0 and c == tx1:
                        rc[c] = "╗"
                    elif r == ty1 and c == tx0:
                        rc[c] = "╚"
                    elif r == ty1 and c == tx1:
                        rc[c] = "╝"
                    elif r == ty0 or r == ty1:
                        rc[c] = "═"
                    else:
                        rc[c] = "║"
                else:
                    dx = (c - cx) / rx
                    d2 = dx * dx + dy2
                    if d2 < 0.25:
                        rb[c] = felt_lit
                    elif d2 < 0.62:
                        rb[c] = felt_mid
                    else:
                        rb[c] = self.c_felt

        inlay = "══◈ DOWNTOWN VEGAS CRAPS PIT · 3x-4x-5x FREE ODDS ◈══"
        ix = max(3, (tx0 + tx1) // 2 - len(inlay) // 2)
        for i, ch in enumerate(inlay):
            if ix + i < tx1 - 1:
                bg_ch[ty0][ix + i] = ch
                bg_fg[ty0][ix + i] = self.c_gold

        # Rubber diamond backwall pattern inside left/right edges of craps tub
        for r in range(ty0 + 3, ty1 - 2, 2):
            if tx0 + 1 < tx1 - 1:
                bg_ch[r][tx0 + 1] = "◆"
                bg_fg[r][tx0 + 1] = self.c_border
                bg_ch[r][tx1 - 1] = "◆"
                bg_fg[r][tx1 - 1] = self.c_border

        if wide and hud_w >= 26:
            px0, px1 = stage_w, w - 1
            for r in range(1, h - 1):
                for c in range(px0, px1 + 1):
                    bg_bg[r][c] = self.c_bg2
                bg_ch[r][px0], bg_fg[r][px0] = "│", self.c_border
                bg_ch[r][px1], bg_fg[r][px1] = "│", self.c_border
            for c in range(px0 + 1, px1):
                bg_ch[1][c], bg_fg[1][c] = "─", self.c_border
                bg_ch[h - 2][c], bg_fg[h - 2][c] = "─", self.c_border
            bg_ch[1][px0], bg_fg[1][px0] = "╭", self.c_border
            bg_ch[1][px1], bg_fg[1][px1] = "╮", self.c_border
            bg_ch[h - 2][px0], bg_fg[h - 2][px0] = "╰", self.c_border
            bg_ch[h - 2][px1], bg_fg[h - 2][px1] = "╯", self.c_border

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _pf_roll(self):
        self.nonce += 1
        dice = []
        limit = (1 << 32) - ((1 << 32) % 6)
        for idx in range(2):
            cur = 0
            while True:
                msg = f"vegas-craps:{self.nonce}:{idx}:{cur}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:4], "big")
                if v < limit:
                    dice.append((v % 6) + 1)
                    break
                cur += 1
        return dice[0], dice[1]

    def _sparks_center(self, count, rgb0, rgb1):
        _, stage_w, _ = self._layout_metrics()
        cx = stage_w * 0.5
        cy = self.h * 0.44
        for _ in range(count):
            ang = random.uniform(0.0, math.tau)
            ttl = random.uniform(0.24, 0.54)
            self.particles.append([
                cx + math.cos(ang) * random.uniform(6.0, 14.0),
                cy + math.sin(ang) * random.uniform(2.0, 5.0),
                math.cos(ang) * random.uniform(8.0, 16.0),
                math.sin(ang) * random.uniform(2.5, 6.0),
                random.choice(("✦", "✧", "★", "·")),
                ttl, ttl, _rgb(rgb0), _rgb(rgb1),
            ])

    def _max_free_odds(self):
        if self.phase != "POINT_ON" or not self.line_bet or self.point not in ODDS_INFO:
            return 0
        return self.line_bet * ODDS_INFO[self.point][0]

    def _effective_he(self):
        # Compute weighted blended House Edge across all active table bets!
        tot_w = self._total_on_table()
        if tot_w > 0:
            weighted = 0.0
            if self.line_bet > 0:
                weighted += self.line_bet * (1.41 if self.line_type == "PASS" else 1.36)
            # free_odds contributes 0.00% * free_odds!
            weighted += self.field_bet * 2.78
            weighted += (self.place6_bet + self.place8_bet) * 1.52
            return weighted / float(tot_w)
        return ZONES[self.zone_idx][4]

    def _ensure_bankroll(self):
        if self.bankroll < BET_SIZES[0] and self._total_on_table() == 0:
            self.rebuy_count += 1
            self.bankroll += 1200
            self._flash_delta(1200)
            self._log(f"VEGAS MARKER #{self.rebuy_count}: +1200 CR", self.c_warn)
            self.banner = f"PIT CREDIT LINE #{self.rebuy_count}: +1200 CR ADDED!"
            self.banner_rgb = self.c_warn

    def _place_on_zone(self, zid=None):
        self._ensure_bankroll()
        if zid is None:
            zid = ZONES[self.zone_idx][0]
        chip = BET_SIZES[self.size_idx]
        # Snap strictly to multiple of 60!
        afford = (self.bankroll // 60) * 60
        amt = min(chip, afford)

        if zid == "ODDS":
            if self.phase != "POINT_ON" or self.line_bet <= 0:
                self.banner = "FREE ODDS ONLY AVAILABLE WHEN PUCK IS ON & PASS/DON'T ACTIVE!"
                self.banner_rgb = self.c_warn
                self.sfx.play("deflect")
                return False
            max_o = self._max_free_odds()
            room = ((max_o - self.free_odds) // 60) * 60
            if room < 60:
                self.banner = f"MAX {ODDS_INFO[self.point][0]}x FREE ODDS ACTIVE ({self.free_odds} CR · 0.00% HE)!"
                self.banner_rgb = self.c_good
                self.sfx.play("select")
                return False
            add_o = min(amt, room)
            if add_o < 60:
                self.banner = "NEED AT LEAST 60 CR FOR FREE ODDS!"
                self.banner_rgb = self.c_bad
                self.sfx.play("deflect")
                return False
            self.bankroll -= add_o
            self.free_odds += add_o
            ratio = ODDS_INFO[self.point][1 if self.line_type == "PASS" else 2]
            self.banner = f"ADDED +{add_o} FREE ODDS ({ratio} · 0.00% HE -> NET {self._effective_he():.2f}%)"
            self.banner_rgb = self.c_accent2
            self.border_flash = 0.18
            self.border_flash_col = 51
            self._log(f"+{add_o} Free Odds @ {ratio} (Net HE {self._effective_he():.2f}%)", self.c_accent2)
            self._sync_score()
            self.sfx.play("boost")
            return True

        if amt < 60:
            self.banner = "LOW BANKROLL (MIN CHIP 60 CR) · [Space] ROLL ACTIVE BETS"
            self.banner_rgb = self.c_warn
            self.sfx.play("deflect")
            return False

        if zid in ("PASS", "DONT"):
            if self.phase == "POINT_ON":
                self.banner = "LINE BETS LOCKED ON POINT ON! STACK FREE ODDS, FIELD, OR PLACE 6/8!"
                self.banner_rgb = self.c_warn
                self.sfx.play("deflect")
                return False
            if self.line_type is not None and self.line_type != zid:
                self.banner = f"ALREADY ON {self.line_type}! PRESS [c] TO SWITCH LINE SIDE"
                self.banner_rgb = self.c_warn
                self.sfx.play("deflect")
                return False
            self.bankroll -= amt
            self.line_type = zid
            self.line_bet += amt
            self.banner = f"STAKED +{amt} ON {zid} LINE (TOTAL {self.line_bet} CR) · [Space] COME-OUT ROLL!"
            self.banner_rgb = self.c_gold
            self._sync_score()
            self.sfx.play("select")
            return True

        if zid == "FIELD":
            self.bankroll -= amt
            self.field_bet += amt
            self.banner = f"FIELD 1-ROLL +{amt} (TOTAL {self.field_bet} CR) · [Space] ROLL!"
            self.banner_rgb = self.c_accent2
            self._sync_score()
            self.sfx.play("select")
            return True

        if zid == "PLACE6":
            self.bankroll -= amt
            self.place6_bet += amt
            st = "WORKING!" if self.phase == "POINT_ON" else "OFF ON COME-OUT"
            self.banner = f"PLACE 6 (7:6) +{amt} (TOTAL {self.place6_bet} · {st})"
            self.banner_rgb = self.c_accent2
            self._sync_score()
            self.sfx.play("select")
            return True

        if zid == "PLACE8":
            self.bankroll -= amt
            self.place8_bet += amt
            st = "WORKING!" if self.phase == "POINT_ON" else "OFF ON COME-OUT"
            self.banner = f"PLACE 8 (7:6) +{amt} (TOTAL {self.place8_bet} · {st})"
            self.banner_rgb = self.c_accent2
            self._sync_score()
            self.sfx.play("select")
            return True

        return False

    def _take_down(self):
        # Take down removable bets (everything except a contract PASS LINE bet during POINT_ON)
        refund = 0
        removed = []
        if self.free_odds > 0:
            refund += self.free_odds
            removed.append(f"ODDS {self.free_odds}")
            self.free_odds = 0
        if self.field_bet > 0:
            refund += self.field_bet
            removed.append(f"FIELD {self.field_bet}")
            self.field_bet = 0
        if self.place6_bet > 0:
            refund += self.place6_bet
            removed.append(f"PL6 {self.place6_bet}")
            self.place6_bet = 0
        if self.place8_bet > 0:
            refund += self.place8_bet
            removed.append(f"PL8 {self.place8_bet}")
            self.place8_bet = 0
        if self.line_bet > 0:
            if self.line_type == "PASS" and self.phase == "POINT_ON":
                pass  # Contract bet!
            else:
                refund += self.line_bet
                removed.append(f"{self.line_type} {self.line_bet}")
                self.line_bet = 0
                self.line_type = None

        if refund > 0:
            self.bankroll += refund
            self._sync_score()
            self.banner = f"TOOK DOWN +{refund} CR ({', '.join(removed)})"
            self.banner_rgb = self.c_accent2
            self._log(f"Took down +{refund} CR ({', '.join(removed)})", self.c_muted)
            self.sfx.play("select")
        elif self.line_type == "PASS" and self.phase == "POINT_ON":
            self.banner = "PASS LINE IS A CONTRACT BET — CANNOT REMOVE UNTIL POINT OR 7!"
            self.banner_rgb = self.c_warn
            self._log("Pass Line is contract-locked until Point or 7", self.c_warn)
            self.sfx.play("deflect")
        else:
            self.banner = "NO REMOVABLE CHIPS ON TABLE · [Enter] PLACE BET"
            self.banner_rgb = self.c_muted
            self.sfx.play("select")

    def _start_roll(self):
        if self.rolling:
            self._resolve_roll()
            return

        if self._total_on_table() == 0:
            # Zero-friction start: stage 1 chip on hovered valid slot (fallback to PASS on Come-Out)
            zid = ZONES[self.zone_idx][0]
            if zid == "ODDS" or (self.phase == "POINT_ON" and zid in ("PASS", "DONT")):
                zid = "FIELD" if self.phase == "POINT_ON" else "PASS"
            if not self._place_on_zone(zid):
                return

        self.d1, self.d2 = self._pf_roll()
        self.rolling = True
        self.roll_t = 0.0
        self.roll_dur = 0.62
        self.banner = f"SHOOTER COMING OUT... TABLE ACTION: {self._total_on_table()} CR"
        self.banner_rgb = self.c_gold
        self.sfx.play("jump")

    def _resolve_roll(self):
        self.rolling = False
        self.disp_d1, self.disp_d2 = self.d1, self.d2
        total = self.d1 + self.d2
        call = _dice_callout(self.d1, self.d2)
        self.total_rolls += 1
        self.history.insert(0, total)
        if len(self.history) > 16:
            self.history.pop()

        # CRITICAL FIX: capture had_odds BEFORE resetting self.free_odds!
        had_odds = self.free_odds > 0
        net_delta = 0
        events = []
        won_any = False
        lost_any = False

        # 1. Resolve independent 1-Roll FIELD bet
        if self.field_bet > 0:
            fw = self.field_bet
            self.field_bet = 0
            if total == 2:
                self.bankroll += fw * 3
                net_delta += fw * 2
                events.append(f"FIELD 2:1 +{fw * 2}")
                won_any = True
            elif total == 12:
                self.bankroll += fw * 4
                net_delta += fw * 3
                events.append(f"FIELD 3:1 +{fw * 3}")
                won_any = True
            elif total in (3, 4, 9, 10, 11):
                self.bankroll += fw * 2
                net_delta += fw
                events.append(f"FIELD +{fw}")
                won_any = True
            else:
                net_delta -= fw
                events.append(f"FIELD -{fw}")
                lost_any = True

        # 2. Resolve independent PLACE 6 & PLACE 8 (authentic: OFF on Come-Out, WORKING on Point ON!)
        if self.phase == "POINT_ON":
            if self.place6_bet > 0:
                if total == 6:
                    prof = (self.place6_bet * 7) // 6
                    self.bankroll += prof
                    net_delta += prof
                    events.append(f"PL6(7:6) +{prof}")
                    won_any = True
                elif total == 7:
                    net_delta -= self.place6_bet
                    events.append(f"PL6 -{self.place6_bet}")
                    self.place6_bet = 0
                    lost_any = True
            if self.place8_bet > 0:
                if total == 8:
                    prof = (self.place8_bet * 7) // 6
                    self.bankroll += prof
                    net_delta += prof
                    events.append(f"PL8(7:6) +{prof}")
                    won_any = True
                elif total == 7:
                    net_delta -= self.place8_bet
                    events.append(f"PL8 -{self.place8_bet}")
                    self.place8_bet = 0
                    lost_any = True

        # 3. Resolve Line Bet + Free Odds + Puck State Machine + Shooter Streak
        if self.phase == "COME_OUT":
            self.shooter_rolls += 1
            if total in (7, 11):
                if self.line_type == "PASS":
                    win = self.line_bet
                    self.bankroll += self.line_bet + win
                    net_delta += win
                    events.insert(0, f"NATURAL {total}! PASS +{win}")
                    won_any = True
                    self.line_bet = 0
                    self.line_type = None
                elif self.line_type == "DONT":
                    net_delta -= self.line_bet
                    events.insert(0, f"NATURAL {total}! DON'T -{self.line_bet}")
                    lost_any = True
                    self.line_bet = 0
                    self.line_type = None
                else:
                    events.insert(0, f"NATURAL {total} (COME-OUT)")
            elif total in (2, 3, 12):
                if self.line_type == "PASS":
                    net_delta -= self.line_bet
                    events.insert(0, f"CRAPS {total}! PASS -{self.line_bet}")
                    lost_any = True
                    self.line_bet = 0
                    self.line_type = None
                elif self.line_type == "DONT":
                    if total == 12:
                        self.bankroll += self.line_bet
                        events.insert(0, "CRAPS 12 BAR PUSH")
                    else:
                        win = self.line_bet
                        self.bankroll += self.line_bet + win
                        net_delta += win
                        events.insert(0, f"CRAPS {total}! DON'T +{win}")
                        won_any = True
                    self.line_bet = 0
                    self.line_type = None
                else:
                    events.insert(0, f"CRAPS {total} (COME-OUT)")
            else:
                self.phase = "POINT_ON"
                self.point = total
                ratio = ODDS_INFO[total][1 if self.line_type != "DONT" else 2]
                events.insert(0, f"POINT SET TO {total}! ({ratio} FREE ODDS OPEN)")
        else:
            pt = self.point
            if total == pt:
                self.shooter_rolls += 1
                self.points_made += 1
                self.best_streak = max(self.best_streak, self.shooter_rolls)
                if self.line_type == "PASS":
                    lw = self.line_bet
                    ow = 0
                    if self.free_odds > 0:
                        if pt in (4, 10):
                            ow = self.free_odds * 2
                        elif pt in (5, 9):
                            ow = (self.free_odds * 3) // 2
                        else:
                            ow = (self.free_odds * 6) // 5
                    self.bankroll += self.line_bet + lw + self.free_odds + ow
                    net_delta += lw + ow
                    od_s = f" +{ow} ODDS!" if ow else ""
                    events.insert(0, f"★ POINT {pt} HIT! +{lw} LINE{od_s}")
                    won_any = True
                elif self.line_type == "DONT":
                    loss = self.line_bet + self.free_odds
                    net_delta -= loss
                    events.insert(0, f"POINT {pt} HIT! DON'T -{loss}")
                    lost_any = True
                else:
                    events.insert(0, f"POINT {pt} MADE! PUCK OFF")
                self.phase = "COME_OUT"
                self.point = None
                self.line_bet = 0
                self.line_type = None
                self.free_odds = 0
            elif total == 7:
                self.best_streak = max(self.best_streak, self.shooter_rolls)
                if self.line_type == "DONT":
                    lw = self.line_bet
                    ow = 0
                    if self.free_odds > 0:
                        if pt in (4, 10):
                            ow = self.free_odds // 2
                        elif pt in (5, 9):
                            ow = (self.free_odds * 2) // 3
                        else:
                            ow = (self.free_odds * 5) // 6
                    self.bankroll += self.line_bet + lw + self.free_odds + ow
                    net_delta += lw + ow
                    od_s = f" +{ow} ODDS!" if ow else ""
                    events.insert(0, f"★ SEVEN OUT! DON'T +{lw}{od_s}")
                    won_any = True
                elif self.line_type == "PASS":
                    loss = self.line_bet + self.free_odds
                    net_delta -= loss
                    events.insert(0, f"SEVEN OUT! PASS -{loss}")
                    lost_any = True
                else:
                    events.insert(0, "SEVEN OUT! NEW SHOOTER")
                self.shooter_rolls = 0
                self.points_made = 0
                self.phase = "COME_OUT"
                self.point = None
                self.line_bet = 0
                self.line_type = None
                self.free_odds = 0
            else:
                self.shooter_rolls += 1
                self.best_streak = max(self.best_streak, self.shooter_rolls)
                if not events:
                    events.append(f"{call} ({self.d1}+{self.d2}) · POINT STAYS {pt}")

        self._sync_score()
        self._flash_delta(net_delta)
        summary = " · ".join(events)
        self.banner = f"[{self.d1}+{self.d2}={total:2d} {call}] {summary}"

        log_col = self.c_good if (won_any and net_delta >= 0) else (self.c_bad if (lost_any and net_delta < 0) else self.c_gold)
        self._log(f"#{self.total_rolls} [{self.d1}+{self.d2}={total}] {summary}", log_col)

        if won_any and net_delta >= 0:
            big = had_odds or net_delta >= 240
            self.banner_rgb = self.c_gold if big else self.c_good
            self.border_flash = 0.36 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.shake_t = 0.16
            self.shake_mag = 1.0
            self._sparks_center(22 if big else 14, self.c_gold, self.c_good)
            self.sfx.play("win" if big else "coin")
        elif lost_any and net_delta < 0:
            self.banner_rgb = self.c_bad
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.shake_t = 0.20
            self.shake_mag = 1.1
            self.crash_timer = 0.24
            self._sparks_center(12, self.c_bad, (150, 26, 38))
            self.sfx.play("crash")
        else:
            self.banner_rgb = self.c_gold
            self.sfx.play("deflect")

    def _reset_session(self):
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]
        self.bankroll = 1200
        self.best = 1200
        self.score = 1200.0
        self.rebuy_count = 0
        self.phase = "COME_OUT"
        self.point = None
        self.line_type = None
        self.line_bet = 0
        self.free_odds = 0
        self.field_bet = 0
        self.place6_bet = 0
        self.place8_bet = 0
        self.shooter_rolls = 0
        self.points_made = 0
        self.best_streak = 0
        self.total_rolls = 0
        self.rolling = False
        self.history.clear()
        self.delta_val = 0
        self.delta_t = 0.0
        self.particles.clear()
        self.log_lines.clear()
        self.banner = "FRESH VEGAS CRAPS TABLE · [Enter] BET · [Space] COME-OUT ROLL!"
        self.banner_rgb = self.c_gold
        self._log(f"Fresh Craps Pit · PF#{self.commit_short} · 1200 CR", self.c_gold)

    def on_key(self, action):
        self.ever_played = True
        self.last_input_t = time.monotonic()

        if action == "help":
            self.show_help = not self.show_help
            self.sfx.play("select")
            return
        if self.show_help:
            if action in ("esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return

        if action == "restart":
            self.sfx.play("select")
            self._reset_session()
            return

        if action == "space":
            self._start_roll()
            return

        if self.rolling:
            if action in ("slow", "enter", "action"):
                self._resolve_roll()
            return

        if action == "left":
            self.zone_idx = (self.zone_idx - 1) % len(ZONES)
            z = ZONES[self.zone_idx]
            self.banner = f"ZONE: {z[1]} ({z[3]} · HE {z[4]:.2f}%) — {z[5]}"
            self.banner_rgb = self.c_accent2
            self.sfx.play("select")
        elif action == "right":
            self.zone_idx = (self.zone_idx + 1) % len(ZONES)
            z = ZONES[self.zone_idx]
            self.banner = f"ZONE: {z[1]} ({z[3]} · HE {z[4]:.2f}%) — {z[5]}"
            self.banner_rgb = self.c_accent2
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.size_idx = min(len(BET_SIZES) - 1, self.size_idx + 1)
            self.banner = f"CHIP SIZE: {BET_SIZES[self.size_idx]} CR · [Enter] PLACE ON {ZONES[self.zone_idx][1]}"
            self.banner_rgb = self.c_gold
            self.sfx.play("select")
        elif action == "down":
            self.size_idx = max(0, self.size_idx - 1)
            self.banner = f"CHIP SIZE: {BET_SIZES[self.size_idx]} CR · [Enter] PLACE ON {ZONES[self.zone_idx][1]}"
            self.banner_rgb = self.c_gold
            self.sfx.play("select")
        elif action in ("1", "2", "3", "4"):
            self.size_idx = int(action) - 1
            self.banner = f"CHIP SIZE: {BET_SIZES[self.size_idx]} CR · [Enter] PLACE ON {ZONES[self.zone_idx][1]}"
            self.banner_rgb = self.c_gold
            self.sfx.play("select")
        elif action in ("enter", "action"):
            self._place_on_zone()
        elif action == "slow":
            self._take_down()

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
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1.0 <= nx < self.w - 1 and 1.0 <= ny < self.h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        if self.rolling:
            prev_tick = int(self.roll_t * 22.0)
            self.roll_t += dt
            if int(self.roll_t * 22.0) != prev_tick:
                self.disp_d1 = random.randint(1, 6)
                self.disp_d2 = random.randint(1, 6)
            if self.roll_t >= self.roll_dur:
                self._resolve_roll()

    def render(self, use_color):
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        chars = [row[:] for row in self._bg_ch]
        fgs = [row[:] for row in self._bg_fg]
        bgs = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg is not None:
                    bgs[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            rc, rf, rb = chars[r], fgs[r], bgs[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                rc[cc] = ch
                rf[cc] = fg
                if bg is not None:
                    rb[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, fill_bg):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0 + 1), r1):
                rc, rf, rb = chars[rr], fgs[rr], bgs[rr]
                for cc in range(max(0, c0 + 1), c1):
                    rc[cc] = " "
                    rf[cc] = self.c_text
                    rb[cc] = fill_bg
                put(rr, c0, "│", b_fg, fill_bg)
                put(rr, c1, "│", b_fg, fill_bg)
            put_str(r0, c0, "╭" + "─" * max(0, c1 - c0 - 1) + "╮", b_fg, fill_bg)
            put_str(r1, c0, "╰" + "─" * max(0, c1 - c0 - 1) + "╯", b_fg, fill_bg)
            if title and bw > 6:
                t = f" {title} "[: bw - 4]
                put_str(r0, c0 + 2, t, b_fg, fill_bg)

        eff_he = self._effective_he()
        inner_l = 3
        inner_r = stage_w - 3
        inner_w = max(20, inner_r - inner_l)
        scx = inner_l + inner_w // 2

        # --- ROW 0: TOP HEADER ---
        puck_s = f"PUCK:ON [{self.point}]" if self.phase == "POINT_ON" else "PUCK:OFF (COME-OUT)"
        if w >= 100:
            lh = f" ◆ VEGAS CRAPS PIT · {puck_s} · NET HE {eff_he:.2f}% · PF#{self.commit_short} "
            rh = f" BANK {self.bankroll} CR · TABLE {self._total_on_table()} CR · PEAK {self.best} CR · [?] "
        else:
            lh = f" ◆ CRAPS · {puck_s} · HE {eff_he:.2f}% "
            rh = f" BANK {self.bankroll} · BET {self._total_on_table()} · [?] "
        put_str(0, 1, lh, self.c_gold if self.phase == "POINT_ON" else self.c_accent2, self.c_panel, max_x=w - 2)
        put_str(0, max(len(lh) + 1, w - len(rh) - 1), rh, self.c_gold, self.c_panel)

        # --- 1. TOP POINT BOXES APRON & DEALER PUCK (OFF / ON) ---
        apron_r = 2
        apron_h = 4 if h >= 28 else 3
        puck_w = 9 if inner_w >= 66 else 7
        pt_w = min(14, max(8, (inner_w - puck_w - 4) // 6))
        tot_aw = puck_w + 6 * pt_w + 1
        ac0 = max(inner_l, scx - tot_aw // 2)

        off_hi = (self.phase == "COME_OUT")
        off_b = (240, 242, 248) if off_hi else self.c_border
        off_bg = (36, 40, 52) if off_hi else self.c_felt
        draw_box(apron_r, ac0, puck_w, apron_h, "", off_b, off_bg)
        put_str(apron_r + 1, ac0 + 1, ("● OFF ●" if off_hi else "  OFF  ").center(puck_w - 2)[: puck_w - 2],
                (255, 255, 255) if off_hi else self.c_muted, off_bg)
        if apron_h >= 4:
            put_str(apron_r + 2, ac0 + 1, ("PUCK" if off_hi else "····").center(puck_w - 2)[: puck_w - 2],
                    self.c_accent2 if off_hi else self.c_muted, off_bg)

        for idx_p, pt in enumerate(POINTS):
            pc = ac0 + puck_w + 1 + idx_p * pt_w
            is_pt = (self.point == pt)
            lbl = POINT_LABELS[pt]
            ratio = ODDS_INFO[pt][1 if self.line_type != "DONT" else 2]
            pb = self.c_gold if is_pt else self.c_border
            pbg = _lerp_rgb(self.c_felt, (92, 118, 38), 0.60) if is_pt else self.c_felt
            draw_box(apron_r, pc, pt_w, apron_h, "", pb, pbg)
            if is_pt:
                # Glowing ivory-white Vegas ON puck!
                put_str(apron_r, pc + 1, "● ON ●".center(pt_w - 2, "─")[: pt_w - 2], (18, 20, 24), (248, 246, 236))
            else:
                put_str(apron_r, pc + 1, f" {ratio} ".center(pt_w - 2, "─")[: pt_w - 2], self.c_muted, pbg)
            put_str(apron_r + 1, pc + 1, lbl.center(pt_w - 2)[: pt_w - 2],
                    self.c_gold if is_pt else self.c_text, pbg)
            if apron_h >= 4:
                pl_amt = self.place6_bet if pt == 6 else (self.place8_bet if pt == 8 else 0)
                sub = f"●{pl_amt}" if pl_amt > 0 else f"ODDS {ratio}"
                put_str(apron_r + 2, pc + 1, sub.center(pt_w - 2)[: pt_w - 2],
                        self.c_accent2 if pl_amt > 0 else self.c_muted, pbg)

        # --- 2. IMMEDIATE WIN / LOSE RULE RIBBON ---
        rule_r = apron_r + apron_h + (1 if h >= 26 else 0)
        if self.phase == "COME_OUT":
            if inner_w >= 86:
                r_str = " COME-OUT (PUCK OFF) ▸ PASS WIN: 7, 11  │  CRAPS: 2, 3, 12  │  SET POINT: 4,5,6,8,9,10 "
            else:
                r_str = " COME-OUT ▸ WIN: 7,11 │ CRAPS: 2,3,12 │ POINT: 4,5,6,8,9,10 "
            r_fg = self.c_accent2
        else:
            pt = self.point
            if self.line_type == "DONT":
                if inner_w >= 86:
                    r_str = f" POINT IS {pt} (PUCK ON) ▸ DON'T PASS WINS ON: 7  │  LOSES ON: {pt}  │  ODDS {ODDS_INFO[pt][2]} (0.00% HE!) "
                else:
                    r_str = f" POINT {pt} ▸ DON'T WIN: 7 │ LOSE: {pt} │ ODDS {ODDS_INFO[pt][2]} (0% HE) "
            else:
                if inner_w >= 86:
                    r_str = f" POINT IS {pt} (PUCK ON) ▸ PASS WINS ON: {pt}  │  SEVEN OUT LOSES ON: 7  │  ODDS {ODDS_INFO[pt][1]} (0.00% HE!) "
                else:
                    r_str = f" POINT {pt} ▸ PASS WIN: {pt} │ 7-OUT LOSE: 7 │ ODDS {ODDS_INFO[pt][1]} (0% HE) "
            r_fg = self.c_gold
        put_str(rule_r, max(inner_l, scx - len(r_str) // 2), r_str[:inner_w], r_fg, self.c_panel, max_x=inner_r)

        # --- 3. CENTER DICE PIT WITH HUGE 5x9 3D PIPPED CASINO DICE ---
        use_big_dice = (h >= 22 and inner_w >= 52)
        dw, dh = (9, 5) if use_big_dice else (5, 3)
        dart = DIE_9x5 if use_big_dice else DIE_5x3

        # Calculate vertical room between rule ribbon and bottom felt betting grid
        grid_h = 8 if h >= 32 else (6 if h >= 24 else 4)
        grid_r = max(rule_r + dh + 3, h - (5 if h >= 32 else 4) - grid_h)
        pit_top = rule_r + 1
        pit_bot = grid_r - 1
        pit_cy = (pit_top + pit_bot) // 2
        die_r = max(pit_top + 1, pit_cy - dh // 2)

        # Safe tumble offset (guarantees dice NEVER collide or clip edges!)
        if self.rolling:
            u = min(1.0, self.roll_t / max(0.01, self.roll_dur))
            arc = int(round(abs(math.sin(u * math.pi * 3.0)) * (1.0 - u) * (2.0 if h >= 26 else 1.0)))
            j1 = int(round(math.sin(self.t * 32.0) * 2.0))
            j2 = int(round(math.cos(self.t * 36.0) * 2.0))
        else:
            arc, j1, j2 = 0, 0, 0

        d_gap = 8 if inner_w >= 64 else 5
        d1_c = scx - dw - d_gap // 2 + j1
        d2_c = scx + (d_gap - d_gap // 2) + j2
        # Clamp strictly so d1 and d2 keep at least 2 cols gap
        if d1_c + dw + 2 > d2_c:
            d2_c = d1_c + dw + 2

        die_red = (196, 26, 42)
        die_edge = (255, 198, 198)
        die_pip = (255, 252, 242)
        die_side = (128, 16, 28)
        felt_sh = _scale_rgb(self.c_felt, 0.45)

        def draw_3d_die(dr, dc, val):
            # 3D right crimson bevel + bottom felt drop shadow
            for ri in range(dh):
                for ci, ch in enumerate(dart[val][ri]):
                    put(dr + ri, dc + ci, ch, die_pip if ch == "●" else die_edge, die_red, shake=True)
                if dc + dw < inner_r:
                    put(dr + ri, dc + dw, "▐", die_side, felt_sh, shake=True)
            if dr + dh < pit_bot + 1:
                for ci in range(1, dw + 1):
                    if dc + ci < inner_r:
                        put(dr + dh, dc + ci, "░", self.c_bg, felt_sh, shake=True)

        draw_3d_die(max(pit_top, die_r - arc), d1_c, self.disp_d1)
        draw_3d_die(max(pit_top, die_r - (arc // 2)), d2_c, self.disp_d2)

        # Dice Sum & Callout plaque cleanly below dice
        tot = self.disp_d1 + self.disp_d2
        call = _dice_callout(self.disp_d1, self.disp_d2)
        sum_plaque = f" ◆ {self.disp_d1} + {self.disp_d2} = {tot:2d}  ({call}) ◆ "
        sum_r = min(pit_bot, die_r + dh + 1)
        if sum_r > die_r + dh - 1 and sum_r < grid_r:
            put_str(sum_r, max(inner_l, scx - len(sum_plaque) // 2), sum_plaque,
                    self.c_gold if not self.rolling else self.c_warn, self.c_panel, max_x=inner_r)

        # --- 4. INTERACTIVE CRAPS FELT BETTING ZONES + VISUAL CHIP STACKS ---
        # 2 rows x 3 columns of big authentic felt zones (or 1x6 compact on 80x20)
        zone_amounts = {
            "PASS": self.line_bet if self.line_type == "PASS" else 0,
            "DONT": self.line_bet if self.line_type == "DONT" else 0,
            "ODDS": self.free_odds,
            "FIELD": self.field_bet,
            "PLACE6": self.place6_bet,
            "PLACE8": self.place8_bet,
        }

        if grid_h >= 6:
            # 2x3 spacious felt zone boxes with chip stacks!
            z_bh = 3 if grid_h < 8 else 4
            z_bw = max(16, (inner_w - 4) // 3)
            gz0 = max(inner_l, scx - (z_bw * 3 + 4) // 2)
            for idx_z, (zid, zname, zshort, zpay, zhe, zdesc) in enumerate(ZONES):
                zr = grid_r + (idx_z // 3) * z_bh
                zc = gz0 + (idx_z % 3) * (z_bw + 2)
                if zr + z_bh > h - 3:
                    continue
                sel = (idx_z == self.zone_idx)
                amt = zone_amounts[zid]
                b_fg = self.c_gold if sel else (self.c_accent2 if amt > 0 else self.c_border)
                f_bg = _lerp_rgb(self.c_felt, self.c_gold, 0.22) if sel else (
                    _lerp_rgb(self.c_felt, self.c_accent2, 0.16) if amt > 0 else self.c_panel
                )
                draw_box(zr, zc, z_bw, z_bh, "", b_fg, f_bg)
                hdr = f"▶ {zname} ◀" if sel else f"  {zname}  "
                put_str(zr + 1, zc + 1, hdr.center(z_bw - 2)[: z_bw - 2],
                        self.c_gold if sel else self.c_text, f_bg)
                if z_bh >= 4:
                    if amt > 0:
                        chips = "◉" * min(5, max(1, amt // 60))
                        c_line = f"{chips} {amt} CR"
                        put_str(zr + 2, zc + 1, c_line.center(z_bw - 2)[: z_bw - 2], self.c_gold, f_bg)
                    else:
                        info = f"{zpay} · HE {zhe:.2f}%"
                        put_str(zr + 2, zc + 1, info.center(z_bw - 2)[: z_bw - 2], self.c_muted, f_bg)
                else:
                    if amt > 0:
                        put_str(zr + 1, zc + z_bw - 8, f"●{amt:4d}", self.c_gold, f_bg)
        else:
            # Compact 1x6 felt bar for 80x20
            seg = max(10, inner_w // 6)
            for idx_z, (zid, zname, zshort, zpay, zhe, _) in enumerate(ZONES):
                zc = inner_l + idx_z * seg
                sel = (idx_z == self.zone_idx)
                amt = zone_amounts[zid]
                tok = f"{zshort}:{amt}" if amt > 0 else zshort
                if sel:
                    tok = f"[{tok}]"
                put_str(grid_r + 1, zc, tok.center(seg - 1)[: seg - 1],
                        (18, 16, 12) if sel else (self.c_gold if amt > 0 else self.c_text),
                        self.c_gold if sel else (self.c_panel if amt > 0 else self.c_felt), max_x=inner_r)

        # Chip rack above banner (if space)
        chip_r = h - 4
        if chip_r > grid_r + (grid_h if grid_h >= 6 else 2):
            c_parts = []
            for ci, sz in enumerate(BET_SIZES):
                sel = (ci == self.size_idx)
                c_parts.append((f"[{ci+1}:{sz}]" if sel else f" {ci+1}:{sz} ", sel))
            tot_cl = 6 + sum(len(t) for t, _ in c_parts) + len(c_parts) - 1
            cx = max(inner_l, scx - tot_cl // 2)
            put_str(chip_r, cx, "CHIPS:", self.c_muted)
            cx += 6
            for tok, sel in c_parts:
                put_str(chip_r, cx, tok, (18, 16, 12) if sel else self.c_text,
                        self.c_gold if sel else self.c_panel, max_x=inner_r)
                cx += len(tok) + 1

        # Action / Outcome Banner (row h - 3)
        btxt = f" {self.banner} "[:inner_w]
        put_str(h - 3, max(inner_l, scx - len(btxt) // 2), btxt, self.banner_rgb, self.c_panel, max_x=inner_r)

        # --- 5. RIGHT COMMAND HUD: SHOOTER STREAK METER + LIVE HE + PIT LOG ---
        if wide and hud_w >= 26:
            hx = stage_w + 2
            hw = hud_w - 4
            put_str(2, hx, "★ DOWNTOWN VEGAS PIT ★"[:hw], self.c_gold, self.c_bg2)
            put_str(3, hx, f"PF#{self.commit_short} · ROLLS #{self.total_rolls}"[:hw], self.c_muted, self.c_bg2)
            put_str(4, hx, "─" * hw, self.c_border, self.c_bg2)

            put_str(5, hx, "BANKROLL", self.c_muted, self.c_bg2)
            bs = f"{self.bankroll} CR"
            put_str(6, hx, bs, self.c_gold, self.c_bg2)
            if self.delta_t > 0.0 and self.delta_val != 0:
                sgn = "+" if self.delta_val > 0 else ""
                ds = f" {sgn}{self.delta_val}"
                put_str(6, hx + len(bs) + 1, ds[: max(0, hw - len(bs) - 1)],
                        self.c_good if self.delta_val > 0 else self.c_bad, self.c_bg2)

            put_str(8, hx, f"ON TABLE: {self._total_on_table()} CR"[:hw], self.c_accent2, self.c_bg2)
            put_str(9, hx, f"PEAK    : {self.best} CR"[:hw], self.c_text, self.c_bg2)

            # Shooter Streak Meter!
            put_str(11, hx, "─" * hw, self.c_border, self.c_bg2)
            if self.shooter_rolls >= 8 or self.points_made >= 2:
                st_lbl, st_col = "★ HOT SHOOTER! ★", self.c_gold
            elif self.shooter_rolls >= 4 or self.points_made >= 1:
                st_lbl, st_col = "▲ WARMING UP ▲", self.c_good
            else:
                st_lbl, st_col = "● FRESH SHOOTER", self.c_accent2
            put_str(12, hx, f"STREAK: {st_lbl}"[:hw], st_col, self.c_bg2)
            bar_w = max(8, hw - 16)
            sf = min(bar_w, int(round((min(10, self.shooter_rolls) / 10.0) * bar_w)))
            put_str(13, hx, f"ROLLS {self.shooter_rolls:2d} [" + "█" * sf + "░" * (bar_w - sf) + "]", st_col, self.c_bg2)
            put_str(14, hx, f"POINTS MADE: {self.points_made} · BEST: {self.best_streak}"[:hw], self.c_text, self.c_bg2)

            # Blended Live House Edge Gauge (rewards adding 3-4-5x Free Odds!)
            put_str(16, hx, "─" * hw, self.c_border, self.c_bg2)
            he_col = self.c_good if eff_he < 0.70 else (self.c_warn if eff_he < 1.60 else self.c_bad)
            hb = max(8, hw - 15)
            hf = min(hb, int(round(min(1.0, eff_he / 3.0) * hb)))
            put_str(17, hx, f"NET HE {eff_he:4.2f}% [" + "█" * hf + "░" * (hb - hf) + "]", he_col, self.c_bg2)
            put_str(18, hx, "LOWER = BETTER (ODDS=0.00%!)"[:hw], self.c_muted, self.c_bg2)

            # Recent Roll Chips
            put_str(20, hx, "RECENT ROLLS", self.c_gold, self.c_bg2)
            if self.history:
                rx = hx
                for rn in self.history[:10]:
                    tok = f"{rn:2d}"
                    if rx + 3 > hx + hw:
                        break
                    rbg = (168, 32, 46) if rn == 7 else ((24, 132, 74) if rn == 11 else ((126, 54, 24) if rn in (2, 3, 12) else self.c_panel))
                    put_str(21, rx, tok, (250, 248, 240), rbg)
                    rx += 3
            else:
                put_str(21, hx, "(No rolls yet)"[:hw], self.c_muted, self.c_bg2)

            # Pit Event Log
            log_r = 23
            if log_r + 3 < h - 2:
                put_str(log_r, hx, "─" * hw, self.c_border, self.c_bg2)
                put_str(log_r + 1, hx, "PIT EVENT LOG", self.c_accent2, self.c_bg2)
                avail_log = max(1, (h - 2) - (log_r + 2))
                for li, (ltxt, lcol) in enumerate(self.log_lines[-avail_log:]):
                    put_str(log_r + 2 + li, hx, ("▸ " + ltxt)[:hw], lcol, self.c_bg2)

        # --- SAFE CELEBRATION PARTICLES ---
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr, pc = int(round(py)), int(round(px))
            if 2 <= pr < h - 3 and 2 <= pc < stage_w - 2 and chars[pr][pc] == " ":
                put(pr, pc, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # --- BOTTOM CONTROLS BAR (Row h - 1) ---
        if w >= 100:
            ctrl = f" [←/→] Зона · [↑/↓/1-4] Фишка ({BET_SIZES[self.size_idx]}) · [Enter] Ставка · [Space] Бросок · [c] Снять · [r] Рестарт · [?] "
        else:
            ctrl = f" [←→]Зона · [↑↓/1-4]{BET_SIZES[self.size_idx]} · [Enter]Ставка · [Space]Бросок · [c]Снять · [?] "
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], self.c_text, self.c_panel)

        # --- HELP & LEGEND OVERLAY ([?]) ---
        if self.show_help:
            mw = min(w - 6, 76)
            mh = min(h - 4, 19)
            mr = max(1, (h - mh) // 2)
            mc = max(2, (w - mw) // 2)
            draw_box(mr, mc, mw, mh, "★ DOWNTOWN VEGAS CRAPS — RULES & KEYS [?] ★", self.c_gold, self.c_panel)
            help_rows = (
                ("PHASE 1 — COME-OUT ROLL (PUCK OFF):", self.c_gold),
                ("  PASS LINE (1.41% HE) : Wins on 7, 11 | Loses on 2, 3, 12 | Else sets POINT.", self.c_text),
                ("  DON'T PASS (1.36% HE): Wins on 2, 3 | Push on 12 (Bar 12) | Loses on 7, 11.", self.c_text),
                ("PHASE 2 — POINT IS ON (PUCK ON [4,5,6,8,9,10]):", self.c_gold),
                ("  PASS wins if Point rolls before 7. DON'T PASS wins if 7 rolls before Point.", self.c_text),
                ("  3x-4x-5x FREE ODDS (0.00% HOUSE EDGE!): Pays true odds 2:1 (4/10), 3:2 (5/9),", self.c_good),
                ("  6:5 (6/8) on Pass (inverse on Don't) — slashes your Net House Edge!", self.c_good),
                ("SIDE BETS (STACKABLE ANYTIME):", self.c_accent2),
                ("  FIELD (1-Roll): 2 pays 2:1, 12 pays 3:1, 3/4/9/10/11 pay 1:1.", self.c_text),
                ("  PLACE 6 & PLACE 8 (1.52% HE): Pay 7:6 on hit (OFF on Come-Out, ON on Point).", self.c_text),
                ("CONTROLS:", self.c_gold),
                ("  [←/→] Select Zone  | [↑/↓ or 1-4] Chip Size (60/120/240/300)", self.c_text),
                ("  [Enter] Stack Chip | [Space] Roll / Quick Stop | [c] Take Down | [r] Restart", self.c_text),
                ("  Press [?], [Space], or [Esc] to return to the Craps Pit.", self.c_good),
            )
            for idx_h, (htxt, hcol) in enumerate(help_rows):
                if mr + 2 + idx_h < mr + mh - 1:
                    put_str(mr + 2 + idx_h, mc + 2, htxt[: mw - 4], hcol, self.c_panel)

        # --- FAST RLE TRUECOLOR ANSI ENCODER (EXACTLY h ROWS) ---
        if not use_color:
            return ["".join(chars[r]) for r in range(h)]

        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()

        rows = []
        for r in range(h):
            rc = chars[r]
            rf = fgs[r]
            rb = bgs[r]
            out = []
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = rf[c]
                bg = rb[c]
                if fg != cur_fg or bg != cur_bg:
                    if c > run_start:
                        out.append("".join(rc[run_start:c]))
                    run_start = c
                    key = (fg, bg)
                    esc = cache.get(key)
                    if esc is None:
                        if fg is None:
                            esc = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        else:
                            esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        cache[key] = esc
                    out.append(esc)
                    cur_fg = fg
                    cur_bg = bg
            if w > run_start:
                out.append("".join(rc[run_start:w]))
            out.append("\x1b[0m")
            rows.append("".join(out))
        return rows
