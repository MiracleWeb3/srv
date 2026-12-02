import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _mix(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


DEFAULT_THEME = {
    "key": "cellar",
    "name": "CANDLELIT BASEMENT",
    "bg": (13, 10, 10),
    "bg2": (20, 15, 14),
    "panel": (26, 20, 18),
    "border": (112, 82, 54),
    "text": (244, 234, 218),
    "muted": (146, 130, 114),
    "accent": (246, 188, 86),
    "accent2": (104, 214, 240),
    "good": (104, 224, 148),
    "warn": (250, 196, 78),
    "bad": (242, 74, 88),
    "gold": (255, 218, 106),
}

_STAGES = [
    {"stage": 1, "hp": 3, "pot": 200, "shells": (3, 5), "items": 2, "tag": "CELLAR TABLE"},
    {"stage": 2, "hp": 4, "pot": 500, "shells": (4, 7), "items": 3, "tag": "HIGH STAKES"},
    {"stage": 3, "hp": 5, "pot": 1500, "shells": (5, 8), "items": 4, "tag": "FINAL DEALER"},
]

_ITEM_POOL = ["GLASS", "SAW", "BEER", "CIGS", "CUFFS"]
_ITEM_META = {
    "GLASS": ("MAGNIFIER",  "PEEK SHELL",  ("╭─○─╮", "│ ╲ │", "╰───╯"), "accent2"),
    "SAW":   ("HANDSAW",    "2x LIVE DMG", ("▄═══▄", "▓▓▓▓▓", "▀   ▀"), "warn"),
    "BEER":  ("STALE BEER", "EJECT SHELL", ("╭───╮", "│░░░│", "╰═══╯"), "gold"),
    "CIGS":  ("CIGARETTES", "HEAL +1 HP",  ("════░", " ~~~ ", "╰───╯"), "good"),
    "CUFFS": ("HANDCUFFS",  "SKIP DEALER", ("◯───◯", "╰═╤═╯", "  ┴  "), "accent"),
}

_DEALER_MASK = (
    "    ▄▄█████████▄▄    ",
    "  ▄██▀▀       ▀▀██▄  ",
    " ██▀  ╭───╮ ╭───╮ ▀██ ",
    " ██   │ ◉ │ │ ◉ │  ██ ",
    " ██   ╰───╯ ╰───╯  ██ ",
    " ▀██    ◢▲▲▲◣     ██▀ ",
    "  ▀██▄ ╞═════╡  ▄██▀  ",
    " ◢█████████████████◣  ",
)

_DEALER_COMPACT = (
    "  ◢█████◣  ",
    " ██ ◉ ◉ ██ ",
    " ▀█ ═══ █▀ ",
    "◢█████████◣",
)

_SHOTGUN_RIGHT = (
    "▄▄▄▄▄                                                  ",
    "███████▄▄▄█████████████═══════════════════════════════▶",
    "███████████████████████═══════════════════════════════▶",
    "▀▀▀███████▀▀▀▀▀▀╰─┬─╯  ▀▀▀▀▀▀▀▀                        ",
    "     ▀▀▀          ╰─╯                                  ",
)

_SHOTGUN_RIGHT_SAW = (
    "▄▄▄▄▄                                    ",
    "███████▄▄▄█████████████═══════════════▸✦ ",
    "███████████████████████═══════════════▸✦ ",
    "▀▀▀███████▀▀▀▀▀▀╰─┬─╯  ▀▀▀▀▀▀▀  [2x DMG] ",
    "     ▀▀▀          ╰─╯                    ",
)

_SHOTGUN_LEFT = (
    "                                                  ▄▄▄▄▄",
    "◀═══════════════════════════════█████████████▄▄▄███████",
    "◀═══════════════════════════════███████████████████████",
    "                        ▀▀▀▀▀▀▀▀  ╰─┬─╯▀▀▀▀▀▀███████▀▀▀",
    "                                  ╰─╯          ▀▀▀     ",
)

_SHOTGUN_LEFT_SAW = (
    "                                    ▄▄▄▄▄",
    " ✦◂═══════════════█████████████▄▄▄███████",
    " ✦◂═══════════════███████████████████████",
    " [2x DMG]  ▀▀▀▀▀▀▀  ╰─┬─╯▀▀▀▀▀▀███████▀▀▀",
    "                    ╰─╯          ▀▀▀     ",
)

_SHOTGUN_MED_R = (
    "▄▄▄████████═══════════▶",
    "████▀▀▀████═══════════▶",
    "▀▀      ╰─╯            ",
)
_SHOTGUN_MED_R_SAW = (
    "▄▄▄████████══════▸✦",
    "████▀▀▀████══════▸✦",
    "▀▀     ╰─╯  [2x]   ",
)
_SHOTGUN_MED_L = (
    "◀═══════════████████▄▄▄",
    "◀═══════════████▀▀▀████",
    "            ╰─╯      ▀▀",
)
_SHOTGUN_MED_L_SAW = (
    "✦◂══════████████▄▄▄",
    "✦◂══════████▀▀▀████",
    "   [2x]  ╰─╯     ▀▀",
)


class Game:
    V2_KEYS = True
    TITLE = "TTY BUCKSHOT"
    CONTROLS = "[←/→] Цель · [Space/Enter] Выстрел · [1-4] Предмет · [↑/↓+e] Слоты · [c] Забрать · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self.best = 1000
        self.score = 1000.0
        self.bankroll = 1000
        self.stage_idx = 0
        self.pot = _STAGES[0]["pot"]
        self.clears = 0

        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.max_hp = 3
        self.player_hp = 3
        self.dealer_hp = 3
        self.shells = []
        self.preview_shells = []
        self.init_live = 0
        self.init_blank = 0
        self.known_top = None
        self.sawed = False
        self.dealer_cuffed = False
        self.player_cuffed = False

        self.items = []
        self.sel_item = 0
        self.dealer_items = []
        self.aim = "dealer"
        self.dealer_aim = "player"
        self.turn = "player"  # player | dealer | round_end | flatlined
        self.load_anim_t = 0.0
        self.wait_t = 0.0
        self.banner = "CANDLELIT TABLE · LOAD CHAMBER"
        self.banner_key = "gold"
        self.muzzle_t = 0.0
        self.muzzle_live = False
        self.muzzle_dir = "right"
        self.hit_side = None
        self.hit_flash_t = 0.0
        self.delta_text = ""
        self.delta_key = "gold"
        self.delta_t = 0.0
        self.eject_t = 0.0
        self.eject_live = False

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.t = 0.0
        self.particles = []

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._ansi_fg = {}
        self._ansi_bg = {}
        self._pal = {}
        self._rebuild_bg()
        self._load_magazine(fresh_match=True)

    def _log(self, msg, key="text"):
        self.log_lines.append((msg, key))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_delta(self, msg, key):
        self.delta_text = msg
        self.delta_key = key
        self.delta_t = 1.65

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = width
        self.h = height
        self._rebuild_bg()
        # Clamp active particles cleanly without losing progress
        self.particles = [
            p for p in self.particles if 0 <= p[0] < self.w and 0 <= p[1] < self.h
        ]

    def _rebuild_bg(self):
        th = self.theme
        bg = _rgb(th["bg"])
        bg2 = _rgb(th["bg2"])
        panel = _rgb(th["panel"])
        border = _rgb(th["border"])
        text = _rgb(th["text"])
        muted = _rgb(th["muted"])
        accent = _rgb(th["accent"])
        accent2 = _rgb(th["accent2"])
        good = _rgb(th["good"])
        warn = _rgb(th["warn"])
        bad = _rgb(th["bad"])
        gold = _rgb(th["gold"])

        table_bg = _mix(bg2, (34, 21, 15), 0.35)
        table_hi = _mix(table_bg, accent, 0.14)
        candle_bg = _mix(bg, warn, 0.16)
        slot_bg = _mix(panel, bg, 0.40)
        slot_sel = _mix(panel, accent, 0.28)
        stock_fg = _mix((168, 106, 62), accent, 0.25)
        steel_fg = _mix(text, accent2, 0.22)
        brass_fg = _mix(gold, border, 0.22)
        live_bg = _mix(bg, bad, 0.32)
        blank_bg = _mix(bg, accent2, 0.28)
        dark_bg = _mix(bg, (0, 0, 0), 0.25)

        self._pal = {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "table_bg": table_bg, "table_hi": table_hi, "candle_bg": candle_bg,
            "slot_bg": slot_bg, "slot_sel": slot_sel, "stock": stock_fg,
            "steel": steel_fg, "brass": brass_fg, "live_bg": live_bg,
            "blank_bg": blank_bg, "dark_bg": dark_bg,
        }
        self._ansi_fg.clear()
        self._ansi_bg.clear()

        w, h = self.w, self.h
        ch = [[" "] * w for _ in range(h)]
        fg = [[muted] * w for _ in range(h)]
        bg_m = [[bg] * w for _ in range(h)]

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        hud_x = stage_w if wide else w

        # Atmospheric basement cellar backdrop: brick mortar rows on top, candle vignette & wood table
        brick_fg = _mix(bg2, border, 0.22)
        tbl_top = max(12, int(h * 0.30)) if h >= 26 else (max(2, int(h * 0.24)) if h >= 14 else h)
        for r in range(h):
            t_r = r / max(1.0, h - 1)
            row_col = _mix(dark_bg, bg2, 0.35 + 0.45 * t_r)
            for c in range(stage_w):
                bg_m[r][c] = row_col
                if 2 <= r < tbl_top:
                    if r % 2 == 0 and (c + (r * 3)) % 14 == 0:
                        ch[r][c] = "─"
                        fg[r][c] = brick_fg
                    elif r % 2 == 1 and (c + 7) % 14 == 0:
                        ch[r][c] = "│"
                        fg[r][c] = brick_fg

        # Precomputed warm candlelit oval table surface in center of Main Stage
        if h >= 14:
            tbl_bot = min(h - 2, h - 7 if h >= 26 else h - 5)
            tbl_l = 3 if stage_w >= 76 else 1
            tbl_r = stage_w - (4 if stage_w >= 76 else 2)
            cx = (tbl_l + tbl_r) * 0.5
            cy = (tbl_top + tbl_bot) * 0.5
            rx = max(1.0, (tbl_r - tbl_l) * 0.55)
            ry = max(1.0, (tbl_bot - tbl_top) * 0.65)

            for r in range(tbl_top, tbl_bot + 1):
                for c in range(tbl_l, tbl_r + 1):
                    dx = (c - cx) / rx
                    dy = (r - cy) / ry
                    d = dx * dx + dy * dy
                    glow = max(0.0, 1.0 - d * 0.75)
                    tcol = _mix(table_bg, table_hi, glow * 0.75)
                    bg_m[r][c] = tcol
                    if r == tbl_top or r == tbl_bot:
                        ch[r][c] = "═"
                        fg[r][c] = brass_fg
                    elif c == tbl_l or c == tbl_r:
                        ch[r][c] = "║"
                        fg[r][c] = brass_fg
                    elif (r + c * 3) % 19 == 0:
                        ch[r][c] = "·"
                        fg[r][c] = _mix(tcol, border, 0.30)
            # Corners of riveted table
            if tbl_top < h and tbl_l < stage_w and tbl_r < stage_w and tbl_bot < h:
                ch[tbl_top][tbl_l], fg[tbl_top][tbl_l] = "╔", brass_fg
                ch[tbl_top][tbl_r], fg[tbl_top][tbl_r] = "╗", brass_fg
                ch[tbl_bot][tbl_l], fg[tbl_bot][tbl_l] = "╚", brass_fg
                ch[tbl_bot][tbl_r], fg[tbl_bot][tbl_r] = "╝", brass_fg

        # Right Command HUD panel precomputed
        if wide and hud_x < w:
            for r in range(h):
                ch[r][hud_x] = "│"
                fg[r][hud_x] = border
                bg_m[r][hud_x] = panel
                for c in range(hud_x + 1, w):
                    bg_m[r][c] = panel
                    fg[r][c] = text
            # Top header bar fill in HUD
            for c in range(hud_x + 1, w):
                bg_m[0][c] = bg2
            if h > 2:
                for c in range(hud_x + 1, w):
                    ch[2][c] = "─"
                    fg[2][c] = border

        # Stage top strip
        for c in range(stage_w):
            bg_m[0][c] = bg2

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _stage_cfg(self):
        return _STAGES[self.stage_idx]

    def _deal_items(self, count):
        got = []
        for _ in range(count):
            if len(self.items) < 4:
                it = random.choice(_ITEM_POOL)
                self.items.append(it)
                got.append(it)
        for _ in range(max(1, count - 1)):
            if len(self.dealer_items) < 3:
                self.dealer_items.append(random.choice(_ITEM_POOL))
        if self.items:
            self.sel_item = min(self.sel_item, len(self.items) - 1)
        else:
            self.sel_item = 0
        if got:
            self._log(f"LOOT: +{', '.join(got)}", "accent2")

    def _load_magazine(self, fresh_match=False):
        cfg = self._stage_cfg()
        if fresh_match:
            self.max_hp = cfg["hp"]
            self.player_hp = self.max_hp
            self.dealer_hp = self.max_hp
            self.pot = cfg["pot"]
            self.turn = "player"
            self.aim = "dealer"
            self.dealer_aim = "player"
            self.items = []
            self.dealer_items = []
            self.sel_item = 0
            self.dealer_cuffed = False
            self.player_cuffed = False
        lo_n, hi_n = cfg["shells"]
        n = random.randint(lo_n, hi_n)
        live = random.randint(1, max(1, n - 1))
        blank = n - live
        self.preview_shells = [True] * live + [False] * blank
        self.shells = list(self.preview_shells)
        random.shuffle(self.shells)
        self.init_live = live
        self.init_blank = blank
        self.known_top = None
        self.sawed = False
        self._deal_items(cfg["items"])
        self.load_anim_t = 1.05
        self.banner = f"STAGE {cfg['stage']}/3 · LOADED {live} LIVE / {blank} BLANK"
        self.banner_key = "gold"
        self._log(f"CHAMBER LOADED: {live} LIVE / {blank} BLANK", "warn")

    def _restart_run(self):
        self.bankroll = 1000
        self.stage_idx = 0
        self.clears = 0
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.log_lines = []
        self.particles = []
        self.hit_flash_t = 0.0
        self.muzzle_t = 0.0
        self.crash_timer = 0.0
        self.delta_t = 0.0
        self.eject_t = 0.0
        self.show_help = False
        self._log("NEW TABLE SESSION · 1000 CR", "gold")
        self._load_magazine(fresh_match=True)

    def _sparks(self, x, y, count, col0, col1):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.52)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-22.0, 22.0),
                random.uniform(-8.0, 8.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                col0,
                col1,
            ])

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
            self._restart_run()
            self.sfx.play("select")
            return

        if self.load_anim_t > 0:
            if action in ("space", "enter", "action"):
                self.load_anim_t = 0.0
                self.sfx.play("select")
            return

        if self.turn == "flatlined":
            if action in ("space", "enter", "action"):
                self.stage_idx = 0
                self._load_magazine(fresh_match=True)
                self.sfx.play("select")
            return

        if self.turn == "round_end":
            if action == "slow":
                self.bankroll += self.pot
                self.best = max(self.best, self.bankroll)
                self.score = float(self.bankroll)
                self._flash_delta(f"+{self.pot} CR CASHED!", "good")
                self._log(f"CASHED OUT +{self.pot} CR -> {self.bankroll} CR", "good")
                self.stage_idx = 0
                self.sfx.play("win")
                self._load_magazine(fresh_match=True)
            elif action in ("space", "enter", "action", "jump"):
                if self.stage_idx < len(_STAGES) - 1:
                    self.stage_idx += 1
                    self._log(f"DOUBLE OR NOTHING -> STAGE {self.stage_idx + 1}!", "gold")
                    self.sfx.play("boost")
                else:
                    self.bankroll += self.pot
                    self.best = max(self.best, self.bankroll)
                    self.score = float(self.bankroll)
                    self._flash_delta(f"JACKPOT +{self.pot} CR!", "gold")
                    self._log(f"BOSS JACKPOT +{self.pot} CR!", "gold")
                    self.stage_idx = 0
                    self.sfx.play("win")
                self._load_magazine(fresh_match=True)
            return

        if self.turn != "player" or self.wait_t > 0:
            return

        if action == "left":
            self.aim = "self"
            self.sfx.play("select")
        elif action == "right":
            self.aim = "dealer"
            self.sfx.play("select")
        elif action in ("down", "up", "jump"):
            if self.items:
                step = -1 if action in ("up", "jump") else 1
                self.sel_item = (self.sel_item + step) % len(self.items)
                self.sfx.play("select")
        elif action in ("1", "2", "3", "4"):
            idx = int(action) - 1
            if idx < len(self.items):
                self.sel_item = idx
                self._use_player_item()
            else:
                self.banner = f"SLOT {action} IS EMPTY"
                self.banner_key = "muted"
                self.sfx.play("select")
        elif action == "action":
            self._use_player_item()
        elif action in ("space", "enter"):
            self._fire(shooter="player", target=self.aim)
        elif action == "slow":
            if self.stage_idx > 0:
                payout = _STAGES[self.stage_idx - 1]["pot"]
                self.bankroll += payout
                self.best = max(self.best, self.bankroll)
                self.score = float(self.bankroll)
                self._flash_delta(f"+{payout} CR SAFE!", "good")
                self._log(f"WALKED AWAY WITH +{payout} CR", "good")
                self.stage_idx = 0
                self.sfx.play("coin")
                self._load_magazine(fresh_match=True)
            else:
                self.banner = "BEAT STAGE 1 BEFORE CASHING OUT!"
                self.banner_key = "warn"
                self.sfx.play("select")

    def _use_player_item(self):
        if not self.items or not self.shells:
            self.banner = "NO ITEMS TO USE"
            self.banner_key = "muted"
            self.sfx.play("select")
            return
        self.sel_item = min(self.sel_item, len(self.items) - 1)
        it = self.items[self.sel_item]
        if it == "CIGS" and self.player_hp >= self.max_hp:
            self.banner = "CIGS: HP ALREADY FULL!"
            self.banner_key = "muted"
            self.sfx.play("select")
            return
        if it == "CUFFS" and self.dealer_cuffed:
            self.banner = "DEALER ALREADY HANDCUFFED!"
            self.banner_key = "accent"
            self.sfx.play("select")
            return
        if it == "SAW" and self.sawed:
            self.banner = "BARREL ALREADY SAWED (2x DMG)!"
            self.banner_key = "warn"
            self.sfx.play("select")
            return

        self.items.pop(self.sel_item)
        self.sel_item = min(self.sel_item, max(0, len(self.items) - 1))
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w

        if it == "GLASS":
            self.known_top = self.shells[0]
            if self.known_top:
                self.banner = "MAGNIFIER: NEXT SHELL IS LIVE!!"
                self.banner_key = "bad"
                self._log("MAGNIFIER -> TOP SHELL IS LIVE!", "bad")
            else:
                self.banner = "MAGNIFIER: NEXT SHELL IS BLANK"
                self.banner_key = "accent2"
                self._log("MAGNIFIER -> TOP SHELL IS BLANK", "accent2")
            self._flash_delta("PEEKED!", "accent2")
            self.sfx.play("deflect")
        elif it == "SAW":
            self.sawed = True
            self.banner = "HANDSAW: NEXT LIVE SHOT = 2x DAMAGE!"
            self.banner_key = "warn"
            self._flash_delta("2x SAWED!", "warn")
            self._log("SAWED BARREL -> NEXT LIVE = 2 DMG", "warn")
            self._sparks(stage_w * 0.5, self.h * 0.48, 12, self._pal["warn"], self._pal["bad"])
            self.sfx.play("slash")
        elif it == "BEER":
            ej = self.shells.pop(0)
            self.known_top = None
            self.eject_t = 0.55
            self.eject_live = ej
            c0 = self._pal["bad"] if ej else self._pal["accent2"]
            self._sparks(stage_w * 0.5, self.h * 0.50, 12, c0, self._pal["gold"])
            kind = "LIVE" if ej else "BLANK"
            self.banner = f"BEER RACKED -> EJECTED {kind} SHELL!"
            self.banner_key = "bad" if ej else "accent2"
            self._flash_delta(f"EJECT {kind}", "bad" if ej else "accent2")
            self._log(f"BEER EJECTED {kind} SHELL", "bad" if ej else "accent2")
            self.sfx.play("deflect")
            if not self.shells:
                self._load_magazine(fresh_match=False)
        elif it == "CIGS":
            self.player_hp = min(self.max_hp, self.player_hp + 1)
            self._sparks(stage_w * 0.22, self.h * 0.68, 12, self._pal["good"], self._pal["gold"])
            self.banner = f"CIGARETTES: RESTORED +1 HP ({self.player_hp}/{self.max_hp})"
            self.banner_key = "good"
            self._flash_delta("+1 HP HEAL", "good")
            self._log(f"YOU SMOKED CIGS -> +1 HP ({self.player_hp}/{self.max_hp})", "good")
            self.sfx.play("coin")
        elif it == "CUFFS":
            self.dealer_cuffed = True
            self._sparks(stage_w * 0.50, self.h * 0.24, 14, self._pal["accent"], self._pal["accent2"])
            self.banner = "HANDCUFFS LOCKED! DEALER SKIPS NEXT TURN!"
            self.banner_key = "accent"
            self._flash_delta("CUFFED!", "accent")
            self._log("YOU HANDCUFFED THE DEALER!", "accent")
            self.sfx.play("deflect")

    def _fire(self, shooter, target):
        if not self.shells:
            self._load_magazine(fresh_match=False)
            return
        live = self.shells.pop(0)
        self.known_top = None
        dmg = 2 if self.sawed else 1
        self.sawed = False
        self.muzzle_t = 0.34
        self.muzzle_live = live
        self.muzzle_dir = "right" if target == "dealer" else "left"
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w

        if live:
            self.hitstop_t = 0.055
            self.shake_t = 0.32
            self.shake_mag = 1.8
            self.border_flash = 0.32
            self.border_flash_col = 196 if target == "player" else 82
            self.hit_side = target
            self.hit_flash_t = 0.40
            bx = stage_w * (0.24 if target == "player" else 0.76)
            by = self.h * (0.64 if target == "player" else 0.26)
            self._sparks(bx, by, 26, self._pal["gold"], self._pal["bad"])
            self.sfx.play("crash" if target == "player" else "boost")
            if target == "dealer":
                self.dealer_hp = max(0, self.dealer_hp - dmg)
                self.banner = f"BOOM!! LIVE SHELL -> DEALER -{dmg} HP!"
                self.banner_key = "good"
                self._flash_delta(f"DEALER -{dmg} HP!", "good")
                self._log(f"{shooter.upper()} SHOT DEALER: LIVE (-{dmg} HP)", "good")
            else:
                self.player_hp = max(0, self.player_hp - dmg)
                self.banner = f"BOOM!! LIVE SHELL -> YOU TOOK -{dmg} HP!"
                self.banner_key = "bad"
                self._flash_delta(f"YOU -{dmg} HP!", "bad")
                self._log(f"{shooter.upper()} SHOT YOU: LIVE (-{dmg} HP)", "bad")
            next_turn = "dealer" if shooter == "player" else "player"
        else:
            self._sparks(stage_w * 0.5, self.h * 0.48, 8, self._pal["accent2"], self._pal["text"])
            self.sfx.play("select")
            if shooter == target:
                self.banner = f"*CLICK* BLANK! {shooter.upper()} KEEPS TURN!"
                self.banner_key = "accent2"
                self._flash_delta("EXTRA TURN!", "accent2")
                self._log(f"{shooter.upper()} SELF-SHOT: BLANK (+1 TURN)", "accent2")
                next_turn = shooter
            else:
                self.banner = f"*CLICK* BLANK SHELL AT {target.upper()}!"
                self.banner_key = "muted"
                self._log(f"{shooter.upper()} -> {target.upper()}: *CLICK* BLANK", "muted")
                next_turn = "dealer" if shooter == "player" else "player"

        if self.dealer_hp <= 0:
            self.turn = "round_end"
            self.wait_t = 0.25
            self.score = float(self.bankroll + self.pot)
            self.best = max(self.best, self.bankroll + self.pot)
            self.border_flash = 0.38
            self.border_flash_col = 226
            if self.stage_idx < len(_STAGES) - 1:
                nxt_pot = _STAGES[self.stage_idx + 1]["pot"]
                self.banner = f"STAGE {self.stage_idx + 1} CLEARED! [Space] STAGE {self.stage_idx + 2} ({nxt_pot} CR) · [c] CASH {self.pot}"
                self._log(f"DEALER DOWN! POT {self.pot} CR READY", "gold")
            else:
                self.clears += 1
                self.banner = f"FINAL DEALER DEFEATED! JACKPOT +{self.pot} CR! [Space/c] COLLECT"
                self._log(f"FINAL BOSS CLEARED! +{self.pot} CR", "gold")
            self.banner_key = "gold"
            self._flash_delta(f"POT {self.pot} CR!", "gold")
            self.sfx.play("win")
            return

        if self.player_hp <= 0:
            self.bankroll = max(200, self.bankroll - 200)
            self.score = float(self.bankroll)
            self.crash_timer = 0.45
            self.turn = "flatlined"
            self.banner = "FLATLINED (-200 CR)! [Space/Enter] RE-ENTER CELLAR"
            self.banner_key = "bad"
            self._flash_delta("FLATLINED -200", "bad")
            self._log("FLATLINED! LOST STAGE POT (-200 CR)", "bad")
            self.sfx.play("crash")
            return

        if next_turn == "dealer" and self.dealer_cuffed:
            self.dealer_cuffed = False
            next_turn = "player"
            self.banner = "DEALER HANDCUFFED! YOUR TURN AGAIN!"
            self.banner_key = "accent"
            self._log("DEALER SKIPPED TURN (CUFFED)", "accent")
        elif next_turn == "player" and self.player_cuffed:
            self.player_cuffed = False
            next_turn = "dealer"
            self.banner = "YOU ARE CUFFED! DEALER ACTS AGAIN!"
            self.banner_key = "bad"
            self._log("YOUR TURN SKIPPED (CUFFED)", "bad")

        if not self.shells:
            self._load_magazine(fresh_match=False)
        self.turn = next_turn
        self.wait_t = 0.78 if self.turn == "dealer" else 0.16

    def _dealer_ai_step(self):
        if not self.shells:
            self._load_magazine(fresh_match=False)
            return
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem

        if "CIGS" in self.dealer_items and self.dealer_hp < self.max_hp:
            self.dealer_items.remove("CIGS")
            self.dealer_hp = min(self.max_hp, self.dealer_hp + 1)
            self.banner = "DEALER SMOKES CIGS (+1 HP)!"
            self.banner_key = "warn"
            self._log(f"DEALER USED CIGS -> +1 HP ({self.dealer_hp}/{self.max_hp})", "warn")
            self.sfx.play("coin")
            self.wait_t = 0.62
            return

        if "CUFFS" in self.dealer_items and not self.player_cuffed and live_rem >= 1 and len(self.shells) >= 2:
            self.dealer_items.remove("CUFFS")
            self.player_cuffed = True
            self.banner = "DEALER SLAPS HANDCUFFS ON YOU!"
            self.banner_key = "bad"
            self._log("DEALER USED HANDCUFFS ON YOU!", "bad")
            self.sfx.play("deflect")
            self.wait_t = 0.62
            return

        if "GLASS" in self.dealer_items and live_rem > 0 and blank_rem > 0:
            self.dealer_items.remove("GLASS")
            known = self.shells[0]
            self._log("DEALER PEEKED WITH MAGNIFIER...", "warn")
            if known:
                if "SAW" in self.dealer_items and not self.sawed:
                    self.dealer_items.remove("SAW")
                    self.sawed = True
                    self._log("DEALER SAWED THE BARREL (2x)!", "bad")
                    self.sfx.play("slash")
                self.dealer_aim = "player"
                self._fire("dealer", "player")
            else:
                self.dealer_aim = "dealer"
                self._fire("dealer", "dealer")
            return

        if "BEER" in self.dealer_items and live_rem == blank_rem and len(self.shells) > 1:
            self.dealer_items.remove("BEER")
            ej = self.shells.pop(0)
            self.eject_t = 0.55
            self.eject_live = ej
            kind = "LIVE" if ej else "BLANK"
            self.banner = f"DEALER DRINKS BEER -> EJECTED {kind}"
            self.banner_key = "warn"
            self._log(f"DEALER BEER -> EJECTED {kind}", "warn")
            self.sfx.play("deflect")
            self.wait_t = 0.62
            if not self.shells:
                self._load_magazine(fresh_match=False)
            return

        if "SAW" in self.dealer_items and not self.sawed and live_rem >= blank_rem:
            self.dealer_items.remove("SAW")
            self.sawed = True
            self.banner = "DEALER SAWS THE BARREL (2x DMG)!"
            self.banner_key = "bad"
            self._log("DEALER USED HANDSAW -> 2x DMG!", "bad")
            self.sfx.play("slash")
            self.wait_t = 0.58
            return

        if live_rem > blank_rem:
            self.dealer_aim = "player"
            self._fire("dealer", "player")
        elif blank_rem > live_rem:
            self.dealer_aim = "dealer"
            self._fire("dealer", "dealer")
        else:
            tgt = random.choice(("player", "dealer"))
            self.dealer_aim = tgt
            self._fire("dealer", tgt)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.muzzle_t = max(0.0, self.muzzle_t - dt)
        self.hit_flash_t = max(0.0, self.hit_flash_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.eject_t = max(0.0, self.eject_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.particles:
            w, h = self.w, self.h
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles
                if p[5] - dt > 0 and 0 <= p[0] < w and 0 <= p[1] < h
            ]

        if self.load_anim_t > 0:
            self.load_anim_t = max(0.0, self.load_anim_t - dt)
            return

        if self.wait_t > 0:
            self.wait_t = max(0.0, self.wait_t - dt)
            return

        if self.turn == "dealer":
            self._dealer_ai_step()

    def _encode_rows(self, ch_buf, fg_buf, bg_buf, use_color):
        if not use_color:
            return ["".join(row) for row in ch_buf]
        afg = self._ansi_fg
        abg = self._ansi_bg
        rows = []
        for r in range(self.h):
            rch = ch_buf[r]
            rfg = fg_buf[r]
            rbg = bg_buf[r]
            out = []
            cur_fg = None
            cur_bg = None
            for c in range(self.w):
                fg = rfg[c]
                bg = rbg[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg and bg != cur_bg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_fg};{s_bg}m")
                    elif fg != cur_fg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        out.append(f"\x1b[{s_fg}m")
                    elif bg != cur_bg:
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_bg}m")
                    cur_fg = fg
                    cur_bg = bg
                out.append(rch[c])
            out.append("\x1b[0m")
            rows.append("".join(out))
        if len(afg) > 512:
            afg.clear()
        if len(abg) > 512:
            abg.clear()
        return rows

    def render(self, use_color):
        w, h = self.w, self.h
        pal = self._pal
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_buf[r][c] = ch
                fg_buf[r][c] = fg
                if bg is not None:
                    bg_buf[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                r += sh_y
                c += sh_x
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            row_c = ch_buf[r]
            row_f = fg_buf[r]
            row_b = bg_buf[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                row_c[cc] = ch
                row_f[cc] = fg
                if bg is not None:
                    row_b[cc] = bg

        def draw_box(r0, c0, bw, bh, title, bfg, fill_bg, title_fg=None):
            if bw < 2 or bh < 2:
                return
            put_str(r0, c0, "╭" + "─" * (bw - 2) + "╮", bfg, fill_bg)
            for rr in range(r0 + 1, r0 + bh - 1):
                if 0 <= rr < h:
                    put_str(rr, c0, "│" + " " * (bw - 2) + "│", bfg, fill_bg)
            put_str(r0 + bh - 1, c0, "╰" + "─" * (bw - 2) + "╯", bfg, fill_bg)
            if title:
                t_s = f" {title} "[: max(0, bw - 4)]
                put_str(r0, c0 + 2, t_s, title_fg or bfg, fill_bg)

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        mid = stage_w // 2
        cfg = self._stage_cfg()
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem
        p_live = int(round((live_rem / max(1, len(self.shells))) * 100))
        pulse = 0.5 + 0.5 * math.sin(self.t * 5.5)
        flicker = int(self.t * 9.0) % 3

        # Top Stage Bar (Row 0)
        turn_tag = (
            "▸ YOUR TURN" if self.turn == "player"
            else ("▸ DEALER'S TURN..." if self.turn == "dealer"
                  else ("★ STAGE CLEARED" if self.turn == "round_end" else "✕ FLATLINED"))
        )
        t_col = pal["good"] if self.turn == "player" else (pal["bad"] if self.turn in ("dealer", "flatlined") else pal["gold"])
        put_str(0, 2, f"CELLAR TABLE · STAGE {cfg['stage']}/3 ({cfg['tag']})", pal["accent"], pal["bg2"], max_x=stage_w - 1)
        put_str(0, max(2, stage_w - len(turn_tag) - 2), turn_tag, t_col, pal["bg2"], max_x=stage_w - 1)

        # Row 1: Action Banner
        bcol = pal.get(self.banner_key, pal["gold"])
        btxt = self.banner[: max(1, stage_w - 4)]
        put_str(1, max(1, mid - len(btxt) // 2), btxt, bcol, max_x=stage_w - 1)

        # --- MAIN STAGE RENDERING ---
        if h >= 26:
            # LUSH FULL-SCREEN CANDLELIT BASEMENT TABLE (160x40 / 240x56)
            tbl_top = max(12, int(h * 0.30))
            tbl_bot = min(h - 2, h - 7)
            # Twin flickering cellar candles flanking the Dealer portrait symmetrically!
            candle_l = max(5, mid - 25)
            candle_r = min(stage_w - 8, mid + 22)
            flame_ch = ("✦", "▲", "✧")[flicker]
            flame_c = _mix(pal["warn"], pal["gold"], pulse)
            c_top = max(3, tbl_top - 5)
            for cx in (candle_l, candle_r):
                put_str(c_top, cx, f" {flame_ch} ", flame_c, pal["candle_bg"])
                put_str(c_top + 1, cx, "╭┴╮", pal["gold"], pal["candle_bg"])
                put_str(c_top + 2, cx, "│░│", pal["text"], pal["bg2"])
                put_str(c_top + 3, cx, "│░│", pal["muted"], pal["bg2"])
                put_str(c_top + 4, cx, "╰═╯", pal["brass"], pal["bg2"])

            # Dealer Portrait Across Table (Rows 2..9) — opaque clean backdrop behind mask
            dlr_x = mid - len(_DEALER_MASK[0]) // 2
            dlr_hit = self.hit_side == "dealer" and self.hit_flash_t > 0
            dlr_col = pal["text"] if dlr_hit else _mix(pal["bad"], pal["border"], 0.35)
            eye_col = _mix(pal["bad"], pal["gold"], pulse if self.turn == "dealer" else pulse * 0.4)
            for ri, line in enumerate(_DEALER_MASK):
                rr = 2 + ri
                put_str(rr, dlr_x - 1, " " * (len(line) + 2), pal["muted"], pal["dark_bg"])
                for ci, ch in enumerate(line):
                    if ch != " ":
                        if ch == "◉":
                            cc = eye_col
                        elif ch in ("▲", "◢", "◣") and ri == 5:
                            cc = pal["gold"]
                        elif ch in ("╞", "═", "╡"):
                            cc = pal["steel"]
                        else:
                            cc = dlr_col
                        put(rr, dlr_x + ci, ch, cc, pal["dark_bg"], shake=dlr_hit)

            # Dealer HP & Status Plinth (Row 10) & Items (Row 11) strictly above tbl_top!
            dh_full = "♥ " * self.dealer_hp + "· " * (self.max_hp - self.dealer_hp)
            dlr_hdr = f" DEALER [ {dh_full.strip()} ] "
            if self.dealer_cuffed:
                dlr_hdr += "[CUFFED] "
            put_str(10, max(2, mid - len(dlr_hdr) // 2), dlr_hdr, pal["bad"] if self.turn == "dealer" else pal["text"], pal["bg2"], max_x=stage_w - 2)
            if self.dealer_items:
                di_txt = " DEALER GEAR: " + " · ".join(f"[{it}]" for it in self.dealer_items) + " "
                put_str(11, max(2, mid - len(di_txt) // 2), di_txt, pal["muted"], pal["bg2"], max_x=stage_w - 2)

            # Table Center: HUGE Double-Barrel Shotgun + Aim Indicator Brackets!
            gun_r = tbl_top + max(2, (tbl_bot - tbl_top - 10) // 2)
            gun_dir = ("right" if self.aim == "dealer" else "left") if self.turn == "player" else ("left" if self.dealer_aim == "player" else "right")
            if gun_dir == "right":
                g_art = _SHOTGUN_RIGHT_SAW if self.sawed else _SHOTGUN_RIGHT
            else:
                g_art = _SHOTGUN_LEFT_SAW if self.sawed else _SHOTGUN_LEFT
            gw = len(g_art[0])
            gx0 = max(5, mid - gw // 2)

            # Bold Left vs Right Aim Targets on the Table
            aim_self = (self.aim == "self" and self.turn == "player")
            aim_dlr = (self.aim == "dealer" and self.turn == "player")
            put_str(gun_r, 5, "╭─[←] SELF─╮", pal["accent2"] if aim_self else pal["muted"], pal["slot_sel"] if aim_self else pal["table_bg"])
            put_str(gun_r + 1, 5, "│ BLANK=+1 │", pal["accent2"] if aim_self else pal["muted"], pal["slot_sel"] if aim_self else pal["table_bg"])
            put_str(gun_r + 2, 5, "╰──────────╯", pal["accent2"] if aim_self else pal["muted"], pal["slot_sel"] if aim_self else pal["table_bg"])

            rx_box = stage_w - 19
            put_str(gun_r, rx_box, "╭─[→] DEALER─╮", pal["bad"] if aim_dlr else pal["muted"], pal["live_bg"] if aim_dlr else pal["table_bg"])
            put_str(gun_r + 1, rx_box, "│  2x SAWED  │" if self.sawed else "│  ELIMINATE │", pal["warn"] if self.sawed else (pal["gold"] if aim_dlr else pal["muted"]), pal["live_bg"] if aim_dlr else pal["table_bg"])
            put_str(gun_r + 2, rx_box, "╰────────────╯", pal["bad"] if aim_dlr else pal["muted"], pal["live_bg"] if aim_dlr else pal["table_bg"])

            # Render Shotgun Silhouette
            b_col = pal["warn"] if self.sawed else pal["steel"]
            for ri, gl in enumerate(g_art):
                for ci, ch in enumerate(gl):
                    if ch != " ":
                        if ch in ("═", "▶", "◀", "▸", "◂"):
                            c_fg = b_col
                        elif ch == "✦":
                            c_fg = pal["gold"]
                        elif ch in ("╰", "─", "┬", "╯"):
                            c_fg = pal["brass"]
                        else:
                            c_fg = pal["stock"]
                        put(gun_r + ri, gx0 + ci, ch, c_fg, shake=True)

            # Muzzle Flash Explosion
            if self.muzzle_t > 0:
                tip_c = (gx0 + gw + 1) if self.muzzle_dir == "right" else max(4, gx0 - 5)
                if self.muzzle_live:
                    put_str(gun_r + 1, tip_c, "✦▓█▓✦", pal["gold"], pal["live_bg"], shake=True)
                    put_str(gun_r + 2, tip_c, "✧▒█▒✧", pal["bad"], pal["live_bg"], shake=True)
                else:
                    put_str(gun_r + 1, tip_c, "·°*°·", pal["accent2"], shake=True)

            # Visible Shell Chamber Slots Rack (directly below shotgun on table!)
            ch_r = gun_r + 6
            if ch_r + 3 < tbl_bot:
                shuf = self.load_anim_t > 0 and self.load_anim_t < 0.42
                loading = self.load_anim_t > 0
                vis = self.shells if (not loading or shuf) else self.preview_shells
                n_s = max(1, len(vis))
                slot_step = 6
                rack_w = n_s * slot_step + 4
                rx0 = max(6, mid - rack_w // 2)
                lbl = "CHAMBER LOADING..." if loading else f"SHELL CHAMBER ({live_rem} LIVE / {blank_rem} BLANK · {p_live}% LIVE)"
                put_str(ch_r, max(5, mid - len(lbl) // 2), lbl, pal["gold"] if loading else (pal["bad"] if p_live >= 50 else pal["accent2"]), max_x=stage_w - 5)
                for si, is_live in enumerate(vis):
                    sx = rx0 + 2 + si * slot_step
                    show_face = (loading and not shuf) or (si == 0 and self.known_top is not None and not loading)
                    val_live = self.known_top if (si == 0 and self.known_top is not None and not loading) else is_live
                    if show_face and val_live:
                        put_str(ch_r + 1, sx, "╭───╮", pal["bad"], pal["live_bg"])
                        put_str(ch_r + 2, sx, "│▮▮▮│", pal["gold"], pal["live_bg"])
                        put_str(ch_r + 3, sx, "╰───╯", pal["bad"], pal["live_bg"])
                    elif show_face:
                        put_str(ch_r + 1, sx, "╭───╮", pal["accent2"], pal["blank_bg"])
                        put_str(ch_r + 2, sx, "│▯▯▯│", pal["text"], pal["blank_bg"])
                        put_str(ch_r + 3, sx, "╰───╯", pal["accent2"], pal["blank_bg"])
                    else:
                        b_c = pal["gold"] if si == 0 else pal["border"]
                        put_str(ch_r + 1, sx, "╭───╮", b_c, pal["slot_bg"])
                        put_str(ch_r + 2, sx, "│ ? │", pal["accent"] if si == 0 else pal["muted"], pal["slot_bg"])
                        put_str(ch_r + 3, sx, "╰───╯", b_c, pal["slot_bg"])
                if self.eject_t > 0:
                    ej_s = "EJECTED LIVE!" if self.eject_live else "EJECTED BLANK"
                    put_str(ch_r + 2, min(stage_w - len(ej_s) - 5, rx0 + rack_w + 1), ej_s, pal["bad"] if self.eject_live else pal["accent2"])

            # Player HP Bar & Front Tactical Item Cards (Bottom 6 rows of stage)
            tray_top = h - 6
            y_hearts = "♥ " * self.player_hp + "· " * (self.max_hp - self.player_hp)
            you_hdr = f"╞ YOU [ {y_hearts.strip()} ]"
            if self.player_cuffed:
                you_hdr += " · CUFFED!"
            if self.sawed:
                you_hdr += " · 2x SAWED!"
            you_hdr += " ╡"
            put_str(tray_top - 1, max(3, mid - len(you_hdr) // 2), you_hdr, pal["bad"] if (self.hit_side == "player" and self.hit_flash_t > 0) else pal["good"], pal["table_bg"], max_x=stage_w - 3)

            card_w = min(21, max(15, (stage_w - 12) // 4))
            gap = 2
            tot_w = 4 * card_w + 3 * gap
            ix0 = max(2, mid - tot_w // 2)
            for si in range(4):
                cx = ix0 + si * (card_w + gap)
                if si < len(self.items):
                    it = self.items[si]
                    nm, desc, icon, kcol = _ITEM_META[it]
                    is_sel = (si == self.sel_item and self.turn == "player")
                    ic = pal[kcol]
                    bdr = pal["gold"] if is_sel else ic
                    bg_c = pal["slot_sel"] if is_sel else pal["slot_bg"]
                    draw_box(tray_top, cx, card_w, 5, f"[{si + 1}] {it}", bdr, bg_c, pal["gold"] if is_sel else ic)
                    # Crisp 3-row icon on left + description on right!
                    for ir, iline in enumerate(icon):
                        put_str(tray_top + 1 + ir, cx + 2, iline, ic, bg_c, max_x=cx + card_w - 1)
                    if card_w >= 17:
                        put_str(tray_top + 1, cx + 8, nm[: card_w - 9], pal["text"], bg_c, max_x=cx + card_w - 1)
                        put_str(tray_top + 2, cx + 8, desc[: card_w - 9], pal["muted"], bg_c, max_x=cx + card_w - 1)
                        put_str(tray_top + 3, cx + 8, f"KEY [{si + 1}]"[: card_w - 9], pal["gold"] if is_sel else pal["muted"], bg_c, max_x=cx + card_w - 1)
                else:
                    draw_box(tray_top, cx, card_w, 5, f"[{si + 1}] EMPTY", pal["border"], pal["dark_bg"], pal["muted"])
                    put_str(tray_top + 2, cx + max(2, (card_w - 5) // 2), "· · ·", pal["muted"], pal["dark_bg"])

            # Bottom quick fire prompt on row h-1
            if self.turn == "player":
                foot = f"[←/→] AIM ({self.aim.upper()}) · [Space/Enter] FIRE SHOTGUN · [1-4] USE ITEM · [?] HELP"
            elif self.turn == "round_end":
                foot = f"[Space/Enter] NEXT STAGE · [c] CASH OUT {self.pot} CR · [r] RESTART"
            elif self.turn == "flatlined":
                foot = "[Space/Enter] RE-ENTER CELLAR TABLE · [r] RESTART"
            else:
                foot = "DEALER STUDYING THE CHAMBER..."
            put_str(h - 1, max(2, mid - len(foot) // 2), foot[: stage_w - 4], pal["accent"], max_x=stage_w - 2)
        else:
            # COMPACT MODE (80x20 .. 109x25)
            lx, rx = 3, max(40, stage_w - 15)
            put_str(3, lx, f"YOU [{'♥' * self.player_hp}{'·' * (self.max_hp - self.player_hp)}]", pal["good"] if self.turn == "player" else pal["muted"])
            put_str(3, rx, f"DLR [{'♥' * self.dealer_hp}{'·' * (self.max_hp - self.dealer_hp)}]", pal["bad"] if self.turn == "dealer" else pal["muted"], max_x=stage_w - 1)
            for ri, ln in enumerate(_DEALER_COMPACT):
                put_str(4 + ri, rx, ln, pal["bad"], max_x=stage_w - 1)
            put_str(5, lx, "╭───╮", pal["accent2"])
            put_str(6, lx, "│▀═▀│", pal["text"])
            put_str(7, lx, "╰███╯", pal["accent2"])

            gun_dir = ("right" if self.aim == "dealer" else "left") if self.turn == "player" else ("left" if self.dealer_aim == "player" else "right")
            g_art = (_SHOTGUN_MED_R_SAW if self.sawed else _SHOTGUN_MED_R) if gun_dir == "right" else (_SHOTGUN_MED_L_SAW if self.sawed else _SHOTGUN_MED_L)
            gx0 = mid - len(g_art[0]) // 2
            for ri, gl in enumerate(g_art):
                put_str(5 + ri, gx0, gl, pal["warn"] if self.sawed else pal["steel"], shake=True)

            # Chamber slots
            vis = self.shells if (self.load_anim_t <= 0 or self.load_anim_t < 0.42) else self.preview_shells
            sx0 = mid - (len(vis) * 4) // 2
            for si, is_live in enumerate(vis):
                show = (self.load_anim_t > 0.42) or (si == 0 and self.known_top is not None)
                lv = self.known_top if (si == 0 and self.known_top is not None and self.load_anim_t <= 0) else is_live
                tok = ("[▮]" if lv else "[▯]") if show else "[?]"
                col = (pal["bad"] if lv else pal["accent2"]) if show else pal["muted"]
                put_str(10, sx0 + si * 4, tok, col, pal["slot_bg"])

            info = f"AIM: {self.aim.upper()} · {live_rem}L/{blank_rem}B ({p_live}%) · POT {self.pot} CR · BANK {self.bankroll}"
            put_str(12, max(2, mid - len(info) // 2), info[: stage_w - 4], pal["gold"], max_x=stage_w - 2)

            # 4 compact item slots on rows 14..16
            sw = max(12, (stage_w - 10) // 4)
            ix0 = max(2, mid - (4 * sw + 3) // 2)
            for si in range(4):
                sx = ix0 + si * (sw + 1)
                if si < len(self.items):
                    it = self.items[si]
                    is_sel = si == self.sel_item
                    ic = pal[_ITEM_META[it][3]]
                    put_str(14, sx, f"[{si + 1}]{it}".ljust(sw)[:sw], pal["gold"] if is_sel else ic, pal["slot_sel"] if is_sel else pal["slot_bg"])
                    put_str(15, sx, _ITEM_META[it][1][:sw].ljust(sw), pal["muted"], pal["slot_bg"])
                else:
                    put_str(14, sx, f"[{si + 1}] ---".ljust(sw)[:sw], pal["muted"], pal["dark_bg"])
            # Last 2 log events on rows 17..18
            for li, (ltxt, lkey) in enumerate(self.log_lines[-2:]):
                put_str(17 + li, 2, f"› {ltxt}"[: stage_w - 4], pal.get(lkey, pal["muted"]), max_x=stage_w - 2)

        # --- RIGHT COMMAND HUD & PERSISTENT EVENT LOG (wide >= 110) ---
        if wide:
            hx = stage_w + 2
            hw = w - hx - 1
            put_str(0, hx, "BASEMENT LEDGER"[:hw], pal["gold"], pal["bg2"])
            put_str(1, hx, f"STAGE {cfg['stage']}/3 · {cfg['tag']}"[:hw], pal["accent"], pal["panel"])

            # Live Delta Flash Banner
            if self.delta_t > 0:
                dcol = pal.get(self.delta_key, pal["gold"])
                put_str(3, hx, f"★ {self.delta_text}"[:hw].ljust(hw), dcol, pal["slot_sel"])
            else:
                put_str(3, hx, f"TURN: {self.turn.upper()}"[:hw], t_col, pal["panel"])

            put_str(5, hx, f"BANKROLL   {self.bankroll:>7d} CR"[:hw], pal["gold"], pal["panel"])
            put_str(6, hx, f"STAGE POT  {self.pot:>7d} CR"[:hw], pal["good"], pal["panel"])
            put_str(7, hx, f"BEST PEAK  {self.best:>7d} CR"[:hw], pal["text"], pal["panel"])
            put_str(8, hx, f"BOSS WINS  {self.clears:>7d}"[:hw], pal["accent2"], pal["panel"])

            # Stage Ladder
            put_str(10, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(11, hx, "STAKES LADDER"[:hw], pal["accent"], pal["panel"])
            for si, st in enumerate(_STAGES):
                mk = "▸" if si == self.stage_idx else ("✓" if si < self.stage_idx else "·")
                sc = pal["gold"] if si == self.stage_idx else (pal["good"] if si < self.stage_idx else pal["muted"])
                put_str(12 + si, hx, f"{mk} STG {st['stage']}: {st['pot']:>4d} CR ({st['hp']} HP)"[:hw], sc, pal["panel"])

            # Live Risk Meter
            put_str(16, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(17, hx, f"LIVE PROBABILITY: {p_live:3d}%"[:hw], pal["bad"] if p_live >= 50 else pal["accent2"], pal["panel"])
            bw = max(8, hw - 2)
            lf = int(round((p_live / 100.0) * bw))
            put_str(18, hx, ("█" * lf) + ("░" * (bw - lf)), pal["bad"] if p_live >= 50 else pal["accent2"], pal["panel"])
            put_str(19, hx, f"REMAINING: {live_rem} LIVE · {blank_rem} BLANK"[:hw], pal["text"], pal["panel"])
            if self.known_top is not None:
                kt = "MAGNIFIER: NEXT = LIVE!" if self.known_top else "MAGNIFIER: NEXT = BLANK"
                put_str(20, hx, kt[:hw], pal["bad"] if self.known_top else pal["accent2"], pal["panel"])

            # Persistent Event Log (8 lines!)
            log_r = min(h - 11, 22)
            if log_r + 3 < h:
                put_str(log_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(log_r + 1, hx, "TABLE EVENT LOG"[:hw], pal["accent"], pal["panel"])
                max_ev = min(8, h - log_r - 3)
                recent = self.log_lines[-max_ev:]
                for i, (ltxt, lkey) in enumerate(recent):
                    put_str(log_r + 2 + i, hx, f"› {ltxt}"[:hw], pal.get(lkey, pal["text"]), pal["panel"])

        # Particles
        for px, py, _, _, ch, ttl, mttl, c0, c1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _mix(c0, c1, 1.0 - ttl / max(0.01, mttl)))

        # Crisp Centered Help & Symbol Legend Overlay
        if self.show_help:
            ow = min(w - 4, 68)
            oh = min(h - 2, 18)
            ox = (w - ow) // 2
            oy = (h - oh) // 2
            draw_box(oy, ox, ow, oh, "TTY BUCKSHOT · RULES & LEGEND", pal["gold"], pal["panel"], pal["gold"])
            lines = [
                ("GOAL: Eliminate the Masked Dealer across 3 escalating stages.", pal["text"]),
                ("SHOTGUN RULES:", pal["accent"]),
                ("  [▮] LIVE SHELL  -> Deals 1 DMG (2 DMG if Barrel Sawed).", pal["bad"]),
                ("  [▯] BLANK SHELL -> Harmless. Shoot SELF w/ Blank = EXTRA TURN!", pal["accent2"]),
                ("TACTICAL ITEMS (press [1]-[4] to use immediately!):", pal["accent"]),
                ("  GLASS (Magnifier) -> Peek the top shell in chamber.", pal["accent2"]),
                ("  SAW   (Handsaw)   -> Next LIVE shot deals 2x damage.", pal["warn"]),
                ("  BEER  (Stale Beer)-> Rack & eject top shell from chamber.", pal["gold"]),
                ("  CIGS  (Cigarettes)-> Restore +1 HP (up to stage max).", pal["good"]),
                ("  CUFFS (Handcuffs) -> Dealer skips their next turn.", pal["accent"]),
                ("CONTROLS:", pal["accent"]),
                ("  [←/→] Aim SELF / DEALER   [Space/Enter] Fire Shotgun", pal["text"]),
                ("  [1-4] Instant Use Item    [↑/↓] Select + [e] Use", pal["text"]),
                ("  [c/x] Cash Out Pot        [r] Instant Restart", pal["text"]),
                ("Press [?], [Esc], or [Space] to return to the table.", pal["gold"]),
            ]
            for i, (txt, col) in enumerate(lines):
                if oy + 1 + i < oy + oh - 1:
                    put_str(oy + 1 + i, ox + 2, txt[: ow - 4], col, pal["panel"])

        return self._encode_rows(ch_buf, fg_buf, bg_buf, use_color)
