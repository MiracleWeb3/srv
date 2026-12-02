import math
import random
import time

_SENTINEL = object()

# Unified combat constants (identical in Monte Carlo Bookmaker & live bout!)
_CHILL_DUR = 1.35
_CHILL_SLOW = 1.30
_RAGE_THRESH = 0.45
_RAGE_MULT = 1.35
_CRIT_MULT = 1.75
_BLOCK_MULT = 0.35
_MIN_DMG = 2
_VIG = 0.96

_DEFAULT_THEME = {
    "key": "colosseum",
    "name": "CYBER-COLOSSEUM",
    "bg": (11, 10, 16),
    "bg2": (20, 17, 28),
    "panel": (24, 21, 34),
    "border": (110, 86, 62),
    "text": (244, 238, 228),
    "muted": (146, 138, 152),
    "accent": (248, 188, 72),
    "accent2": (96, 224, 250),
    "good": (98, 238, 154),
    "warn": (252, 198, 76),
    "bad": (248, 78, 102),
    "gold": (255, 222, 102),
}

# 8 Distinct Underground Cyber-Colosseum Gladiators (left & right facing 9-row & 5-row art)
_GLADIATORS = (
    {
        "name": "BERSERK",
        "trait": "RAGE",
        "desc": "+35% DMG below 45% HP",
        "rgb": (255, 94, 76),
        "hp": 112,
        "atk": (14, 22),
        "cd": 0.76,
        "crit": 0.22,
        "block": 0.08,
        "style": "rage",
        "ranged": False,
        "med_l": (" ╲▄◉▄╱   ", "╱▟███▙╲  ", "═╬█████╬▶", "  ▐█▀█▌  ", "  ╱   ╲  "),
        "med_r": ("   ╲▄◉▄╱ ", "  ╱▟███▙╲", "◀╬█████╬═", "  ▐█▀█▌  ", "  ╱   ╲  "),
        "big_l": (
            "   ╲▄◉▄╱     ",
            "  ╭▟███▙╮ ◢◣ ",
            " ╱▓█████▓╲██▌",
            "═╬███████╬██▌",
            " ╲▓█████▓╱◥◤ ",
            "   ▐█▀█▌  ║  ",
            "  ▟█▌ ▐█▙ ║  ",
            "  █▌   ▐█    ",
            " ▀▀     ▀▀   ",
        ),
        "big_r": (
            "     ╲▄◉▄╱   ",
            " ◢◣ ╭▟███▙╮  ",
            "▐██╱▓█████▓╲ ",
            "▐██╬███████╬═",
            " ◥◤╲▓█████▓╱ ",
            "  ║  ▐█▀█▌   ",
            "  ║ ▟█▌ ▐█▙  ",
            "    █▌   ▐█  ",
            "   ▀▀     ▀▀ ",
        ),
    },
    {
        "name": "CRYOMANCER",
        "trait": "FROST",
        "desc": "Chills foe (-30% ATK speed)",
        "rgb": (86, 236, 255),
        "hp": 106,
        "atk": (13, 21),
        "cd": 0.74,
        "crit": 0.24,
        "block": 0.14,
        "style": "frost",
        "ranged": True,
        "proj": "✦",
        "med_l": ("  ◢✦◣   ", " ▟███▙  ", " ▐███▌═✦", " ▟█║█▙  ", " ╱ ║ ╲  "),
        "med_r": ("   ◢✦◣  ", "  ▟███▙ ", "✦═▐███▌ ", "  ▟█║█▙ ", "  ╱ ║ ╲ "),
        "big_l": (
            "    ◢✦◣      ",
            "   ▟███▙   ✧ ",
            "  ▐█◈◈◈█▌  ║ ",
            "  ▟█████▙══◈ ",
            "  ▐██║██▌  ║ ",
            "  ▟██║██▙  ║ ",
            " ▟█▌ ║ ▐█▙ ║ ",
            " ╱   ║   ╲   ",
            "▀▀   ╩   ▀▀  ",
        ),
        "big_r": (
            "      ◢✦◣    ",
            " ✧   ▟███▙   ",
            " ║  ▐█◈◈◈█▌  ",
            " ◈══▟█████▙  ",
            " ║  ▐██║██▌  ",
            " ║  ▟██║██▙  ",
            " ║ ▟█▌ ║ ▐█▙ ",
            "   ╱   ║   ╲ ",
            "  ▀▀   ╩   ▀▀",
        ),
    },
    {
        "name": "ASSASSIN",
        "trait": "CRIT",
        "desc": "Fastest strikes & 34% Crit",
        "rgb": (208, 118, 255),
        "hp": 102,
        "atk": (12, 18),
        "cd": 0.56,
        "crit": 0.34,
        "block": 0.16,
        "style": "shadow",
        "ranged": True,
        "proj": "»",
        "med_l": ("  ▄◈▄   ", " ╱███╲  ", " ▐███▌─»", " ╱▐█▌╲  ", "╱     ╲ "),
        "med_r": ("   ▄◈▄  ", "  ╱███╲ ", "«─▐███▌ ", "  ╱▐█▌╲ ", " ╱     ╲"),
        "big_l": (
            "    ▄◈▄      ",
            "   ╱███╲     ",
            "  ╱▐█▓█▌╲  ╱ ",
            " ╱ ▐███▌═══» ",
            "   ╱███╲  ╲  ",
            "  ╱ ▐█▌ ╲    ",
            " ╱  █▌▐█ ╲   ",
            "   ╱   ╲     ",
            "  ▀▀   ▀▀    ",
        ),
        "big_r": (
            "      ▄◈▄    ",
            "     ╱███╲   ",
            " ╲  ╱▐█▓█▌╲  ",
            " «═══▐███▌ ╲ ",
            "  ╱  ╱███╲   ",
            "    ╱ ▐█▌ ╲  ",
            "   ╱ █▌▐█  ╲ ",
            "     ╱   ╲   ",
            "    ▀▀   ▀▀  ",
        ),
    },
    {
        "name": "TITAN",
        "trait": "ARMOR",
        "desc": "High HP & 28% Shield Block",
        "rgb": (255, 214, 86),
        "hp": 136,
        "atk": (12, 19),
        "cd": 0.82,
        "crit": 0.16,
        "block": 0.28,
        "style": "armor",
        "ranged": False,
        "med_l": (" ▄███▄  ", "▓█████▓ ", "▓█████║▌", " ██▀██  ", " █▌ ▐█  "),
        "med_r": ("  ▄███▄ ", " ▓█████▓", "▐║█████▓", "  ██▀██ ", "  █▌ ▐█ "),
        "big_l": (
            "   ▄███▄     ",
            "  ▓█████▓ ╔═╗",
            " ▓██◈█◈██▓║▓║",
            " ▓███████▓║▓║",
            " ▓███████▓║▓║",
            "  ███████ ╚═╝",
            "  ███▀███    ",
            "  ██▌ ▐██    ",
            " ▀▀▀   ▀▀▀   ",
        ),
        "big_r": (
            "     ▄███▄   ",
            "╔═╗ ▓█████▓  ",
            "║▓║▓██◈█◈██▓ ",
            "║▓║▓███████▓ ",
            "║▓║▓███████▓ ",
            "╚═╝ ███████  ",
            "    ███▀███  ",
            "    ██▌ ▐██  ",
            "   ▀▀▀   ▀▀▀ ",
        ),
    },
    {
        "name": "VOLT-LANCER",
        "trait": "VOLT",
        "desc": "High-voltage lance crits",
        "rgb": (108, 248, 178),
        "hp": 108,
        "atk": (14, 21),
        "cd": 0.68,
        "crit": 0.26,
        "block": 0.14,
        "style": "volt",
        "ranged": True,
        "proj": "─",
        "med_l": ("  ◢◉◣   ", " ▟███▙  ", "═╬███══▶", "  ▐█▌   ", "  ╱ ╲   "),
        "med_r": ("   ◢◉◣  ", "  ▟███▙ ", "◀══███╬═", "   ▐█▌  ", "   ╱ ╲  "),
        "big_l": (
            "    ◢◉◣      ",
            "   ▟█▀█▙     ",
            "  ▐█████▌    ",
            " ═╬██████═══▶",
            "  ▐█████▌    ",
            "   ▟█▀█▙     ",
            "  ▟█▌ ▐█▙    ",
            "  ╱     ╲    ",
            " ▀▀     ▀▀   ",
        ),
        "big_r": (
            "      ◢◉◣    ",
            "     ▟█▀█▙   ",
            "    ▐█████▌  ",
            "◀═══██████╬═ ",
            "    ▐█████▌  ",
            "     ▟█▀█▙   ",
            "    ▟█▌ ▐█▙  ",
            "    ╱     ╲  ",
            "   ▀▀     ▀▀ ",
        ),
    },
    {
        "name": "CHROME-REAPER",
        "trait": "REAP",
        "desc": "Heavy scythe bursts & lifesteal",
        "rgb": (250, 96, 176),
        "hp": 110,
        "atk": (15, 24),
        "cd": 0.78,
        "crit": 0.25,
        "block": 0.10,
        "style": "reap",
        "ranged": False,
        "med_l": ("  ▄◉▄ ╭╮", " ╱███╲║ ", " ▐███▌║ ", "  ▟█▙ ║ ", "  ╱ ╲   "),
        "med_r": ("╭╮ ▄◉▄  ", " ║╱███╲ ", " ║▐███▌ ", " ║ ▟█▙  ", "   ╱ ╲  "),
        "big_l": (
            "    ▄◉▄  ╭══╗",
            "   ╱███╲ ║ ◤ ",
            "  ▐█◈▓◈█▌║   ",
            "  ▟█████▙╬═  ",
            "  ▐█████▌║   ",
            "   ▟███▙ ║   ",
            "  ▟█▌ ▐█▙║   ",
            "  ╱     ╲    ",
            " ▀▀     ▀▀   ",
        ),
        "big_r": (
            "╔══╮  ▄◉▄    ",
            " ◥ ║ ╱███╲   ",
            "   ║▐█◈▓◈█▌  ",
            "  ═╬▟█████▙  ",
            "   ║▐█████▌  ",
            "   ║ ▟███▙   ",
            "   ║▟█▌ ▐█▙  ",
            "    ╱     ╲  ",
            "   ▀▀     ▀▀ ",
        ),
    },
    {
        "name": "AEGIS-BOT",
        "trait": "GUARD",
        "desc": "32% Deflect barrier & steady dps",
        "rgb": (132, 198, 255),
        "hp": 128,
        "atk": (11, 18),
        "cd": 0.74,
        "crit": 0.15,
        "block": 0.32,
        "style": "armor",
        "ranged": False,
        "med_l": (" ╔═◉═╗  ", " ║███║▌ ", " ║███║▌ ", " ╚█▀█╝  ", "  ▌ ▐   "),
        "med_r": ("  ╔═◉═╗ ", " ▐║███║ ", " ▐║███║ ", "  ╚█▀█╝ ", "   ▌ ▐  "),
        "big_l": (
            "   ╔═◉═╗     ",
            "  ╔╬███╬╗ ╔╗ ",
            "  ║▓███▓║ ║▓▌",
            "  ║█████║═╬▓▌",
            "  ║▓███▓║ ║▓▌",
            "  ╚╬███╬╝ ╚╝ ",
            "   ▐█▀█▌     ",
            "   █▌ ▐█     ",
            "  ▀▀   ▀▀    ",
        ),
        "big_r": (
            "     ╔═◉═╗   ",
            " ╔╗ ╔╬███╬╗  ",
            "▐▓║ ║▓███▓║  ",
            "▐▓╬═║█████║  ",
            "▐▓║ ║▓███▓║  ",
            " ╚╝ ╚╬███╬╝  ",
            "     ▐█▀█▌   ",
            "     █▌ ▐█   ",
            "    ▀▀   ▀▀  ",
        ),
    },
    {
        "name": "PYRO-MONK",
        "trait": "PYRO",
        "desc": "Relentless fireballs & rage",
        "rgb": (255, 162, 64),
        "hp": 108,
        "atk": (14, 22),
        "cd": 0.70,
        "crit": 0.24,
        "block": 0.12,
        "style": "pyro",
        "ranged": True,
        "proj": "◉",
        "med_l": ("  ✦◉✦   ", " ▟███▙  ", " ▐███▌═◉", "  ▐█▌   ", "  ╱ ╲   "),
        "med_r": ("   ✦◉✦  ", "  ▟███▙ ", "◉═▐███▌ ", "   ▐█▌  ", "   ╱ ╲  "),
        "big_l": (
            "    ✦◉✦      ",
            "   ▟███▙     ",
            "  ╱█████╲ ✦  ",
            "  ▐██◈██▌═◉  ",
            "  ╲█████╱ ✧  ",
            "   ▟███▙     ",
            "  ▟█▌ ▐█▙    ",
            "  ╱     ╲    ",
            " ▀▀     ▀▀   ",
        ),
        "big_r": (
            "      ✦◉✦    ",
            "     ▟███▙   ",
            "  ✦ ╱█████╲  ",
            "  ◉═▐██◈██▌  ",
            "  ✧ ╲█████╱  ",
            "     ▟███▙   ",
            "    ▟█▌ ▐█▙  ",
            "    ╱     ╲  ",
            "   ▀▀     ▀▀ ",
        ),
    },
)


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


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


