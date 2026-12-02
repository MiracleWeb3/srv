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


# Authentic European single-zero wheel sequence (37 pockets clockwise)
WHEEL = (
    0, 32, 15, 19, 4, 21, 2, 25, 17, 34, 6, 27, 13, 36, 11, 30, 8, 23, 10,
    5, 24, 16, 33, 1, 20, 14, 31, 9, 22, 18, 29, 7, 28, 12, 35, 3, 26,
)
WHEEL_POS = {num: idx for idx, num in enumerate(WHEEL)}
RED_NUMS = frozenset((
    1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36,
))
VOISINS_TRIO = frozenset((0, 2, 3))
VOISINS_OTHER = frozenset((4, 7, 12, 15, 18, 19, 21, 22, 25, 26, 28, 29, 32, 35))
VOISINS_ALL = VOISINS_TRIO | VOISINS_OTHER
TIERS_ALL = frozenset((5, 8, 10, 11, 13, 16, 23, 24, 27, 30, 33, 36))
ORPHELINS_HI = frozenset((1, 17))
ORPHELINS_OTHER = frozenset((6, 9, 14, 20, 31, 34))
ORPHELINS_ALL = ORPHELINS_HI | ORPHELINS_OTHER

EVEN_MONEY_BETS = frozenset(("LOW", "EVEN", "RED", "BLACK", "ODD", "HIGH"))
BET_SIZES = (25, 50, 100, 250, 500)

DEFAULT_THEME = {
    "key": "montecarlo",
    "name": "MONTE CARLO",
    "bg": (7, 22, 16),
    "bg2": (11, 32, 23),
    "panel": (14, 36, 26),
    "border": (112, 132, 92),
    "text": (246, 241, 228),
    "muted": (150, 178, 158),
    "accent": (242, 202, 96),
    "accent2": (122, 218, 238),
    "good": (102, 232, 152),
    "warn": (246, 198, 80),
    "bad": (238, 78, 92),
    "gold": (255, 220, 102),
}

_SENTINEL = object()

# Interactive 6-row European Felt Layout:
# Rows 0..2: 0 + 3x12 straight numbers + 2:1 Columns
# Row 3: 1ST12 | 2ND12 | 3RD12
# Row 4: LOW | EVEN | RED | BLACK | ODD | HIGH
# Row 5: VOISINS | TIERS | ORPHELINS
FELT_ROW0 = ("N0",) + tuple(f"N{3 + i * 3}" for i in range(12)) + ("COL3",)
FELT_ROW1 = ("N0",) + tuple(f"N{2 + i * 3}" for i in range(12)) + ("COL2",)
FELT_ROW2 = ("N0",) + tuple(f"N{1 + i * 3}" for i in range(12)) + ("COL1",)
FELT_ROW3 = ("1ST12", "2ND12", "3RD12")
FELT_ROW4 = ("LOW", "EVEN", "RED", "BLACK", "ODD", "HIGH")
FELT_ROW5 = ("VOISINS", "TIERS", "ORPHELINS")
FELT_ROWS = (FELT_ROW0, FELT_ROW1, FELT_ROW2, FELT_ROW3, FELT_ROW4, FELT_ROW5)


def _pocket_color_name(n):
    if n == 0:
        return "GRN"
    return "RED" if n in RED_NUMS else "BLK"


def _pocket_bg(n, highlight=False):
    if n == 0:
        return (34, 196, 98) if highlight else (16, 126, 58)
    if n in RED_NUMS:
        return (226, 46, 62) if highlight else (154, 24, 38)
    return (68, 76, 102) if highlight else (24, 26, 38)


def _bet_info(bet_id):
    """Return (label, payout_str, he_str)."""
    if bet_id.startswith("N"):
        num = int(bet_id[1:])
        cname = _pocket_color_name(num)
        return f"STRAIGHT {num} {cname}", "35:1", "2.70%"
    table = {
        "COL1": ("COLUMN 1 (1,4..34)", "2:1", "2.70%"),
        "COL2": ("COLUMN 2 (2,5..35)", "2:1", "2.70%"),
        "COL3": ("COLUMN 3 (3,6..36)", "2:1", "2.70%"),
        "1ST12": ("1ST DOZEN (1-12)", "2:1", "2.70%"),
        "2ND12": ("2ND DOZEN (13-24)", "2:1", "2.70%"),
        "3RD12": ("3RD DOZEN (25-36)", "2:1", "2.70%"),
        "LOW": ("1-18 LOW (LA PARTAGE)", "1:1", "1.35% LP"),
        "HIGH": ("19-36 HIGH (LA PARTAGE)", "1:1", "1.35% LP"),
        "EVEN": ("EVEN (LA PARTAGE)", "1:1", "1.35% LP"),
        "ODD": ("ODD (LA PARTAGE)", "1:1", "1.35% LP"),
        "RED": ("RED (LA PARTAGE)", "1:1", "1.35% LP"),
        "BLACK": ("BLACK (LA PARTAGE)", "1:1", "1.35% LP"),
        "VOISINS": ("VOISINS DU ZERO (17#)", "2-2.7x", "2.70%"),
        "TIERS": ("TIERS DU CYLINDRE (12#)", "2:1", "2.70%"),
        "ORPHELINS": ("ORPHELINS (8#)", "2.6-6.2x", "2.70%"),
    }
    return table.get(bet_id, (bet_id, "1:1", "2.70%"))


def _bet_covers(bet_id, n):
    if bet_id.startswith("N"):
        return n == int(bet_id[1:])
    if bet_id == "RED":
        return n in RED_NUMS
    if bet_id == "BLACK":
        return n != 0 and n not in RED_NUMS
    if bet_id == "ODD":
        return n > 0 and n % 2 == 1
    if bet_id == "EVEN":
        return n > 0 and n % 2 == 0
    if bet_id == "LOW":
        return 1 <= n <= 18
    if bet_id == "HIGH":
        return 19 <= n <= 36
    if bet_id == "1ST12":
        return 1 <= n <= 12
    if bet_id == "2ND12":
        return 13 <= n <= 24
    if bet_id == "3RD12":
        return 25 <= n <= 36
    if bet_id == "COL1":
        return n > 0 and n % 3 == 1
    if bet_id == "COL2":
        return n > 0 and n % 3 == 2
    if bet_id == "COL3":
        return n > 0 and n % 3 == 0
    if bet_id == "VOISINS":
        return n in VOISINS_ALL
    if bet_id == "TIERS":
        return n in TIERS_ALL
    if bet_id == "ORPHELINS":
        return n in ORPHELINS_ALL
    return False