def _add_rgb(base, glow, f):
    return (
        _clamp(base[0] + glow[0] * f),
        _clamp(base[1] + glow[1] * f),
        _clamp(base[2] + glow[2] * f),
    )


def _sim_matchup_prob(f0, f1, runs=120):
    """Exact Monte Carlo matchup simulator synchronized with live bout rules."""
    wins0 = 0
    for _ in range(runs):
        hp0, hp1 = float(f0["max_hp"]), float(f1["max_hp"])
        t0 = f0["cd"] * random.uniform(0.55, 0.95)
        t1 = f1["cd"] * random.uniform(0.55, 0.95)
        ch0, ch1 = 0.0, 0.0
        for _ in range(70):
            if t0 <= t1:
                dt = t0
                t1 -= dt
                ch0 = max(0.0, ch0 - dt)
                ch1 = max(0.0, ch1 - dt)
                t0 = f0["cd"] * random.uniform(0.90, 1.10) * (_CHILL_SLOW if ch0 > 0.0 else 1.0)
                dmg = random.randint(f0["atk"][0], f0["atk"][1])
                if f0["style"] in ("rage", "pyro") and hp0 < f0["max_hp"] * _RAGE_THRESH:
                    dmg = int(dmg * _RAGE_MULT)
                if random.random() < f0["crit"]:
                    dmg = int(dmg * _CRIT_MULT)
                if random.random() < f1["block"]:
                    dmg = max(_MIN_DMG, int(dmg * _BLOCK_MULT))
                if f0["style"] == "frost":
                    ch1 = _CHILL_DUR
                if f0["style"] == "reap":
                    hp0 = min(float(f0["max_hp"]), hp0 + dmg * 0.14)
                hp1 -= max(_MIN_DMG, dmg)
                if hp1 <= 0:
                    wins0 += 1
                    break
            else:
                dt = t1
                t0 -= dt
                ch0 = max(0.0, ch0 - dt)
                ch1 = max(0.0, ch1 - dt)
                t1 = f1["cd"] * random.uniform(0.90, 1.10) * (_CHILL_SLOW if ch1 > 0.0 else 1.0)
                dmg = random.randint(f1["atk"][0], f1["atk"][1])
                if f1["style"] in ("rage", "pyro") and hp1 < f1["max_hp"] * _RAGE_THRESH:
                    dmg = int(dmg * _RAGE_MULT)
                if random.random() < f1["crit"]:
                    dmg = int(dmg * _CRIT_MULT)
                if random.random() < f0["block"]:
                    dmg = max(_MIN_DMG, int(dmg * _BLOCK_MULT))
                if f1["style"] == "frost":
                    ch0 = _CHILL_DUR
                if f1["style"] == "reap":
                    hp1 = min(float(f1["max_hp"]), hp1 + dmg * 0.14)
                hp0 -= max(_MIN_DMG, dmg)
                if hp0 <= 0:
                    break
    return max(0.16, min(0.84, wins0 / float(runs)))