def _bet_return(bet_id, wager, pocket):
    """Returns (total_returned, is_la_partage)."""
    if bet_id.startswith("N"):
        return (wager * 36, False) if pocket == int(bet_id[1:]) else (0, False)
    if bet_id in EVEN_MONEY_BETS:
        if _bet_covers(bet_id, pocket):
            return wager * 2, False
        if pocket == 0:
            return wager // 2, True
        return 0, False
    if bet_id in ("1ST12", "2ND12", "3RD12", "COL1", "COL2", "COL3", "TIERS"):
        return (wager * 3, False) if _bet_covers(bet_id, pocket) else (0, False)
    if bet_id == "VOISINS":
        if pocket in VOISINS_TRIO:
            return int(round(wager * 24.0 / 9.0)), False
        if pocket in VOISINS_OTHER:
            return wager * 2, False
        return 0, False
    if bet_id == "ORPHELINS":
        if pocket in ORPHELINS_HI:
            return int(round(wager * 36.0 / 5.0)), False
        if pocket in ORPHELINS_OTHER:
            return int(round(wager * 18.0 / 5.0)), False
        return 0, False
    return 0, False


class Game:
    V2_KEYS = True
    TITLE = "MONTE CARLO EUROPEAN ROULETTE"
    CONTROLS = "[←→↑↓/WASD] Сукно · [Enter] Фишка · [Space] Спин/Стоп · [1-5] Номинал · [c] Сброс/Rebet · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._wheel_geom = {}

        # Provably Fair HMAC-SHA256 RNG with unbiased rejection sampling
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "monte-carlo-eu"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.size_idx = 2  # 100 CR
        self.rebuy_count = 0

        # Interactive 2D cursor on felt (start on RED for instant intuitive spin!)
        self.cur_row = 4
        self.cur_col = 2  # RED
        self.bets = {}      # bet_id -> amount staged on table
        self.last_bets = {} # previous spin bets for 1-key Rebet

        self.state = "READY"  # READY | SPINNING | SETTLED
        self.wheel_pos = 0.0  # pocket index at top pointer (0..37)
        self.spin_start_pos = 0.0
        self.spin_end_pos = 0.0
        self.spin_t = 0.0
        self.spin_dur = 2.35
        self.target_idx = 0
        self.last_tick_slot = 0
        self.ball_angle = -math.pi * 0.5
        self.ball_start_angle = -math.pi * 0.5
        self.ball_rad_norm = 0.75
        self.won_num = None

        # Pure clean spin history (NO fake pre-populated numbers!)
        self.history = []
        self.hit_counts = {n: 0 for n in range(37)}
        self.spins_done = 0
        self.delta_val = 0
        self.delta_t = 0.0

        self.banner = "MONTE CARLO SALON · [Enter] PLACE CHIP · [Space] SPIN WHEEL"
        self.banner_rgb = self.theme["gold"]

        self.log_lines = []
        self.show_help = False
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.crashed_after_done = False
        self.crash_timer = 0.0

        self.t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        self._rebuild_bg()
        self._log(f"Salon opened · PF#{self.commit_short} · 1000 CR", self.c_gold)
        self._log("La Partage active: 50% back on 0 (1.35% HE)", self.c_accent2)

    def _log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.c_text
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 16:
            self.log_lines = self.log_lines[-16:]

    def _flash_delta(self, amount):
        if amount != 0:
            self.delta_val = amount
            self.delta_t = 2.5

    def _cur_bet_id(self):
        row = FELT_ROWS[self.cur_row]
        return row[min(self.cur_col, len(row) - 1)]

    def _total_wager(self):
        return sum(self.bets.values())

    def _update_colors(self):
        th = self.theme
        self.c_bg = _rgb(th["bg"])
        self.c_bg2 = _rgb(th["bg2"])
        self.c_panel = _rgb(th["panel"])
        self.c_border = _rgb(th["border"])
        self.c_felt = _lerp_rgb(th["bg"], (10, 42, 26), 0.36)
        self.c_felt_hi = _lerp_rgb(th["bg2"], (18, 62, 38), 0.36)
        self.c_wood = _lerp_rgb(th["border"], (128, 64, 34), 0.45)
        self.c_wood_dark = _lerp_rgb(th["bg"], (56, 26, 16), 0.45)
        self.c_brass = _lerp_rgb(th["gold"], (228, 186, 86), 0.5)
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
        hud_w = max(30, min(42, int(w * 0.27))) if wide else 0
        stage_w = (w - hud_w) if wide else w
        return wide, stage_w, hud_w

    def _rebuild_bg(self):
        self._update_colors()
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[self.c_muted] * w for _ in range(h)]
        bg_bg = [[self.c_bg] * w for _ in range(h)]

        # Header and footer bars
        for c in range(w):
            bg_bg[0][c] = self.c_panel
            bg_bg[h - 1][c] = self.c_panel

        # Stage emerald baize interior
        for r in range(1, h - 1):
            row_b = bg_bg[r]
            for c in range(1, stage_w - 1):
                row_b[c] = self.c_felt if (r % 2 == 0) else self.c_felt_hi
        # Stage double brass-mahogany border
        for c in range(1, stage_w - 1):
            bg_ch[1][c], bg_fg[1][c], bg_bg[1][c] = "═", self.c_wood, self.c_wood_dark
            bg_ch[h - 2][c], bg_fg[h - 2][c], bg_bg[h - 2][c] = "═", self.c_wood, self.c_wood_dark
        for r in range(2, h - 2):
            bg_ch[r][1], bg_fg[r][1], bg_bg[r][1] = "║", self.c_wood, self.c_wood_dark
            bg_ch[r][stage_w - 2], bg_fg[r][stage_w - 2], bg_bg[r][stage_w - 2] = "║", self.c_wood, self.c_wood_dark
        bg_ch[1][1], bg_fg[1][1], bg_bg[1][1] = "╔", self.c_gold, self.c_wood_dark
        bg_ch[1][stage_w - 2], bg_fg[1][stage_w - 2], bg_bg[1][stage_w - 2] = "╗", self.c_gold, self.c_wood_dark
        bg_ch[h - 2][1], bg_fg[h - 2][1], bg_bg[h - 2][1] = "╚", self.c_gold, self.c_wood_dark
        bg_ch[h - 2][stage_w - 2], bg_fg[h - 2][stage_w - 2], bg_bg[h - 2][stage_w - 2] = "╝", self.c_gold, self.c_wood_dark

        title_inlay = "══◈ MONTE CARLO EUROPEAN WHEEL ROOM ◈══"
        tx = max(3, stage_w // 2 - len(title_inlay) // 2)
        for i, ch in enumerate(title_inlay):
            if tx + i < stage_w - 3:
                bg_ch[1][tx + i] = ch
                bg_fg[1][tx + i] = self.c_gold

        # Precompute Circular Roulette Wheel geometry!
        # On wide: wheel sits on left half of Main Stage; felt sits on right half of Main Stage.
        # On compact (80x20): mini circular wheel on left (23 cols) + compact felt on right!
        if wide:
            felt_need = 60
            wheel_zone_w = max(34, stage_w - felt_need - 3)
            rad_y = min((h - 10) // 2, int((wheel_zone_w - 3) // 4))
            rad_y = max(7, min(20, rad_y))
            rad_x = int(round(rad_y * 2.0))
            w_cx = 3 + wheel_zone_w // 2
            w_cy = max(2 + rad_y + 1, (h - 4) // 2)
            felt_c0 = 3 + wheel_zone_w + 1
        else:
            rad_y = max(5, min(7, (h - 7) // 2))
            rad_x = int(round(rad_y * 1.9))
            w_cx = 3 + rad_x + 1
            w_cy = max(2 + rad_y, (h - 2) // 2)
            felt_c0 = w_cx + rad_x + 3

        pocket_cells = []   # (r, c, sector_offset_float)
        hub_cells = []      # (r, c, dx_norm, dy_norm)
        rim_points = []     # for safe celebration sparks along the outer bowl

        for r in range(max(2, w_cy - rad_y - 1), min(h - 2, w_cy + rad_y + 2)):
            dy = (r - w_cy) / float(max(1, rad_y))
            for c in range(max(2, w_cx - rad_x - 1), min(stage_w - 2, w_cx + rad_x + 2)):
                dx = (c - w_cx) / float(max(1, rad_x))
                dist = math.hypot(dx, dy)
                if dist > 1.03:
                    continue
                ang = math.atan2(dy, dx)  # -pi..pi; -pi/2 is top pointer!
                # Map angle so -pi/2 -> 0.0, clockwise -> 0..37
                norm_ang = ((ang + math.pi * 0.5) % math.tau) / math.tau
                sec_off = norm_ang * 37.0

                if dist >= 0.85:
                    # Outer polished mahogany bowl & golden rail
                    bg_bg[r][c] = self.c_wood_dark
                    if dist >= 0.96:
                        bg_ch[r][c] = "·"
                        bg_fg[r][c] = self.c_gold
                        rim_points.append((r, c))
                    else:
                        bg_ch[r][c] = " "
                        bg_fg[r][c] = self.c_wood
                elif dist >= 0.78:
                    # Ball track groove (smooth dark walnut track)
                    bg_bg[r][c] = _lerp_rgb(self.c_wood_dark, (28, 18, 12), 0.5)
                    bg_ch[r][c] = " "
                    bg_fg[r][c] = self.c_muted
                elif dist >= 0.45:
                    # Spinning 37-pocket colored ring!
                    pocket_cells.append((r, c, sec_off))
                elif dist >= 0.37:
                    # Inner golden brass bezel ring
                    bg_bg[r][c] = _lerp_rgb(self.c_wood_dark, self.c_brass, 0.35)
                    bg_ch[r][c] = "·"
                    bg_fg[r][c] = self.c_gold
                else:
                    # Central wooden cone + spinning turret spokes
                    bg_bg[r][c] = self.c_wood_dark
                    hub_cells.append((r, c, dx, dy))

        # Place 8 golden diamond deflectors on the outer mahogany track
        for di in range(8):
            ang = di * (math.tau / 8.0) + math.pi / 8.0
            dr = int(round(w_cy + math.sin(ang) * rad_y * 0.90))
            dc = int(round(w_cx + math.cos(ang) * rad_x * 0.90))
            if 2 <= dr < h - 2 and 2 <= dc < stage_w - 2:
                bg_ch[dr][dc] = "◆"
                bg_fg[dr][dc] = self.c_gold

        # Precompute 12 (or 18 on huge screens) clock-label ring positions around pockets
        n_labels = 18 if rad_y >= 16 else (12 if rad_y >= 10 else 8)
        label_slots = []
        for li in range(n_labels):
            ang = -math.pi * 0.5 + (li * math.tau / n_labels)
            lr = int(round(w_cy + math.sin(ang) * rad_y * 0.62))
            lc = int(round(w_cx + math.cos(ang) * rad_x * 0.62))
            sec_off = (li / float(n_labels)) * 37.0
            label_slots.append((lr, lc, sec_off))

        self._wheel_geom = {
            "cx": w_cx,
            "cy": w_cy,
            "rad_x": rad_x,
            "rad_y": rad_y,
            "pocket_cells": pocket_cells,
            "hub_cells": hub_cells,
            "label_slots": label_slots,
            "rim_points": rim_points,
            "felt_c0": felt_c0,
            "wide": wide,
            "stage_w": stage_w,
            "hud_w": hud_w,
        }

        # Right Command HUD & Event Log frame
        if wide and hud_w >= 26:
            px0 = stage_w
            px1 = w - 1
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

    def _pf_pocket_index(self):
        """Unbiased HMAC-SHA256 selection in [0, 36] using rejection sampling."""
        self.nonce += 1
        n = 37
        limit = (1 << 64) - ((1 << 64) % n)
        cursor = 0
        while True:
            msg = f"{self.client_seed}:{self.nonce}:{cursor}".encode()
            digest = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            v = int.from_bytes(digest[:8], "big")
            if v < limit:
                return v % n
            cursor += 1

    def _sparks_rim(self, count, rgb0, rgb1):
        rim = self._wheel_geom.get("rim_points") or []
        if not rim:
            return
        cx = self._wheel_geom["cx"]
        cy = self._wheel_geom["cy"]
        for _ in range(count):
            rr, cc = random.choice(rim)
            dx = cc - cx
            dy = rr - cy
            d = max(1.0, math.hypot(dx, dy))
            ttl = random.uniform(0.24, 0.52)
            self.particles.append([
                float(cc), float(rr),
                (dx / d) * random.uniform(5.0, 12.0),
                (dy / d) * random.uniform(2.5, 6.0),
                random.choice(("✦", "✧", "★", "·")),
                ttl, ttl, _rgb(rgb0), _rgb(rgb1),
            ])

    def _ensure_bankroll(self):
        if self.bankroll < BET_SIZES[0] and not self.bets:
            self.rebuy_count += 1
            self.bankroll += 1000
            self._flash_delta(1000)
            self._log(f"SALON CREDIT #{self.rebuy_count}: +1000 CR", self.c_warn)
            self.banner = f"HOUSE CREDIT LINE #{self.rebuy_count}: +1000 CR ADDED!"
            self.banner_rgb = self.c_warn

    def _place_chip_on_cursor(self):
        self._ensure_bankroll()
        chip = BET_SIZES[self.size_idx]
        if self.bankroll < chip:
            chip = self.bankroll
        if chip <= 0:
            self.banner = "NO CREDITS LEFT TO STACK! [Space] SPIN OR [c] CLEAR"
            self.banner_rgb = self.c_warn
            self.sfx.play("deflect")
            return False
        bid = self._cur_bet_id()
        self.bankroll -= chip
        self.bets[bid] = self.bets.get(bid, 0) + chip
        lbl, pay, _ = _bet_info(bid)
        self.banner = f"CHIP +{chip} ON {lbl} ({pay}) · TOTAL BET {self._total_wager()} CR · [Space] SPIN"
        self.banner_rgb = self.c_accent2
        self.score = float(self.bankroll + self._total_wager())
        self.sfx.play("select")
        return True

    def _clear_or_rebet(self):
        if self.bets:
            refund = self._total_wager()
            self.bankroll += refund
            self.bets.clear()
            self.banner = f"CLEARED ALL BETS (+{refund} CR REFUNDED)"
            self.banner_rgb = self.c_accent2
            self._log(f"Cleared table bets (+{refund} CR)", self.c_muted)
            self.sfx.play("deflect")
        elif self.last_bets:
            self._ensure_bankroll()
            need = sum(self.last_bets.values())
            if self.bankroll >= need:
                self.bankroll -= need
                self.bets = dict(self.last_bets)
                self.banner = f"REBET {need} CR ({len(self.bets)} ZONES) · [Space] SPIN"
                self.banner_rgb = self.c_gold
                self._log(f"Rebet {need} CR across {len(self.bets)} zones", self.c_accent)
                self.sfx.play("select")
            else:
                self.banner = f"NEED {need} CR TO REBET (BANK {self.bankroll})"
                self.banner_rgb = self.c_warn
                self.sfx.play("deflect")
        else:
            self.banner = "NO BETS TO CLEAR · [Enter] PLACE CHIP ON CURSOR"
            self.banner_rgb = self.c_muted
            self.sfx.play("select")

    def _start_spin(self):
        if self.state == "SPINNING":
            # Pressing Space while spinning fast-resolves immediately!
            self.spin_t = self.spin_dur
            self._resolve_spin()
            return

        if not self.bets:
            # Zero-friction convenience: place 1 chip on hovered cell and spin!
            if not self._place_chip_on_cursor():
                return

        self.last_bets = dict(self.bets)
        self.target_idx = self._pf_pocket_index()
        cur_mod = self.wheel_pos % 37.0
        delta_to_target = (self.target_idx - cur_mod) % 37.0
        revs = random.choice((2, 3))
        self.spin_start_pos = self.wheel_pos
        self.spin_end_pos = self.wheel_pos + revs * 37.0 + delta_to_target
        self.spin_t = 0.0
        self.spin_dur = 2.25
        self.last_tick_slot = int(math.floor(self.wheel_pos))
        # Ball starts on outer track and spins counter-clockwise into the top target pocket (-pi/2)
        self.ball_start_angle = -math.pi * 0.5 + random.uniform(0.0, math.tau)
        self.ball_angle = self.ball_start_angle
        self.ball_rad_norm = 0.86
        self.state = "SPINNING"
        self.banner = f"NO MORE BETS! SPINNING... WAGER {self._total_wager()} CR · [Space] QUICK STOP"
        self.banner_rgb = self.c_gold
        self.sfx.play("jump")

    def _resolve_spin(self):
        self.wheel_pos = float(self.target_idx)
        self.ball_angle = -math.pi * 0.5
        self.ball_rad_norm = 0.75
        pocket = WHEEL[self.target_idx]
        self.won_num = pocket
        self.spins_done += 1
        self.history.insert(0, pocket)
        if len(self.history) > 20:
            self.history.pop()
        self.hit_counts[pocket] = self.hit_counts.get(pocket, 0) + 1

        total_wager = self._total_wager()
        total_ret = 0
        lp_ret = 0
        win_tags = []
        for bid, w_amt in self.bets.items():
            ret, is_lp = _bet_return(bid, w_amt, pocket)
            total_ret += ret
            if is_lp:
                lp_ret += ret
            elif ret > 0:
                short = bid[1:] if bid.startswith("N") else bid
                win_tags.append(short)

        self.bets.clear()
        self.bankroll += total_ret
        self.best = max(self.best, int(self.bankroll))
        self.score = float(self.bankroll)
        net = total_ret - total_wager
        cname = _pocket_color_name(pocket)

        if lp_ret > 0 and total_ret == lp_ret:
            self.banner = f"★ ZERO [0 GRN]! LA PARTAGE RETURNED +{lp_ret} CR (50% BACK) ★"
            self.banner_rgb = self.c_accent2
            self.border_flash = 0.30
            self.border_flash_col = 51
            self._flash_delta(net)
            self._log(f"#{self.spins_done} [0 GRN] LA PARTAGE +{lp_ret} (net {net})", self.c_accent2)
            self._sparks_rim(14, self.c_accent2, self.c_good)
            self.sfx.play("deflect")
        elif net > 0:
            big = total_ret >= total_wager * 4
            tags_s = "+".join(win_tags[:3])
            self.banner = f"★ HIT [{pocket} {cname}] ({tags_s})! NET +{net} CR (RET {total_ret}) ★"
            self.banner_rgb = self.c_gold if big else self.c_good
            self.border_flash = 0.42 if big else 0.25
            self.border_flash_col = 220 if big else 82
            self.shake_t = 0.20 if big else 0.08
            self.shake_mag = 1.2 if big else 0.5
            self._flash_delta(net)
            self._log(f"#{self.spins_done} [{pocket:2d} {cname}] {tags_s} +{net} CR", self.c_gold if big else self.c_good)
            self._sparks_rim(24 if big else 14, self.c_gold, self.c_good)
            self.sfx.play("win" if big else "coin")
        elif total_ret > 0:
            self.banner = f"LANDED [{pocket} {cname}] · RET {total_ret} / BET {total_wager} (NET {net} CR)"
            self.banner_rgb = self.c_warn
            self._flash_delta(net)
            self._log(f"#{self.spins_done} [{pocket:2d} {cname}] partial {net} CR", self.c_warn)
            self.sfx.play("deflect")
        else:
            self.banner = f"LANDED [{pocket} {cname}] · -{total_wager} CR · [c] REBET · [Enter] BET"
            self.banner_rgb = self.c_bad
            self.border_flash = 0.18
            self.border_flash_col = 196
            self.crash_timer = 0.22
            self._flash_delta(-total_wager)
            self._log(f"#{self.spins_done} [{pocket:2d} {cname}] -{total_wager} CR", self.c_bad)
            self.sfx.play("crash")

        self.state = "SETTLED"

    def _reset_session(self):
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.rebuy_count = 0
        self.bets.clear()
        self.last_bets.clear()
        self.history.clear()
        self.hit_counts = {n: 0 for n in range(37)}
        self.spins_done = 0
        self.won_num = None
        self.state = "READY"
        self.delta_val = 0
        self.delta_t = 0.0
        self.particles.clear()
        self.log_lines.clear()
        self.banner = "FRESH MONTE CARLO TABLE · [Enter] BET · [Space] SPIN"
        self.banner_rgb = self.c_gold
        self._log(f"Fresh wheel · PF#{self.commit_short} · 1000 CR", self.c_gold)

    def _move_cursor(self, dr, dc):
        if dr != 0:
            old_row_len = len(FELT_ROWS[self.cur_row])
            frac = self.cur_col / float(max(1, old_row_len - 1)) if old_row_len > 1 else 0.0
            self.cur_row = (self.cur_row + dr) % len(FELT_ROWS)
            new_row_len = len(FELT_ROWS[self.cur_row])
            if old_row_len == new_row_len:
                self.cur_col = min(self.cur_col, new_row_len - 1)
            else:
                self.cur_col = int(round(frac * (new_row_len - 1)))
        if dc != 0:
            row_len = len(FELT_ROWS[self.cur_row])
            self.cur_col = (self.cur_col + dc) % row_len
        bid = self._cur_bet_id()
        lbl, pay, he = _bet_info(bid)
        staked = self.bets.get(bid, 0)
        stk_s = f" · STAKED {staked}" if staked else ""
        self.banner = f"CURSOR: {lbl} ({pay}, HE {he}){stk_s} · [Enter] +CHIP"
        self.banner_rgb = self.c_accent2
        self.sfx.play("select")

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
            self._start_spin()
            return

        if self.state == "SPINNING":
            if action in ("slow", "enter", "action"):
                self.spin_t = self.spin_dur
                self._resolve_spin()
            return

        if action in ("1", "2", "3", "4", "5"):
            self.size_idx = int(action) - 1
            self.banner = f"CHIP DENOMINATION: {BET_SIZES[self.size_idx]} CR · [Enter] STACK ON CURSOR"
            self.banner_rgb = self.c_gold
            self.sfx.play("select")
        elif action == "left":
            self._move_cursor(0, -1)
        elif action == "right":
            self._move_cursor(0, 1)
        elif action in ("up", "jump"):
            self._move_cursor(-1, 0)
        elif action == "down":
            self._move_cursor(1, 0)
        elif action in ("enter", "action"):
            self._place_chip_on_cursor()
        elif action == "slow":
            self._clear_or_rebet()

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

        if self.state == "SPINNING":
            self.spin_t += dt
            u = min(1.0, self.spin_t / max(0.01, self.spin_dur))
            ease = 1.0 - (1.0 - u) ** 3
            bounce = math.sin(u * 24.0) * ((1.0 - u) ** 2.4) * 0.85
            self.wheel_pos = self.spin_start_pos + (self.spin_end_pos - self.spin_start_pos) * ease + bounce

            # Orbiting ivory ball spins counter-clockwise, then spirals into top pocket (-pi/2)
            # Align final ball angle smoothly to -pi/2!
            target_ang = -math.pi * 0.5
            # Total CCW revolutions (~4.5 turns) ending cleanly at -pi/2
            total_ccw = -4.0 * math.tau - ((self.ball_start_angle - target_ang) % math.tau)
            ball_ease = 1.0 - (1.0 - u) ** 2.35
            self.ball_angle = self.ball_start_angle + total_ccw * ball_ease
            if u < 0.55:
                self.ball_rad_norm = 0.86
            else:
                su = (u - 0.55) / 0.45
                hop = abs(math.sin(su * math.pi * 4.0)) * (1.0 - su) * 0.07
                self.ball_rad_norm = 0.86 - 0.11 * (su ** 1.4) + hop

            cur_slot = int(math.floor(self.wheel_pos + 0.5))
            if cur_slot != self.last_tick_slot:
                self.last_tick_slot = cur_slot
                if u > 0.35:
                    self.sfx.play("select")
            if u >= 1.0:
                self._resolve_spin()

    def render(self, use_color):
        w, h = self.w, self.h
        geom = self._wheel_geom
        wide = geom["wide"]
        stage_w = geom["stage_w"]
        hud_w = geom["hud_w"]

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 5.0)
        cur_bid = self._cur_bet_id()
        won = self.won_num if self.state == "SETTLED" else None

        # --- TOP HEADER BAR (Row 0) ---
        if w >= 100:
            lh = f" ◈ MONTE CARLO SALON · EUROPEAN SINGLE-ZERO · LA PARTAGE (HE 1.35%) · PF#{self.commit_short} "
            rh = f" BANK {self.bankroll} CR · BET {self._total_wager()} CR · PEAK {self.best} CR · [?] "
        else:
            lh = f" ◈ MONTE CARLO · PF#{self.commit_short} "
            rh = f" BANK {self.bankroll} · BET {self._total_wager()} · [?] "
        put_str(0, 1, lh, self.c_gold, self.c_panel, max_x=w - 2)
        put_str(0, max(len(lh) + 1, w - len(rh) - 1), rh, self.c_accent, self.c_panel)

        # --- 1. HUGE CIRCULAR ANIMATED SPINNING ROULETTE WHEEL ---
        w_cx, w_cy = geom["cx"], geom["cy"]
        rad_x, rad_y = geom["rad_x"], geom["rad_y"]
        wpos = self.wheel_pos
        top_slot_idx = int(round(wpos)) % 37

        # Paint the 37 spinning red/black/green pockets (only ~500-1100 precomputed cells!)
        for pr, pc, sec_off in geom["pocket_cells"]:
            idx = int(math.floor(sec_off + wpos)) % 37
            pnum = WHEEL[idx]
            hi = (won == pnum and self.state == "SETTLED") or (idx == top_slot_idx and self.state == "SPINNING")
            pbg = _pocket_bg(pnum, highlight=hi)
            if won == pnum and self.state == "SETTLED":
                pbg = _lerp_rgb(pbg, self.c_gold, 0.30 + 0.22 * pulse)
            # Subtle brass pocket fret lines on sector boundaries
            frac = (sec_off + wpos) % 1.0
            if frac < 0.14:
                chars[pr][pc] = "·"
                fgs[pr][pc] = self.c_brass
            else:
                chars[pr][pc] = " "
                fgs[pr][pc] = self.c_text
            bgs[pr][pc] = pbg

        # Draw crisp rotating pocket numbers around the ring
        for lr, lc, sec_off in geom["label_slots"]:
            idx = int(math.floor(sec_off + wpos)) % 37
            pnum = WHEEL[idx]
            hi = (won == pnum and self.state == "SETTLED")
            pbg = _pocket_bg(pnum, highlight=hi)
            tok = f"{pnum:2d}"
            lfg = self.c_gold if hi else (246, 244, 236)
            put_str(lr, lc - 1, tok, lfg, pbg, max_x=stage_w - 2)

        # Rotating central brass turret spokes
        turret_ang = (wpos / 37.0) * math.tau
        cos_t, sin_t = math.cos(turret_ang), math.sin(turret_ang)
        for hr, hc, dx, dy in geom["hub_cells"]:
            # Rotate (dx, dy) into turret frame to draw 4 brass cross-arms
            rx = dx * cos_t + dy * sin_t
            ry = -dx * sin_t + dy * cos_t
            d_c = math.hypot(dx, dy)
            if d_c < 0.14:
                chars[hr][hc] = "◉"
                fgs[hr][hc] = self.c_gold
            elif abs(rx) < 0.055 or abs(ry) < 0.055:
                chars[hr][hc] = "═" if abs(dy) < abs(dx) else "║"
                fgs[hr][hc] = self.c_brass
            else:
                chars[hr][hc] = " "

        # Central Hub Outcome Badge (clearly readable, never overwritten by sparks!)
        cur_top_num = WHEEL[top_slot_idx]
        disp_num = won if won is not None else cur_top_num
        dc_name = _pocket_color_name(disp_num)
        hub_bg = _pocket_bg(disp_num, highlight=(won is not None))
        if rad_y >= 10:
            badge = f" {disp_num:2d} {dc_name} "
            put_str(w_cy, w_cx - len(badge) // 2, badge, (255, 250, 224), hub_bg)
            if rad_y >= 13:
                put_str(w_cy - 1, w_cx - 4, "╭───────╮", self.c_gold, self.c_wood_dark)
                put_str(w_cy + 1, w_cx - 4, "╰───────╯", self.c_gold, self.c_wood_dark)
        else:
            badge = f"{disp_num:2d}"
            put_str(w_cy, w_cx - 1, badge, (255, 250, 224), hub_bg)

        # Top golden pointer arrow above the winning pocket
        ptr_r = max(2, w_cy - rad_y - 1)
        put(ptr_r, w_cx, "▼", self.c_gold, self.c_felt)

        # Orbiting Ivory Ball!
        br = int(round(w_cy + math.sin(self.ball_angle) * rad_y * self.ball_rad_norm))
        bc = int(round(w_cx + math.cos(self.ball_angle) * rad_x * self.ball_rad_norm))
        if 2 <= br < h - 2 and 2 <= bc < stage_w - 2:
            put(br, bc, "◉", (255, 255, 248), bgs[br][bc])
            # Trailing motion glints while spinning fast
            if self.state == "SPINNING":
                ta = self.ball_angle + 0.14
                tr = int(round(w_cy + math.sin(ta) * rad_y * self.ball_rad_norm))
                tc = int(round(w_cx + math.cos(ta) * rad_x * self.ball_rad_norm))
                if 2 <= tr < h - 2 and 2 <= tc < stage_w - 2 and (tr != br or tc != bc):
                    put(tr, tc, "·", (230, 232, 222), bgs[tr][tc])

        # Wheel Pedestal / Chip Denomination Rack below wheel (wide mode)
        if wide and w_cy + rad_y + 2 < h - 3:
            ped_r = min(h - 5, w_cy + rad_y + 2)
            ped_s = f"◆ LAST: [{won:2d} {_pocket_color_name(won)}] ◆" if won is not None else "◆ PLACE CHIPS & SPIN ◆"
            put_str(ped_r, max(3, w_cx - len(ped_s) // 2), ped_s,
                    self.c_gold if won is not None else self.c_muted, max_x=geom["felt_c0"] - 1)

        # --- 2. INTERACTIVE EUROPEAN FELT BETTING GRID ---
        fc0 = geom["felt_c0"]
        avail_fw = max(24, stage_w - fc0 - 3)
        # Cell width: 4 chars per number on wide (`│36 ` -> 56 cols total with 0 + 12 + 2:1),
        # or 3 chars per number on compact 80x20 (`36 ` -> 46 cols total)
        wide_felt = avail_fw >= 57
        cw = 4 if wide_felt else 3
        z_w = 4 if wide_felt else 3
        col_w = 4 if wide_felt else 3
        felt_tot_w = z_w + 12 * cw + col_w + 1
        fc = fc0 + max(0, (avail_fw - felt_tot_w) // 2)

        # Center felt vertically in stage
        felt_h_total = 17 if (wide and h >= 30) else 12
        fr0 = max(3, (h - felt_h_total) // 2 - 1)
        if fr0 + felt_h_total > h - 3:
            fr0 = max(2, h - 3 - felt_h_total)

        # Title above felt
        f_title = "EUROPEAN BETTING FELT · [←→↑↓] CURSOR · [Enter] +CHIP" if wide_felt else "BETTING FELT [←→↑↓] [Enter]"
        put_str(max(2, fr0 - 1), fc + max(0, (felt_tot_w - len(f_title)) // 2),
                f_title[:avail_fw], self.c_gold, max_x=stage_w - 2)

        # Top border of 0 + 3x12 + 2:1 grid
        put_str(fr0, fc, "┌" + "─" * (z_w - 1) + ("┬" + "─" * (cw - 1)) * 12 + "┬" + "─" * (col_w - 1) + "┐",
                self.c_border, self.c_felt, max_x=stage_w - 2)

        row_step = 2 if (wide and h >= 30) else 1
        for ri, base_num in enumerate((3, 2, 1)):
            rr = fr0 + 1 + ri * row_step
            # Emerald Zero (spans rows 0..2 visually)
            z_id = "N0"
            z_sel = (self.cur_row in (0, 1, 2) and self.cur_col == 0)
            z_bet = self.bets.get(z_id, 0)
            z_cov = _bet_covers(cur_bid, 0)
            z_hit = (won == 0)
            z_bg = _pocket_bg(0, highlight=(z_hit or z_sel or z_bet > 0 or z_cov))
            if z_sel:
                z_bg = self.c_gold
            elif z_hit:
                z_bg = _lerp_rgb(z_bg, self.c_gold, 0.40 + 0.25 * pulse)
            z_fg = (18, 16, 12) if z_sel else (self.c_gold if z_bet > 0 else (250, 250, 240))
            z_txt = (" 0 " if wide_felt else "0 ") if ri == 1 else (("●0 " if z_bet else "   ")[: z_w - 1] if ri == 0 else ("   "[: z_w - 1]))
            put(rr, fc, "│", self.c_gold if z_sel else self.c_border, self.c_felt)
            put_str(rr, fc + 1, z_txt.ljust(z_w - 1)[: z_w - 1], z_fg, z_bg, max_x=stage_w - 2)

            # 12 columns of Straight Numbers
            for ci in range(12):
                num = base_num + ci * 3
                nid = f"N{num}"
                cc = fc + z_w + ci * cw
                is_sel = (self.cur_row == ri and self.cur_col == ci + 1)
                has_bet = self.bets.get(nid, 0) > 0
                is_cov = _bet_covers(cur_bid, num)
                is_hit = (won == num)
                nbg = _pocket_bg(num, highlight=(is_hit or is_sel or has_bet or is_cov))
                if is_sel:
                    nbg = self.c_gold
                elif is_hit:
                    nbg = _lerp_rgb(nbg, self.c_gold, 0.45 + 0.25 * pulse)
                elif has_bet:
                    nbg = _lerp_rgb(nbg, self.c_accent2, 0.32)
                elif is_cov:
                    nbg = _lerp_rgb(nbg, self.c_gold, 0.20)
                nfg = (18, 16, 12) if is_sel else (self.c_gold if (is_hit or has_bet) else (240, 240, 236))
                put(rr, cc, "│", self.c_gold if is_sel else self.c_border, self.c_felt)
                if wide_felt:
                    mark = "★" if is_hit else ("●" if has_bet else ("·" if is_cov else " "))
                    tok = f"{mark}{num:2d}"
                else:
                    tok = f"{num:2d}"
                put_str(rr, cc + 1, tok[: cw - 1], nfg, nbg, max_x=stage_w - 2)

            # Right 2:1 Column Bet cell
            col_id = (f"COL{3 - ri}")
            cc_col = fc + z_w + 12 * cw
            c_sel = (self.cur_row == ri and self.cur_col == 13)
            c_bet = self.bets.get(col_id, 0) > 0
            c_hit = (won is not None and _bet_covers(col_id, won))
            cbg = self.c_gold if c_sel else (_lerp_rgb(self.c_felt, self.c_good, 0.45) if c_hit else (self.c_panel if c_bet else self.c_felt))
            cfg = (18, 16, 12) if c_sel else (self.c_gold if c_bet else self.c_text)
            put(rr, cc_col, "│", self.c_gold if c_sel else self.c_border, self.c_felt)
            ctok = ("●21" if c_bet else "2:1") if wide_felt else ("●2" if c_bet else "21")
            put_str(rr, cc_col + 1, ctok[: col_w - 1], cfg, cbg, max_x=stage_w - 2)
            put(rr, cc_col + col_w, "│", self.c_border, self.c_felt)

            if row_step == 2 and ri < 2:
                sep_r = rr + 1
                put_str(sep_r, fc, "│" + " " * (z_w - 1) + ("┼" + "─" * (cw - 1)) * 12 + "┼" + "─" * (col_w - 1) + "┤",
                        self.c_border, self.c_felt, max_x=stage_w - 2)

        bot_num_r = fr0 + 1 + 2 * row_step + 1
        put_str(bot_num_r, fc, "└" + "─" * (z_w - 1) + ("┴" + "─" * (cw - 1)) * 12 + "┴" + "─" * (col_w - 1) + "┘",
                self.c_border, self.c_felt, max_x=stage_w - 2)

        # Helper to render segmented outside-bet bars (Dozens, Even Money, Racetrack Call-Bets)
        def draw_outside_row(rr, row_idx, items, labels):
            if rr >= h - 3:
                return
            n_it = len(items)
            inner_len = felt_tot_w - 2
            seg_w = inner_len // n_it
            x = fc + 1
            put(rr, fc, "│", self.c_border, self.c_felt)
            for idx_i, (bid, lbl) in enumerate(zip(items, labels)):
                sw = (fc + felt_tot_w - 1 - x) if idx_i == n_it - 1 else seg_w
                sel = (self.cur_row == row_idx and self.cur_col == idx_i)
                amt = self.bets.get(bid, 0)
                hit = (won is not None and _bet_covers(bid, won))
                if sel:
                    bg = self.c_gold
                    fg = (18, 16, 12)
                elif hit:
                    bg = _lerp_rgb(self.c_felt, self.c_good, 0.45)
                    fg = (255, 250, 224)
                elif bid == "RED":
                    bg = (146, 26, 38)
                    fg = (252, 246, 240)
                elif bid == "BLACK":
                    bg = (26, 28, 42)
                    fg = (242, 242, 246)
                elif amt > 0:
                    bg = _lerp_rgb(self.c_felt, self.c_accent2, 0.35)
                    fg = self.c_gold
                else:
                    bg = self.c_panel
                    fg = self.c_text
                tok = f"●{lbl}:{amt}" if (amt > 0 and sw >= len(lbl) + 5) else (f"●{lbl}" if amt > 0 else lbl)
                if sel and sw >= len(tok) + 2:
                    tok = f"▶{tok}◀"
                put_str(rr, x, tok[:sw].center(sw), fg, bg, max_x=stage_w - 2)
                x += sw
                if idx_i < n_it - 1:
                    put(rr, x - 1, "│", self.c_border, self.c_felt)
            put(rr, fc + felt_tot_w - 1, "│", self.c_border, self.c_felt)

        # Row 3: Dozens (1ST 12 | 2ND 12 | 3RD 12)
        r_doz = bot_num_r + 1
        draw_outside_row(r_doz, 3, FELT_ROW3, ("1ST 12 (2:1)", "2ND 12 (2:1)", "3RD 12 (2:1)") if wide_felt else ("1ST12", "2ND12", "3RD12"))
        # Row 4: Even Money (1-18 | EVEN | RED | BLK | ODD | 19-36)
        if wide and h >= 32:
            put_str(r_doz + 1, fc, "├" + "─" * (felt_tot_w - 2) + "┤", self.c_border, self.c_felt, max_x=stage_w - 2)
            r_evn = r_doz + 2
        else:
            r_evn = r_doz + 1
        draw_outside_row(r_evn, 4, FELT_ROW4, ("1-18", "EVEN", "RED", "BLK", "ODD", "19-36"))
        # Row 5: French Racetrack Call-Bets
        if wide and h >= 32:
            put_str(r_evn + 1, fc, "├" + "─" * (felt_tot_w - 2) + "┤", self.c_border, self.c_felt, max_x=stage_w - 2)
            r_trk = r_evn + 2
        else:
            r_trk = r_evn + 1
        draw_outside_row(r_trk, 5, FELT_ROW5,
                         ("VOISINS 17#", "TIERS 12#", "ORPHELINS 8#") if wide_felt else ("VOIS 17", "TIERS12", "ORPH 8"))
        if r_trk + 1 < h - 3:
            put_str(r_trk + 1, fc, "╰" + "─" * (felt_tot_w - 2) + "╯", self.c_border, self.c_felt, max_x=stage_w - 2)

        # Chip Denomination Rack below felt
        chip_r = r_trk + 3 if (wide and h >= 32) else r_trk + 2
        if chip_r < h - 3:
            c_parts = []
            for ci, sz in enumerate(BET_SIZES):
                sel = (ci == self.size_idx)
                c_parts.append((f"[{ci+1}:{sz}]" if sel else f" {ci+1}:{sz} ", sel))
            tot_cl = 6 + sum(len(t) for t, _ in c_parts) + len(c_parts) - 1
            cx = fc + max(0, (felt_tot_w - tot_cl) // 2)
            put_str(chip_r, cx, "CHIPS:", self.c_muted, max_x=stage_w - 2)
            cx += 6
            for tok, sel in c_parts:
                put_str(chip_r, cx, tok, (18, 16, 12) if sel else self.c_text,
                        self.c_gold if sel else self.c_panel, max_x=stage_w - 2)
                cx += len(tok) + 1

        # Action / Outcome Banner inside bottom of Main Stage (row h - 3)
        btxt = f" {self.banner} "[: max(10, stage_w - 6)]
        put_str(h - 3, max(3, stage_w // 2 - len(btxt) // 2), btxt, self.banner_rgb, self.c_felt, max_x=stage_w - 2)

        # --- 3. RIGHT COMMAND HUD & PERSISTENT EVENT LOG (wide mode) ---
        if wide and hud_w >= 26:
            hx = stage_w + 2
            hw = hud_w - 4
            put_str(2, hx, "★ MONTE CARLO SALON ★"[:hw], self.c_gold, self.c_bg2)
            put_str(3, hx, f"PF#{self.commit_short} · NONCE #{self.nonce}"[:hw], self.c_muted, self.c_bg2)
            put_str(4, hx, "─" * hw, self.c_border, self.c_bg2)

            put_str(5, hx, "BANKROLL", self.c_muted, self.c_bg2)
            b_s = f"{self.bankroll} CR"
            put_str(6, hx, b_s, self.c_gold, self.c_bg2)
            if self.delta_t > 0.0 and self.delta_val != 0:
                sgn = "+" if self.delta_val > 0 else ""
                ds = f" {sgn}{self.delta_val}"
                put_str(6, hx + len(b_s) + 1, ds[: max(0, hw - len(b_s) - 1)],
                        self.c_good if self.delta_val > 0 else self.c_bad, self.c_bg2)

            put_str(8, hx, f"PEAK  : {self.best} CR"[:hw], self.c_text, self.c_bg2)
            put_str(9, hx, f"STAKED: {self._total_wager()} CR ({len(self.bets)} zones)"[:hw], self.c_accent2, self.c_bg2)
            lbl_c, pay_c, he_c = _bet_info(cur_bid)
            put_str(10, hx, f"HOVER : {lbl_c}"[:hw], self.c_accent, self.c_bg2)
            put_str(11, hx, f"PAYOUT: {pay_c} · HE {he_c}"[:hw], self.c_muted, self.c_bg2)

            # Hot / Cold & Exact RED / BLK / GRN Strip
            put_str(13, hx, "─" * hw, self.c_border, self.c_bg2)
            put_str(14, hx, "HISTORY · HOT & COLD", self.c_gold, self.c_bg2)

            # Colored recent pocket chips strip (2 rows of chips)
            if self.history:
                cx = hx
                row_c_i = 15
                for hn in self.history[:16]:
                    tok = f"{hn:2d}"
                    if cx + 3 > hx + hw:
                        row_c_i += 1
                        cx = hx
                        if row_c_i > 16:
                            break
                    put_str(row_c_i, cx, tok, (250, 250, 245), _pocket_bg(hn, highlight=False))
                    cx += 3
                # Accurate RED / BLK / GRN split!
                tot_h = len(self.history)
                red_c = sum(1 for n in self.history if n in RED_NUMS)
                grn_c = sum(1 for n in self.history if n == 0)
                blk_c = tot_h - red_c - grn_c
                rp = int(round(100.0 * red_c / tot_h))
                bp = int(round(100.0 * blk_c / tot_h))
                gp = max(0, 100 - rp - bp)
                put_str(17, hx, f"RED {rp:2d}% · BLK {bp:2d}% · 0:{gp:2d}%"[:hw], self.c_text, self.c_bg2)
                ranked = sorted(range(37), key=lambda n: (-self.hit_counts[n], n))
                hot = [n for n in ranked if self.hit_counts[n] > 0][:4]
                cold = [n for n in reversed(ranked) if self.hit_counts[n] == 0][:4]
                put_str(18, hx, ("HOT : " + " ".join(f"{n:2d}" for n in hot))[:hw], self.c_warn, self.c_bg2)
                put_str(19, hx, ("COLD: " + " ".join(f"{n:2d}" for n in cold))[:hw], self.c_accent2, self.c_bg2)
            else:
                put_str(15, hx, "(No spins yet — fresh wheel)"[:hw], self.c_muted, self.c_bg2)
                put_str(17, hx, "RED  --% · BLK  --% · 0: --%"[:hw], self.c_muted, self.c_bg2)
                put_str(18, hx, "HOT : --"[:hw], self.c_muted, self.c_bg2)
                put_str(19, hx, "COLD: --"[:hw], self.c_muted, self.c_bg2)

            # Persistent Event Log
            log_r = 21
            if log_r + 3 < h - 2:
                put_str(log_r, hx, "─" * hw, self.c_border, self.c_bg2)
                put_str(log_r + 1, hx, "SALON EVENT LOG", self.c_accent2, self.c_bg2)
                avail_log = max(1, (h - 2) - (log_r + 2))
                for li, (ltxt, lcol) in enumerate(self.log_lines[-avail_log:]):
                    put_str(log_r + 2 + li, hx, ("▸ " + ltxt)[:hw], lcol, self.c_bg2)

        # --- SAFE CELEBRATION PARTICLES (only on empty background cells, never overwriting numbers!) ---
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr, pc = int(round(py)), int(round(px))
            if 2 <= pr < h - 3 and 2 <= pc < stage_w - 2 and chars[pr][pc] == " ":
                put(pr, pc, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # --- BOTTOM CONTROLS BAR (Row h - 1) ---
        c_act = "Clear" if self.bets else ("Rebet" if self.last_bets else "Clear")
        ctrl = f" [←→↑↓] Сукно · [Enter] +{BET_SIZES[self.size_idx]} CR · [Space] Спин/Стоп · [1-5] Фишки · [c] {c_act} · [r] Рестарт · [?] "
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], self.c_text, self.c_panel)

        # --- HELP & LEGEND OVERLAY ([?]) ---
        if self.show_help:
            mw = min(w - 6, 74)
            mh = min(h - 4, 18)
            mr = max(1, (h - mh) // 2)
            mc = max(2, (w - mw) // 2)
            draw_box(mr, mc, mw, mh, "★ MONTE CARLO EUROPEAN ROULETTE — RULES & KEYS [?] ★", self.c_gold, self.c_panel)
            help_rows = (
                ("PAYOUTS & HOUSE EDGE (Single-Zero 37-Pocket Wheel):", self.c_gold),
                ("  Straight (0..36)  : 35:1 (HE 2.70%)  | Dozens & 2:1 Cols : 2:1", self.c_text),
                ("  Even Money (Red/Blk/Odd/Even/1-18/19-36): 1:1 + LA PARTAGE!", self.c_good),
                ("  LA PARTAGE: If 0 lands, 50% of Even-Money bets are RETURNED (1.35% HE)!", self.c_accent2),
                ("  French Call-Bets: VOISINS (17#), TIERS (12# 2:1), ORPHELINS (8#).", self.c_text),
                ("  PROVABLY FAIR: Unbiased HMAC-SHA256 rejection sampling (PF# shown in HUD).", self.c_muted),
                ("CONTROLS:", self.c_gold),
                ("  [←→↑↓ / WASD] Move cursor across 0, 1..36, 2:1, Dozens, Even & Racetrack", self.c_text),
                ("  [Enter / f]   Stack chip on hovered zone (multi-betting supported!)", self.c_text),
                ("  [Space]       Spin wheel (press again while spinning for Quick Stop!)", self.c_text),
                ("  [1-5]         Chip size: 25 / 50 / 100 / 250 / 500 CR", self.c_text),
                ("  [c / x]       Clear staged bets (or Rebet previous spin if empty)", self.c_text),
                ("  [r] Restart   |  [? / Space / Esc] Close this guide", self.c_good),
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