class Game:
    V2_KEYS = True
    TITLE = "CYBER-COLOSSEUM // TTY ARENA"
    CONTROLS = "[←/→] Боец · [1-4/↑↓] Ставка · [Space/Enter] Бой/Хайп · [x] Скор. 1x-4x · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.theme = {k: (_rgb(v) if isinstance(v, (tuple, list)) and len(v) == 3 else v) for k, v in _DEFAULT_THEME.items()}
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._compute_layout()
        self._rebuild_bg()
        self._reset_career(initial=True)

    def _compute_layout(self):
        self.wide = self.w >= 110
        if self.wide:
            self.side_w = max(36, min(52, int(self.w * 0.29)))
            self.ax0 = 1
            self.ax1 = self.w - self.side_w - 2
            self.ay0 = 3
            self.ay1 = self.h - 3
            self.sx0 = self.ax1 + 2
        else:
            self.side_w = 0
            self.ax0 = 1
            self.ax1 = self.w - 2
            self.ay0 = 3
            self.ay1 = self.h - 4
            self.sx0 = self.w
        self.aw = max(36, self.ax1 - self.ax0 + 1)
        self.ah = max(10, self.ay1 - self.ay0 + 1)
        self.use_big = self.ah >= 19 and self.aw >= 58

    def set_theme(self, theme):
        if isinstance(theme, dict):
            merged = dict(_DEFAULT_THEME)
            merged.update(theme)
            self.theme = {
                k: (_rgb(v) if isinstance(v, (tuple, list)) and len(v) == 3 else v)
                for k, v in merged.items()
            }
            self._ansi_cache.clear()
            self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        self._ansi_cache.clear()
        self._rebuild_bg()
        # Clamp pending visual projectiles cleanly without losing bout or bankroll
        self.projectiles = [p for p in self.projectiles if self.ax0 <= p["x"] <= self.ax1]

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        stand_bg = _lerp_rgb(bg, bg2, 0.55)
        floor_bg = _lerp_rgb(bg, bg2, 0.85)
        pillar_fg = _lerp_rgb(bg2, border, 0.65)

        ch_rows = [[" "] * w for _ in range(h)]
        fg_rows = [[None] * w for _ in range(h)]
        bg_rows = [[bg] * w for _ in range(h)]

        # Row 0: HUD; Row 1: Live Odds Ticker; Row h-1: Tug-of-War HP Bar
        for c in range(w):
            bg_rows[0][c] = panel
            bg_rows[1][c] = bg2
            bg_rows[h - 1][c] = panel
        if not self.wide and h - 2 >= 2:
            for c in range(w):
                bg_rows[h - 2][c] = bg2

        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        # Arena interior shading (upper spectator tiers -> lit pit -> steel arena floor)
        stand_rows = 3 if self.ah >= 20 else (2 if self.ah >= 14 else 0)
        floor_r = ay1 - (3 if self.ah >= 16 else 1)
        for r in range(ay0, ay1 + 1):
            if r < ay0 + stand_rows:
                row_bg = stand_bg
            elif r >= floor_r:
                row_bg = floor_bg
            else:
                frac = (r - ay0) / float(max(1, ay1 - ay0))
                row_bg = _lerp_rgb(bg, bg2, 0.14 + 0.25 * frac)
            br = bg_rows[r]
            for c in range(ax0, ax1 + 1):
                br[c] = row_bg

        # Arena outer double border
        top_r = ay0 - 1
        bot_r = ay1 + 1
        l_c = ax0 - 1
        r_c = ax1 + 1
        for c in range(l_c, r_c + 1):
            if 0 <= top_r < h:
                ch_rows[top_r][c] = "╔" if c == l_c else ("╗" if c == r_c else ("╦" if (c - l_c) % 18 == 0 else "═"))
                fg_rows[top_r][c] = border
                bg_rows[top_r][c] = panel
            if 0 <= bot_r < h:
                ch_rows[bot_r][c] = "╚" if c == l_c else ("╝" if c == r_c else ("╩" if (c - l_c) % 18 == 0 else "═"))
                fg_rows[bot_r][c] = border
                bg_rows[bot_r][c] = panel
        for r in range(ay0, ay1 + 1):
            ch_rows[r][l_c] = "╠" if r == floor_r else "║"
            fg_rows[r][l_c] = border
            bg_rows[r][l_c] = panel
            ch_rows[r][r_c] = "╣" if r == floor_r else "║"
            fg_rows[r][r_c] = border
            bg_rows[r][r_c] = panel

        # Colosseum steel floor rail & center clash emblem
        if ay0 < floor_r < ay1:
            mid_x = (ax0 + ax1) // 2
            for c in range(ax0, ax1 + 1):
                ch_rows[floor_r][c] = "╬" if c == mid_x else ("╪" if (c - ax0) % 10 == 0 else "═")
                fg_rows[floor_r][c] = pillar_fg
            # Subtle vertical arena side-columns above floor
            if self.aw >= 60:
                for r in range(ay0 + stand_rows, floor_r):
                    ch_rows[r][ax0 + 2] = "│"
                    fg_rows[r][ax0 + 2] = _lerp_rgb(bg2, border, 0.35)
                    ch_rows[r][ax1 - 2] = "│"
                    fg_rows[r][ax1 - 2] = _lerp_rgb(bg2, border, 0.35)

        # Right Bookmaker HUD Panel (wide)
        if self.wide:
            sx0 = self.sx0
            sw = w - sx0
            for r in range(2, h - 1):
                for c in range(sx0, w):
                    bg_rows[r][c] = panel
                ch_rows[r][sx0] = "│"
                fg_rows[r][sx0] = border
                ch_rows[r][w - 1] = "│"
                fg_rows[r][w - 1] = border
            for c in range(sx0, w):
                ch_rows[2][c] = "╭" if c == sx0 else ("╮" if c == w - 1 else "─")
                fg_rows[2][c] = border
                ch_rows[h - 2][c] = "╰" if c == sx0 else ("╯" if c == w - 1 else "─")
                fg_rows[h - 2][c] = border
            title = " BOOKMAKER // PIT BOSS "
            tx = sx0 + max(2, (sw - len(title)) // 2)
            for i, ch in enumerate(title):
                if sx0 < tx + i < w - 1:
                    ch_rows[2][tx + i] = ch
                    fg_rows[2][tx + i] = th["gold"]
            div_rows = [12, 22] if h >= 32 else ([10, 17] if h >= 22 else [])
            for dr in div_rows:
                if 4 < dr < h - 4:
                    ch_rows[dr][sx0] = "├"
                    fg_rows[dr][sx0] = border
                    ch_rows[dr][w - 1] = "┤"
                    fg_rows[dr][w - 1] = border
                    for c in range(sx0 + 1, w - 1):
                        ch_rows[dr][c] = "─"
                        fg_rows[dr][c] = _lerp_rgb(panel, muted, 0.45)

        self._bg_ch = ch_rows
        self._bg_fg = fg_rows
        self._bg_bg = bg_rows

    def _log(self, txt, col):
        c = self.theme.get(col, self.theme["text"]) if isinstance(col, str) else _rgb(col)
        self.log_lines.insert(0, (txt, c))
        if len(self.log_lines) > 12:
            del self.log_lines[12:]

    def _set_delta(self, key, txt, col):
        self.deltas[key] = [txt, col, 1.5]

    def _reset_career(self, initial=False):
        self.bankroll = 1000
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.stake_pcts = (0.10, 0.25, 0.50, 1.00)
        self.stake_idx = 1  # Default 25%
        self.speed_mult = 1  # 1, 2, or 4
        self.bout_num = 0
        self.wins = 0
        self.losses = 0
        self.win_streak = 0
        self.best_streak = 0
        self.ticker_history = []
        self.deltas = {}
        self.log_lines = []
        self._log("Welcome to the Underground Cyber-Colosseum!", "gold")
        self._log("Pick [←/→], Stake [1-4], [Space] Lock & Fight!", "accent2")
        self._new_bout()

    def _current_stake(self):
        if self.bankroll <= 0:
            return 0
        pct = self.stake_pcts[self.stake_idx]
        if pct >= 0.999:
            return self.bankroll
        raw = int(round((self.bankroll * pct) / 10.0)) * 10
        return max(10 if self.bankroll >= 10 else self.bankroll, min(self.bankroll, raw))

    def _make_fighter(self, spec):
        form = random.uniform(0.93, 1.08)
        form_tag = "▲ HOT" if form >= 1.03 else ("▼ COLD" if form <= 0.97 else "● STEADY")
        max_hp = int(round(spec["hp"] * form))
        return {
            "name": spec["name"],
            "trait": spec["trait"],
            "desc": spec["desc"],
            "rgb": spec["rgb"],
            "form": form,
            "form_tag": form_tag,
            "max_hp": max_hp,
            "hp": max_hp,
            "atk": (int(round(spec["atk"][0] * form)), int(round(spec["atk"][1] * form))),
            "cd": spec["cd"],
            "cd_t": spec["cd"] * random.uniform(0.45, 0.85),
            "crit": spec["crit"],
            "block": spec["block"],
            "style": spec["style"],
            "ranged": spec["ranged"],
            "proj": spec.get("proj", "✦"),
            "med_l": spec["med_l"],
            "med_r": spec["med_r"],
            "big_l": spec["big_l"],
            "big_r": spec["big_r"],
            "lunge": 0.0,
            "dash_dir": 0.0,
            "flash": 0.0,
            "chill": 0.0,
            "parry_t": 0.0,
            "pending_hit": None,
        }

    def _new_bout(self):
        if self.bankroll <= 0:
            self.state = "BUSTED"
            self._log("BANKROLL DEPLETED! Press [r] for fresh 1000 CR", "bad")
            return
        self.bout_num += 1
        a, b = random.sample(_GLADIATORS, 2)
        f0 = self._make_fighter(a)
        f1 = self._make_fighter(b)
        self.fighters = [f0, f1]
        p0 = _sim_matchup_prob(f0, f1, runs=120)
        p1 = 1.0 - p0
        self.win_probs = [p0, p1]
        self.odds = [
            max(1.12, round(_VIG / p0, 2)),
            max(1.12, round(_VIG / p1, 2)),
        ]
        self.pick = 0
        self.backed = None
        self.active_bet = 0
        self.winner = None
        self.state = "BETTING"  # BETTING | FIGHTING | DONE | BUSTED
        self.state_t = 0.0
        self.hype = 0.0
        self.hype_cd = 0.0
        self.overclock = False
        self.crowd_cheer_t = 0.0
        self.projectiles = []
        self.slashes = []
        self.particles = []
        self.popups = []
        self._log(f"BOUT #{self.bout_num}: {f0['name']} ({self.odds[0]:.2f}x) vs {f1['name']} ({self.odds[1]:.2f}x)", "gold")

    def _sparks(self, x, y, count, rgb0, rgb1=(245, 55, 80)):
        if len(self.particles) > 100:
            count = max(2, count // 2)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.8, 0.8),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.5, 6.5),
                random.choice(("✦", "✧", "*", "·", "+")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, r, txt, rgb):
        px = max(float(self.ax0 + 2), min(float(self.ax1 - len(txt) - 2), float(x)))
        pr = max(float(self.ay0 + 2), min(float(self.ay1 - 2), float(r)))
        self.popups.append([px, pr, txt, 0.95, rgb])

    def _fighter_positions(self):
        mid_x = (self.ax0 + self.ax1) // 2
        spr_w = 13 if self.use_big else 9
        spr_h = 9 if self.use_big else 5
        floor_r = self.ay1 - (3 if self.ah >= 16 else 1)
        stage_top = max(self.ay0 + 2, floor_r - spr_h)
        mid_y = stage_top + spr_h // 2
        sep = max(12, min(28, (self.aw - spr_w * 2) // 3))
        l_home = max(self.ax0 + 3, mid_x - sep - spr_w // 2)
        r_home = min(self.ax1 - spr_w - 3, mid_x + sep - spr_w // 2)
        return mid_x, spr_w, spr_h, stage_top, floor_r, mid_y, l_home, r_home

    def _start_fight(self):
        if self.state != "BETTING":
            return
        stake = self._current_stake()
        if stake <= 0 or stake > self.bankroll:
            self.state = "BUSTED"
            return
        self.active_bet = stake
        self.bankroll -= stake
        self.score = float(self.bankroll)
        self._set_delta("bank", f"-{stake} CR", self.theme["warn"])
        self.backed = self.pick
        self.state = "FIGHTING"
        self.state_t = 0.0
        fn = self.fighters[self.backed]["name"]
        self.sfx.play("boost")
        self._log(f"BELL RINGS! Staked {stake} CR on {fn} @ {self.odds[self.backed]:.2f}x", self.fighters[self.backed]["rgb"])

    def _trigger_hype(self):
        if self.state != "FIGHTING":
            return
        if self.hype_cd > 0.0:
            self.sfx.play("select")
            return
        self.hype_cd = 0.42
        self.crowd_cheer_t = 0.55
        # Bonus hype if timed while either fighter is winding up (>72% attack gauge)!
        clash_window = any((1.0 - f["cd_t"] / max(0.1, f["cd"])) >= 0.72 for f in self.fighters)
        gain = 26.0 if clash_window else 15.0
        prev = self.hype
        self.hype = min(100.0, self.hype + gain)
        mid_x, _, _, stage_top, _, _, _, _ = self._fighter_positions()
        if clash_window:
            self.sfx.play("deflect")
            self._popup(mid_x - 6, stage_top - 1, f"CLASH ROAR +{int(gain)}%!", self.theme["gold"])
            self._log(f"CLASH ROAR! Crowd Hype -> {int(self.hype)}%", "gold")
        else:
            self.sfx.play("select")
            self._popup(mid_x - 5, stage_top - 1, f"HYPE +{int(gain)}%", self.theme["accent2"])
        if prev < 100.0 <= self.hype and not self.overclock:
            self.overclock = True
            self.border_flash = 0.28
            self.border_flash_col = 226
            self.sfx.play("win")
            self._log("100% OVERCLOCK ROUND! +15% payout bonus & arena frenzy!", "gold")
            self._popup(mid_x - 8, stage_top, "OVERCLOCK +15% PAY!", self.theme["gold"])

    def on_key(self, action):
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
            self.ever_played = True
            self.sfx.play("select")
            self._reset_career(initial=False)
            return

        self.ever_played = True

        # Speed toggle works anytime!
        if action == "slow":
            self.speed_mult = {1: 2, 2: 4, 4: 1}[self.speed_mult]
            self.sfx.play("select")
            self._log(f"Colosseum speed set to {self.speed_mult}x", "accent2")
            return

        if self.state == "BUSTED":
            if action in ("space", "enter", "action"):
                self.sfx.play("select")
                self._reset_career(initial=False)
            return

        if self.state == "DONE":
            if action in ("space", "enter", "action"):
                self.sfx.play("select")
                self._new_bout()
            return

        if self.state == "FIGHTING":
            if action in ("space", "enter", "action"):
                self._trigger_hype()
            return

        # BETTING
        if action == "left":
            self.pick = 0
            self.sfx.play("select")
        elif action == "right":
            self.pick = 1
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.stake_idx = min(len(self.stake_pcts) - 1, self.stake_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.stake_idx = max(0, self.stake_idx - 1)
            self.sfx.play("select")
        elif action in ("1", "2", "3", "4"):
            self.stake_idx = int(action) - 1
            self.sfx.play("select")
        elif action in ("space", "enter", "action"):
            self._start_fight()

    def _roll_attack_payload(self, atk_i):
        def_i = 1 - atk_i
        att = self.fighters[atk_i]
        dfn = self.fighters[def_i]
        dmg = random.randint(att["atk"][0], att["atk"][1])
        is_rage = att["style"] in ("rage", "pyro") and att["hp"] < att["max_hp"] * _RAGE_THRESH
        if is_rage:
            dmg = int(dmg * _RAGE_MULT)
        is_crit = random.random() < att["crit"]
        if is_crit:
            dmg = int(dmg * _CRIT_MULT)
        is_block = random.random() < dfn["block"]
        if is_block:
            dmg = max(_MIN_DMG, int(dmg * _BLOCK_MULT))
        return {
            "atk_i": atk_i,
            "def_i": def_i,
            "dmg": max(_MIN_DMG, dmg),
            "is_rage": is_rage,
            "is_crit": is_crit,
            "is_block": is_block,
        }

    def _apply_impact(self, payload):
        if self.state != "FIGHTING":
            return
        atk_i = payload["atk_i"]
        def_i = payload["def_i"]
        att = self.fighters[atk_i]
        dfn = self.fighters[def_i]
        dmg = payload["dmg"]
        is_block = payload["is_block"]
        is_crit = payload["is_crit"]
        is_rage = payload["is_rage"]

        if att["style"] == "frost":
            dfn["chill"] = _CHILL_DUR
        if att["style"] == "reap" and att["hp"] > 0:
            heal = max(1, int(round(dmg * 0.14)))
            att["hp"] = min(att["max_hp"], att["hp"] + heal)

        dfn["hp"] = max(0, dfn["hp"] - dmg)
        dfn["flash"] = 0.22
        if is_block:
            dfn["parry_t"] = 0.28

        _, spr_w, _, _, _, mid_y, l_home, r_home = self._fighter_positions()
        tgt_x = (r_home + 1) if def_i == 1 else (l_home + spr_w - 2)
        if not att["ranged"]:
            s_ch = "╲" if atk_i == 0 else "╱"
            self.slashes.append([tgt_x, mid_y, 0.24, 0.24, s_ch, att["rgb"]])

        ts = f"[{self.state_t:04.1f}s]"
        if is_block:
            self.sfx.play("deflect")
            self._sparks(tgt_x, mid_y, 12, self.theme["gold"], self.theme["accent2"])
            self._popup(tgt_x - 4, mid_y - 2, f"PARRY -{dmg}", self.theme["accent2"])
            self._log(f"{ts} {dfn['name']} PARRIES {att['name']}! (-{dmg})", "accent2")
        elif is_crit:
            self.sfx.play("slash")
            self.hitstop_t = 0.042
            self.shake_t = 0.24
            self.shake_mag = 1.5
            self.crowd_cheer_t = 0.70
            self.hype = min(100.0, self.hype + 10.0)
            self._sparks(tgt_x, mid_y, 20, self.theme["gold"], att["rgb"])
            self._popup(tgt_x - 4, mid_y - 2, f"CRIT -{dmg}!", self.theme["gold"])
            self._log(f"{ts} CRIT! {att['name']} crushes {dfn['name']} (-{dmg})", "gold")
        else:
            self.sfx.play("slash" if not att["ranged"] else "laser")
            self._sparks(tgt_x, mid_y, 10, self.theme["warn"], att["rgb"])
            self._popup(tgt_x - 2, mid_y - 1, f"-{dmg}", att["rgb"])
            tag = " [RAGE]" if is_rage else (" [CHILL]" if att["style"] == "frost" else "")
            self._log(f"{ts} {att['name']} hits {dfn['name']} (-{dmg}){tag}", att["rgb"])

        if dfn["hp"] <= 0:
            self._finish_bout(atk_i, tgt_x, mid_y)

    def _finish_bout(self, atk_i, tgt_x, mid_y):
        att = self.fighters[atk_i]
        self.state = "DONE"
        self.state_t = 0.0
        self.winner = atk_i
        self.projectiles.clear()
        self.hitstop_t = 0.06
        self.shake_t = 0.30
        self.shake_mag = 1.6
        self.crowd_cheer_t = 1.4
        self._sparks(tgt_x, mid_y, 26, self.theme["gold"], self.theme["bad"])
        if self.backed == atk_i:
            mult = self.odds[atk_i] * (1.15 if self.overclock else 1.0)
            payout = int(round(self.active_bet * mult))
            profit = payout - self.active_bet
            self.bankroll += payout
            self.score = float(self.bankroll)
            self.best = max(self.best, self.bankroll)
            self.wins += 1
            self.win_streak += 1
            self.best_streak = max(self.best_streak, self.win_streak)
            self.border_flash = 0.34
            self.border_flash_col = 226
            self.sfx.play("win")
            self._set_delta("bank", f"+{payout} CR", self.theme["good"])
            oc_s = " (+15% OC!)" if self.overclock else ""
            self._log(f"KO! {att['name']} WINS! +{profit} CR{oc_s} · [Space] Next", "good")
            self.ticker_history.insert(0, f"#{self.bout_num} W:{att['name']} +{profit}")
        else:
            self.score = float(self.bankroll)
            self.losses += 1
            self.win_streak = 0
            self.border_flash = 0.26
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._log(f"KO! {att['name']} wins ({self.odds[atk_i]:.2f}x) · Lost {self.active_bet} CR", "bad")
            self.ticker_history.insert(0, f"#{self.bout_num} L:{att['name']} -{self.active_bet}")
            if self.bankroll <= 0:
                self.state = "BUSTED"
                self._log("BUSTED! Bankroll is 0 CR · Press [r] to reboot career", "bad")
        if len(self.ticker_history) > 6:
            del self.ticker_history[6:]

    def _launch_attack(self, atk_i):
        att = self.fighters[atk_i]
        payload = self._roll_attack_payload(atk_i)
        _, spr_w, _, _, _, mid_y, l_home, r_home = self._fighter_positions()
        if att["ranged"]:
            att["lunge"] = 0.35
            src_x = float(l_home + spr_w) if atk_i == 0 else float(r_home - 1)
            tgt_x = float(r_home + 1) if atk_i == 0 else float(l_home + spr_w - 2)
            spd = max(44.0, abs(tgt_x - src_x) * 3.4)
            vx = spd if atk_i == 0 else -spd
            self.projectiles.append({
                "x": src_x,
                "y": float(mid_y),
                "vx": vx,
                "tgt_x": tgt_x,
                "ch": att["proj"],
                "rgb": att["rgb"],
                "payload": payload,
            })
            self.sfx.play("laser")
        else:
            # Melee dash across arena to actual contact! Impact fires at lunge apex!
            att["lunge"] = 1.0
            att["pending_hit"] = payload

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, float(dt)))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.hype_cd = max(0.0, self.hype_cd - dt)
        self.crowd_cheer_t = max(0.0, self.crowd_cheer_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t <= 0.0:
            self.shake_mag = 0.0

        for k in list(self.deltas.keys()):
            self.deltas[k][2] -= dt
            if self.deltas[k][2] <= 0.0:
                del self.deltas[k]

        if self.show_help:
            return

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        sim_dt = dt * (self.speed_mult * (1.22 if self.overclock else 1.0)) if self.state == "FIGHTING" else dt
        self.state_t += sim_dt

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0 and self.ax0 <= p[0] <= self.ax1 and self.ay0 <= p[1] <= self.ay1
        ]
        self.slashes = [[s[0], s[1], s[2] - dt, s[3], s[4], s[5]] for s in self.slashes if s[2] - dt > 0.0]
        self.popups = [[p[0], p[1] - dt * 1.15, p[2], p[3] - dt, p[4]] for p in self.popups if p[3] - dt > 0.0]

        for f in self.fighters:
            prev_l = f["lunge"]
            f["lunge"] = max(0.0, f["lunge"] - sim_dt * 3.8)
            f["flash"] = max(0.0, f["flash"] - dt)
            f["chill"] = max(0.0, f["chill"] - sim_dt)
            f["parry_t"] = max(0.0, f["parry_t"] - dt)
            # Trigger melee impact right at the apex of the forward lunge!
            if f["pending_hit"] is not None and prev_l >= 0.55 and f["lunge"] < 0.55:
                pay = f["pending_hit"]
                f["pending_hit"] = None
                self._apply_impact(pay)

        # Advance projectiles and trigger damage EXACTLY when reaching defender!
        kept_p = []
        for p in self.projectiles:
            p["x"] += p["vx"] * sim_dt
            reached = (p["vx"] > 0 and p["x"] >= p["tgt_x"]) or (p["vx"] < 0 and p["x"] <= p["tgt_x"])
            if reached:
                self._apply_impact(p["payload"])
            elif self.ax0 <= p["x"] <= self.ax1:
                kept_p.append(p)
        self.projectiles = kept_p

        if self.state != "FIGHTING":
            return

        for idx, f in enumerate(self.fighters):
            slow_m = (1.0 / _CHILL_SLOW) if f["chill"] > 0.0 else 1.0
            f["cd_t"] -= sim_dt * slow_m
            if f["cd_t"] <= 0.0:
                f["cd_t"] = f["cd"] * random.uniform(0.90, 1.10)
                self._launch_attack(idx)
                if self.state != "FIGHTING":
                    break

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        ch_rows = [r[:] for r in self._bg_ch]
        fg_rows = [r[:] for r in self._bg_fg]
        bg_rows = [r[:] for r in self._bg_bg]

        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0.0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0.0 else 0

        def put_arena(r, c, ch, fg, bg_ov=None):
            rr = r + sh_y
            cc = c + sh_x
            if ay0 <= rr <= ay1 and ax0 <= cc <= ax1:
                ch_rows[rr][cc] = ch
                fg_rows[rr][cc] = fg
                if bg_ov is not None:
                    bg_rows[rr][cc] = bg_ov

        def put_arena_str(r, c, s, fg, bg_ov=None, shake=True):
            rr = r + (sh_y if shake else 0)
            if not (ay0 <= rr <= ay1):
                return
            cr = ch_rows[rr]
            fr = fg_rows[rr]
            br = bg_rows[rr]
            bc = c + (sh_x if shake else 0)
            for i, ch in enumerate(s):
                cc = bc + i
                if ax0 <= cc <= ax1:
                    cr[cc] = ch
                    fr[cc] = fg
                    if bg_ov is not None:
                        br[cc] = bg_ov

        def put_ui(r, c, s, fg, bg_ov=None):
            if not (0 <= r < h):
                return
            cr = ch_rows[r]
            fr = fg_rows[r]
            br = bg_rows[r]
            for i, ch in enumerate(s):
                cc = c + i
                if 0 <= cc < w:
                    cr[cc] = ch
                    fr[cc] = fg
                    if bg_ov is not None:
                        br[cc] = bg_ov

        def stamp_glow(r0, c0, rgb, rad_r, rad_c, strength=0.30):
            if not use_color:
                return
            rr0 = r0 + sh_y
            cc0 = c0 + sh_x
            r_min = max(ay0, rr0 - rad_r)
            r_max = min(ay1, rr0 + rad_r)
            c_min = max(ax0, cc0 - rad_c)
            c_max = min(ax1, cc0 + rad_c)
            inv_r2 = 1.0 / max(1.0, float(rad_r * rad_r))
            inv_c2 = 1.0 / max(1.0, float(rad_c * rad_c))
            for rr in range(r_min, r_max + 1):
                dr2 = (rr - rr0) * (rr - rr0) * inv_r2
                br = bg_rows[rr]
                for cc in range(c_min, c_max + 1):
                    d2 = dr2 + (cc - cc0) * (cc - cc0) * inv_c2
                    if d2 < 1.0:
                        br[cc] = _add_rgb(br[cc], rgb, (1.0 - d2) * strength)

        f0, f1 = self.fighters[0], self.fighters[1]
        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
        mid_x, spr_w, spr_h, stage_top, floor_r, mid_y, l_home, r_home = self._fighter_positions()

        # Row 0: Top Cyber-Colosseum Header
        left_h = f"CYBER-COLOSSEUM · BOUT #{self.bout_num} · SPD {self.speed_mult}x"
        put_ui(0, 1, left_h, th["accent"])
        bk_d = self.deltas.get("bank")
        bk_extra = f" ({bk_d[0]})" if bk_d else ""
        right_h = f"BANK {self.bankroll} CR{bk_extra} · STREAK {self.win_streak} · PEAK {self.best}"
        put_ui(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, bk_d[1] if bk_d else th["gold"])

        # Row 1: Live Scrolling Odds & Results Ticker
        hist_str = "  ·  ".join(self.ticker_history) if self.ticker_history else "LIVE BOOK OPEN · 4% VIG · 120-SIM MONTE CARLO"
        ticker_src = (
            f" ✦ ODDS: {f0['name']} {self.odds[0]:.2f}x ({self.win_probs[0]*100:.0f}%) "
            f"vs {f1['name']} {self.odds[1]:.2f}x ({self.win_probs[1]*100:.0f}%)  "
            f"│  HYPE {int(self.hype)}% {'[OVERCLOCK +15%]' if self.overclock else ''}  "
            f"│  {hist_str}   "
        )
        shift = int(self.t * 8.0) % max(1, len(ticker_src))
        scrolled = (ticker_src[shift:] + ticker_src[:shift])
        while len(scrolled) < w:
            scrolled += scrolled
        put_ui(1, 0, scrolled[:w], th["gold"] if self.overclock else th["accent2"])

        # Animated Colosseum Spectator Bleachers at top of arena
        stand_rows = 3 if self.ah >= 20 else (2 if self.ah >= 14 else 0)
        if stand_rows > 0:
            cheering = self.crowd_cheer_t > 0.0 or self.overclock
            tick = int(self.t * (10 if cheering else 3))
            crowd_col = th["gold"] if self.overclock else (th["warn"] if cheering else th["muted"])
            glyphs = ("\\o/", "o", "O", "^", "o", "\\o/", "°") if cheering else ("o", "·", "o", "O", "·", "o", " ")
            for sr in range(stand_rows):
                rr = ay0 + sr
                line = "".join(glyphs[(c + sr * 3 + tick) % len(glyphs)] if c % 3 == 0 else " " for c in range(self.aw))
                put_arena_str(rr, ax0, line[: self.aw], crowd_col, shake=False)

        # Fighter Telemetry Headers directly above each fighter's corner!
        hdr_r = ay0 + stand_rows + (1 if self.ah >= 22 else 0)
        card_w = max(20, min(38, (self.aw - 8) // 2))
        l_sel = (self.pick == 0 and self.state == "BETTING") or self.backed == 0
        r_sel = (self.pick == 1 and self.state == "BETTING") or self.backed == 1
        for side, f, sel in ((0, f0, l_sel), (1, f1, r_sel)):
            cx = (ax0 + 2) if side == 0 else (ax1 - card_w - 1)
            badge = f"{'▸ ' if sel else '  '}{f['name']} [{f['trait']}] {self.odds[side]:.2f}x"
            ncol = _lerp_rgb(f["rgb"], (255, 255, 255), 0.35 * pulse) if sel else f["rgb"]
            put_arena_str(hdr_r, cx, badge[:card_w], ncol, shake=False)
            # HP Bar
            hp_ratio = max(0.0, min(1.0, f["hp"] / float(max(1, f["max_hp"]))))
            blen = max(8, card_w - 14)
            bf = int(round(hp_ratio * blen))
            hp_col = th["good"] if hp_ratio > 0.5 else (th["warn"] if hp_ratio > 0.25 else th["bad"])
            hp_s = f"HP [{'█' * bf}{'░' * (blen - bf)}] {f['hp']:3d}"
            put_arena_str(hdr_r + 1, cx, hp_s[:card_w], hp_col, shake=False)
            # Stamina / ATK Cooldown + Form / Status
            prog = 1.0 - max(0.0, min(1.0, f["cd_t"] / max(0.1, f["cd"])))
            sf = int(round(prog * blen))
            st = "CHILL" if f["chill"] > 0.0 else ("RAGE!" if f["style"] in ("rage", "pyro") and f["hp"] < f["max_hp"] * _RAGE_THRESH else f["form_tag"])
            st_c = th["accent2"] if st == "CHILL" else (th["bad"] if st == "RAGE!" else th["muted"])
            st_s = f"AT [{'▓' * sf}{'░' * (blen - sf)}] {st}"
            put_arena_str(hdr_r + 2, cx, st_s[:card_w], f["rgb"] if prog >= 0.72 else st_c, shake=False)

        # Colosseum Overhead Spotlight Rays & Center Pit Banner when tall
        if stage_top - (hdr_r + 3) >= 5:
            spot_col = _lerp_rgb(th["bg2"], th["gold"] if self.overclock else th["border"], 0.45)
            pit_r = hdr_r + 4
            banner = f"╭── UNDERGROUND CYBER-COLOSSEUM · BOUT #{self.bout_num:02d} ──╮"
            inner_w = len(banner) - 2
            match_txt = f"{f0['name']}  VS  {f1['name']}".center(inner_w)
            sub_b = f"│{match_txt[:inner_w]}│"
            bot_b = "╰" + ("─" * inner_w) + "╯"
            bx0 = mid_x - len(banner) // 2
            put_arena_str(pit_r, bx0, banner, th["border"], shake=False)
            put_arena_str(pit_r + 1, bx0, sub_b, th["gold"] if self.overclock else th["text"], shake=False)
            put_arena_str(pit_r + 2, bx0, bot_b, th["border"], shake=False)
            for d_i in range(0, min(4, stage_top - (pit_r + 3))):
                put_arena_str(pit_r + 3 + d_i, bx0 - 2 - d_i * 2, "╱", spot_col, shake=False)
                put_arena_str(pit_r + 3 + d_i, bx0 + len(banner) + 1 + d_i * 2, "╲", spot_col, shake=False)

        # Center VS / Phase emblem
        vs_txt = "⚡ CLASH ⚡".replace("⚡", "✦") if self.state == "FIGHTING" else ("★ KO! ★" if self.state == "DONE" else "◈ VS ◈")
        put_arena_str(hdr_r + 1, mid_x - len(vs_txt) // 2, vs_txt, th["gold"], shake=False)

        # Animated Multi-Row Cyber-Gladiators with Real Contact-Distance Lunge!
        gap_dist = max(4, (r_home - (l_home + spr_w)) + 2)
        l_shift = int(round(math.sin(f0["lunge"] * math.pi) * (gap_dist if not f0["ranged"] else 4)))
        r_shift = int(round(math.sin(f1["lunge"] * math.pi) * (gap_dist if not f1["ranged"] else 4)))
        l_x = l_home + l_shift
        r_x = r_home - r_shift

        for side, f, fx in ((0, f0, l_x), (1, f1, r_x)):
            if f["hp"] <= 0:
                ko_s = " ✕_▄▄▄▄▄_✕ " if self.use_big else " ✕_▄▄▄_✕ "
                put_arena_str(floor_r - 1, fx + max(0, (spr_w - len(ko_s)) // 2), ko_s, th["bad"])
                continue
            base_c = f["rgb"]
            if f["flash"] > 0.0:
                base_c = (255, 255, 255)
            elif f["chill"] > 0.0:
                base_c = _lerp_rgb(base_c, (95, 235, 255), 0.55)
            stamp_glow(mid_y, fx + spr_w // 2, base_c, 3 if self.use_big else 2, 7 if self.use_big else 5, 0.30 if (self.backed == side or f["lunge"] > 0.1) else 0.16)
            art = (f["big_l"] if side == 0 else f["big_r"]) if self.use_big else (f["med_l"] if side == 0 else f["med_r"])
            for ri, line in enumerate(art):
                rr = stage_top + ri
                if rr < floor_r:
                    for ci, ch in enumerate(line):
                        if ch != " ":
                            put_arena(rr, fx + ci, ch, base_c)
            # Glowing Energy Parry Barrier when defender blocks!
            if f["parry_t"] > 0.0:
                shield_x = (fx + spr_w) if side == 0 else (fx - 2)
                for dr in range(-2, 3):
                    put_arena_str(mid_y + dr, shield_x, "║▓" if side == 0 else "▓║", th["accent2"])

        # Projectiles flying cleanly to defender's exact position
        for p in self.projectiles:
            ri, ci = int(round(p["y"])), int(round(p["x"]))
            put_arena(ri, ci, p["ch"], (255, 255, 255))
            tail = "═" if p["vx"] > 0 else "═"
            put_arena(ri, ci + (-1 if p["vx"] > 0 else 1), tail, p["rgb"])
            put_arena(ri, ci + (-2 if p["vx"] > 0 else 2), "·", p["rgb"])

        # Dramatic Multi-Row Slash Arcs at actual contact point!
        for sx, sy, ttl, mttl, ch, rgb in self.slashes:
            f_s = ttl / max(0.01, mttl)
            sc = _lerp_rgb(rgb, (255, 255, 255), f_s)
            put_arena(sy - 2, sx - 2, ch, rgb)
            put_arena(sy - 1, sx - 1, ch, sc)
            put_arena(sy, sx, "✦", (255, 255, 255))
            put_arena(sy + 1, sx + 1, ch, sc)
            put_arena(sy + 2, sx + 2, ch, rgb)

        # Sparks & Popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put_arena(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            put_arena_str(int(round(py)), int(round(px)), txt, _lerp_rgb(th["muted"], rgb, min(1.0, ttl * 2.0)), shake=False)

        # Arena Bottom Stage Bar (Crowd Hype Meter + Contextual Action Prompt)
        if floor_r + 1 <= ay1:
            hw = max(10, min(28, self.aw - 42))
            hf = int(round((self.hype / 100.0) * hw))
            hcol = th["gold"] if self.overclock else (th["warn"] if self.hype >= 50 else th["accent2"])
            hype_s = f"CROWD HYPE [{'█' * hf}{'░' * (hw - hf)}] {int(self.hype):3d}%" + (" OVERCLOCK +15%!" if self.overclock else " · [Space] ROAR!")
            put_arena_str(floor_r + 1, ax0 + max(1, (self.aw - len(hype_s)) // 2), hype_s[: self.aw - 2], hcol, shake=False)
        if floor_r + 2 <= ay1:
            stake = self._current_stake()
            sel_f = self.fighters[self.pick]
            if self.state == "BETTING":
                win_tot = int(round(stake * self.odds[self.pick]))
                p_txt = f"▸ BACK {sel_f['name']} @ {self.odds[self.pick]:.2f}x · STAKE {stake} CR -> WIN {win_tot} CR · [Space/Enter] FIGHT! ◂"
                p_col = th["gold"]
            elif self.state == "FIGHTING":
                b_f = self.fighters[self.backed] if self.backed is not None else f0
                p_txt = f"BACKING {b_f['name']} ({self.active_bet} CR @ {self.odds[self.backed or 0]:.2f}x) · [Space] HYPE ROAR · [x] SPEED {self.speed_mult}x"
                p_col = b_f["rgb"]
            elif self.state == "DONE":
                p_txt = "▸ BOUT COMPLETE · PRESS [Space] OR [Enter] FOR NEXT MATCHUP ◂"
                p_col = th["good"]
            else:
                p_txt = "▸ BANKROLL DEPLETED · PRESS [r] OR [Space] FOR NEW CAREER (1000 CR) ◂"
                p_col = th["bad"]
            put_arena_str(floor_r + 2, ax0 + max(1, (self.aw - len(p_txt)) // 2), p_txt[: self.aw - 2], p_col, shake=False)

        # Right Bookmaker HUD & Persistent Combat Chronicle (wide)
        if self.wide:
            sx = self.sx0 + 2
            sw = w - sx - 2
            stake = self._current_stake()
            sel_i = self.backed if self.backed is not None else self.pick
            sel_f = self.fighters[sel_i]
            win_est = int(round((self.active_bet if self.state == "FIGHTING" else stake) * self.odds[sel_i] * (1.15 if self.overclock else 1.0)))

            put_ui(3, sx, "BETTING SLIP & CAREER", th["gold"])
            put_ui(4, sx, f"BANK  : {self.bankroll} CR  (PEAK {self.best})"[:sw], th["gold"])
            put_ui(5, sx, f"RECORD: {self.wins}W - {self.losses}L  · STREAK {self.win_streak}"[:sw], th["text"])
            put_ui(6, sx, f"PICK  : {sel_f['name']} ({self.odds[sel_i]:.2f}x)"[:sw], sel_f["rgb"])
            put_ui(7, sx, f"STAKE : {self.active_bet if self.state == 'FIGHTING' else stake} CR -> PAY {win_est} CR"[:sw], th["good"])
            # Quick stake selector pills
            pills = [("[1]10%", 0), ("[2]25%", 1), ("[3]50%", 2), ("[4]ALL", 3)]
            px_c = sx
            for plbl, pidx in pills:
                sel_p = pidx == self.stake_idx
                put_ui(8, px_c, plbl, th["bg"] if sel_p else th["muted"], bg_ov=th["gold"] if sel_p else None)
                px_c += len(plbl) + 1
            put_ui(9, sx, f"SPEED : {self.speed_mult}x [x] · HYPE {int(self.hype)}%"[:sw], th["accent2"])
            put_ui(10, sx, f"TRAIT : {sel_f['trait']} — {sel_f['desc']}"[:sw], th["muted"])

            sec2 = 13 if h >= 32 else 11
            if sec2 + 7 < h - 3:
                put_ui(sec2, sx, "120-SIM MONTE CARLO SCOUT", th["gold"])
                put_ui(sec2 + 1, sx, f"{f0['name'][:11]:<11} {self.win_probs[0]*100:4.1f}% │ {self.win_probs[1]*100:4.1f}% {f1['name'][:11]}"[:sw], th["accent2"])
                put_ui(sec2 + 2, sx, f"HP  {f0['max_hp']:3d} ({f0['form_tag']:<7}) │ {f1['max_hp']:3d} ({f1['form_tag']})"[:sw], th["text"])
                put_ui(sec2 + 3, sx, f"ATK {f0['atk'][0]:2d}-{f0['atk'][1]:2d}  CD {f0['cd']:.2f}s │ {f1['atk'][0]:2d}-{f1['atk'][1]:2d}  CD {f1['cd']:.2f}s"[:sw], th["text"])
                put_ui(sec2 + 4, sx, f"CRT {int(f0['crit']*100):2d}%  BLK {int(f0['block']*100):2d}% │ CRT {int(f1['crit']*100):2d}%  BLK {int(f1['block']*100):2d}%"[:sw], th["muted"])
                put_ui(sec2 + 5, sx, f"L: [{f0['trait']}] {f0['desc']}"[:sw], f0["rgb"])
                put_ui(sec2 + 6, sx, f"R: [{f1['trait']}] {f1['desc']}"[:sw], f1["rgb"])

            log_top = 23 if h >= 32 else 18
            if log_top < h - 3:
                put_ui(log_top, sx, "COMBAT CHRONICLE", th["gold"])
                avail = max(1, (h - 2) - (log_top + 1))
                for li, (ltxt, lcol) in enumerate(self.log_lines[:avail]):
                    col = lcol if li == 0 else _lerp_rgb(th["muted"], lcol, max(0.35, 1.0 - li * 0.12))
                    put_ui(log_top + 1 + li, sx, (("▸ " if li == 0 else "  ") + ltxt)[:sw], col)
        else:
            if self.log_lines:
                ltxt, lcol = self.log_lines[0]
                put_ui(h - 2, 1, f"▸ {ltxt}"[: w - 2], lcol)

        # Row h-1: VISIBLE Arena HP Tug-of-War Balance Bar (never cut off!)
        tot_hp = max(1, f0["hp"] + f1["hp"])
        l_tag = f" {f0['name']} {f0['hp']}/{f0['max_hp']} "
        r_tag = f" {f1['hp']}/{f1['max_hp']} {f1['name']} "
        bar_w = max(8, w - len(l_tag) - len(r_tag))
        l_cols = int(round((f0["hp"] / float(tot_hp)) * bar_w))
        put_ui(h - 1, 0, l_tag, f0["rgb"])
        put_ui(h - 1, len(l_tag), "━" * l_cols, f0["rgb"])
        put_ui(h - 1, len(l_tag) + l_cols, "━" * (bar_w - l_cols), f1["rgb"])
        put_ui(h - 1, w - len(r_tag), r_tag, f1["rgb"])

        if self.state == "BUSTED":
            self._draw_busted_overlay(ch_rows, fg_rows, bg_rows)
        if self.show_help:
            self._draw_help_overlay(ch_rows, fg_rows, bg_rows)

        return self._encode_rows(ch_rows, fg_rows, bg_rows, use_color)

    def _draw_box(self, ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, title, border_col, fill_bg):
        h, w = self.h, self.w
        for r in range(r0, min(h, r0 + bh)):
            for c in range(c0, min(w, c0 + bw)):
                bg_rows[r][c] = fill_bg
                ch_rows[r][c] = " "
                fg_rows[r][c] = self.theme["text"]
        for c in range(c0, min(w, c0 + bw)):
            if 0 <= r0 < h:
                ch_rows[r0][c] = "╔" if c == c0 else ("╗" if c == c0 + bw - 1 else "═")
                fg_rows[r0][c] = border_col
            rb = r0 + bh - 1
            if 0 <= rb < h:
                ch_rows[rb][c] = "╚" if c == c0 else ("╝" if c == c0 + bw - 1 else "═")
                fg_rows[rb][c] = border_col
        for r in range(r0 + 1, min(h, r0 + bh - 1)):
            if 0 <= c0 < w:
                ch_rows[r][c0] = "║"
                fg_rows[r][c0] = border_col
            if 0 <= c0 + bw - 1 < w:
                ch_rows[r][c0 + bw - 1] = "║"
                fg_rows[r][c0 + bw - 1] = border_col
        if title:
            t = f" {title} "
            tc = c0 + max(1, (bw - len(t)) // 2)
            for i, ch in enumerate(t):
                if c0 < tc + i < c0 + bw - 1 and 0 <= r0 < h:
                    ch_rows[r0][tc + i] = ch
                    fg_rows[r0][tc + i] = self.theme["gold"]

    def _put_box_line(self, ch_rows, fg_rows, r, c, txt, fg):
        if not (0 <= r < self.h):
            return
        for i, ch in enumerate(txt):
            cc = c + i
            if 0 <= cc < self.w:
                ch_rows[r][cc] = ch
                fg_rows[r][cc] = fg

    def _draw_busted_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 54)
        bh = min(self.h - 4, 11)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "BANKROLL BUSTED // CAREER OVER", th["bad"], th["panel"])
        lines = [
            (f"Bouts Fought: {self.bout_num}   Record: {self.wins}W - {self.losses}L", th["text"]),
            (f"Peak Bankroll: {self.best} CR   Best Streak: {self.best_streak}", th["gold"]),
            ("", th["text"]),
            ("Press [r] or [Space] to start a fresh 1000 CR career!", th["good"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _draw_help_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 70)
        bh = min(self.h - 2, 17)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "CYBER-COLOSSEUM // BOOKMAKER LEGEND", th["gold"], th["panel"])
        lines = [
            ("GOAL: Scout 8 cyber-gladiators, bet smart, pump Crowd Hype!", th["gold"]),
            ("CONTROLS:", th["accent"]),
            ("  [←/→] Pick Fighter   [1-4 / ↑↓] Stake 10%/25%/50%/ALL-IN", th["text"]),
            ("  [Space/Enter] Lock Bet & Fight -> Pump Crowd Hype -> Next", th["text"]),
            ("  [x/c] Cycle Speed 1x/2x/4x   [r] Restart   [?] Close Help", th["text"]),
            ("GLADIATOR TRAITS & MECHANICS:", th["accent"]),
            ("  RAGE/PYRO: +35% DMG <45% HP   FROST: Chills foe (-30% SPD)", th["good"]),
            ("  CRIT/VOLT: High crit speed    ARMOR/GUARD: High Shield Block", th["accent2"]),
            ("  REAP: Lifesteal 14% DMG       FORM: ▲HOT(+7%) / ▼COLD(-7%)", th["warn"]),
            ("  CROWD HYPE: Tap [Space] in fight! 100% = OVERCLOCK +15% PAY!", th["gold"]),
            ("Press [?], [Esc], or [Space] to return to the Colosseum.", th["muted"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _encode_rows(self, ch_rows, fg_rows, bg_rows, use_color):
        if not use_color:
            return ["".join(r) for r in ch_rows]
        w, h = self.w, self.h
        cache = self._ansi_cache
        if len(cache) > 8192:
            cache.clear()
        out_rows = []
        for r in range(h):
            cr = ch_rows[r]
            fr = fg_rows[r]
            br = bg_rows[r]
            out = []
            app = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = fr[c]
                bg = br[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg or bg != cur_bg:
                        if c > run_start:
                            app("".join(cr[run_start:c]))
                        run_start = c
                        key = (fg, bg)
                        esc = cache.get(key)
                        if esc is None:
                            b0, b1, b2 = bg
                            if fg is None:
                                esc = f"\x1b[39;48;2;{b0};{b1};{b2}m"
                            else:
                                esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{b0};{b1};{b2}m"
                            cache[key] = esc
                        app(esc)
                        cur_fg = fg
                        cur_bg = bg
            if w > run_start:
                app("".join(cr[run_start:w]))
            app("\x1b[0m")
            out_rows.append("".join(out))
        return out_rows
