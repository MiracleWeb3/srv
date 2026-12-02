import math
import random
import time

_SENTINEL = object()

_DEFAULT_THEME = {
    "key": "catacombs",
    "name": "CURSED CATACOMBS",
    "bg": (10, 9, 14),
    "bg2": (18, 15, 24),
    "panel": (22, 18, 30),
    "border": (92, 72, 108),
    "text": (240, 234, 244),
    "muted": (136, 124, 154),
    "accent": (96, 232, 250),
    "accent2": (236, 92, 186),
    "good": (98, 236, 152),
    "warn": (248, 196, 78),
    "bad": (246, 76, 102),
    "gold": (252, 216, 102),
}

_DRAFT_POOL = (
    ("blades", "ORBITAL BLADES", "❖", "Orbiting blade +1 (Lv3: Plasma x2)"),
    ("lightning", "CHAIN LIGHTNING", "╱", "Arc hops +1 & faster (Lv3: Storm x2)"),
    ("fireball", "HELLFIRE BOLT", "◉", "Piercing fireball +2 pierce & dmg"),
    ("frost", "GLACIAL NOVA", "◎", "Frost ring slows hordes & chills"),
    ("magnet", "BLOOD MAGNET", "U", "XP magnet +45% & haste +14%"),
    ("aegis", "CURSED AEGIS", "+", "Heal +1 HP, full Shockwave & +150"),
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


class Game:
    V2_KEYS = True
    TITLE = "VAMPIRE SHELL // CATACOMBS"
    CONTROLS = "[←→↑↓/WASD] Движение · [Space/Enter] Shockwave · [1-3] Драфт · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx

        self.best = 0
        self.score = 0.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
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
        self._reset_run(initial=True)

    def _compute_layout(self):
        self.wide = self.w >= 110
        if self.wide:
            self.side_w = max(32, min(48, int(self.w * 0.27)))
            self.ax0 = 1
            self.ax1 = self.w - self.side_w - 2
            self.ay0 = 2
            self.ay1 = self.h - 3
            self.sx0 = self.ax1 + 2
        else:
            self.side_w = 0
            self.ax0 = 1
            self.ax1 = self.w - 2
            self.ay0 = 2
            self.ay1 = self.h - 4
            self.sx0 = self.w
        self.aw = max(20, self.ax1 - self.ax0 + 1)
        self.ah = max(8, self.ay1 - self.ay0 + 1)
        self.orb_ry = max(2.4, min(4.8, self.ah * 0.14))
        self.orb_rx = self.orb_ry * 2.15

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
        old_ax0, old_aw = self.ax0, max(1, self.aw)
        old_ay0, old_ah = self.ay0, max(1, self.ah)
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        self._ansi_cache.clear()
        self._rebuild_bg()

        def remap_x(x):
            rel = (x - old_ax0) / float(old_aw)
            return max(self.ax0 + 2.0, min(self.ax1 - 2.0, self.ax0 + rel * self.aw))

        def remap_y(y):
            rel = (y - old_ay0) / float(old_ah)
            return max(self.ay0 + 1.0, min(self.ay1 - 1.0, self.ay0 + rel * self.ah))

        self.px = remap_x(self.px)
        self.py = remap_y(self.py)
        for e in self.enemies:
            e["x"] = remap_x(e["x"])
            e["y"] = remap_y(e["y"])
        if self.boss is not None:
            self.boss["x"] = remap_x(self.boss["x"])
            self.boss["y"] = remap_y(self.boss["y"])
        for cr in self.crates:
            cr[0] = remap_x(cr[0])
            cr[1] = remap_y(cr[1])
        for pk in self.pickups:
            pk[0] = remap_x(pk[0])
            pk[1] = remap_y(pk[1])
        for g in self.gems:
            g[0] = remap_x(g[0])
            g[1] = remap_y(g[1])
        for fb in self.fireballs:
            fb[0] = remap_x(fb[0])
            fb[1] = remap_y(fb[1])
        for ob in self.enemy_orbs:
            ob[0] = remap_x(ob[0])
            ob[1] = remap_y(ob[1])

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        stone_fg = _lerp_rgb(bg2, border, 0.36)
        tile_fg = _lerp_rgb(bg, border, 0.28)
        wall_bg = _lerp_rgb(bg, bg2, 0.72)

        ch_rows = [[" "] * w for _ in range(h)]
        fg_rows = [[None] * w for _ in range(h)]
        bg_rows = [[bg] * w for _ in range(h)]

        # Row 0: Top bar background
        for c in range(w):
            bg_rows[0][c] = panel
        # Bottom XP rail background
        for c in range(w):
            bg_rows[h - 1][c] = panel
        if not self.wide and h - 2 >= 1:
            for c in range(w):
                bg_rows[h - 2][c] = bg2

        # Catacomb stone floor subtle vertical vignette + carved tile intersections
        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        for r in range(ay0, ay1 + 1):
            frac = (r - ay0) / float(max(1, ay1 - ay0))
            row_col = _lerp_rgb(bg, bg2, 0.18 + 0.28 * abs(frac - 0.5) * 2.0)
            br_row = bg_rows[r]
            for c in range(ax0, ax1 + 1):
                br_row[c] = row_col
            if (r - ay0) % 5 == 2:
                for c in range(ax0 + 4, ax1 - 3, 12):
                    ch_rows[r][c] = "┼"
                    fg_rows[r][c] = tile_fg
            elif (r - ay0) % 5 == 0:
                for c in range(ax0 + 10, ax1 - 3, 12):
                    ch_rows[r][c] = "·"
                    fg_rows[r][c] = tile_fg

        # Gothic Catacomb Outer Frame (row 1 .. ay1+1, col 0 .. ax1+1)
        top_r = ay0 - 1
        bot_r = ay1 + 1
        l_c = ax0 - 1
        r_c = ax1 + 1
        for c in range(l_c, r_c + 1):
            if 0 <= top_r < h:
                ch_rows[top_r][c] = "╔" if c == l_c else ("╗" if c == r_c else ("╦" if c % 16 == 0 else "═"))
                fg_rows[top_r][c] = border
                bg_rows[top_r][c] = wall_bg
            if 0 <= bot_r < h:
                ch_rows[bot_r][c] = "╚" if c == l_c else ("╝" if c == r_c else ("╩" if c % 16 == 0 else "═"))
                fg_rows[bot_r][c] = border
                bg_rows[bot_r][c] = wall_bg
        for r in range(ay0, ay1 + 1):
            ch_rows[r][l_c] = "╠" if (r - ay0) % 8 == 4 else "║"
            fg_rows[r][l_c] = border
            bg_rows[r][l_c] = wall_bg
            ch_rows[r][r_c] = "╣" if (r - ay0) % 8 == 4 else "║"
            fg_rows[r][r_c] = border
            bg_rows[r][r_c] = wall_bg

        # Decorative carved stone alcoves / brazier pedestals near corners inside arena walls
        if self.aw >= 48 and self.ah >= 14:
            for pr in (ay0 + 2, ay1 - 1):
                for pc in (ax0 + 2, ax1 - 2):
                    ch_rows[pr][pc] = "▓"
                    fg_rows[pr][pc] = stone_fg
            # Gothic archway keystone pillars along top & bottom wall edges
            mid_c = (ax0 + ax1) // 2
            for pc in (mid_c - 1, mid_c, mid_c + 1):
                if ax0 < pc < ax1:
                    ch_rows[ay0][pc] = "▀"
                    fg_rows[ay0][pc] = stone_fg
                    ch_rows[ay1][pc] = "▄"
                    fg_rows[ay1][pc] = stone_fg

        # Right Grimoire Sidebar (wide screens)
        if self.wide:
            sx0 = self.sx0
            sw = w - sx0
            for r in range(1, h - 1):
                for c in range(sx0, w):
                    bg_rows[r][c] = panel
                ch_rows[r][sx0] = "│"
                fg_rows[r][sx0] = border
                ch_rows[r][w - 1] = "│"
                fg_rows[r][w - 1] = border
            for c in range(sx0, w):
                ch_rows[1][c] = "╭" if c == sx0 else ("╮" if c == w - 1 else "─")
                fg_rows[1][c] = border
                ch_rows[h - 2][c] = "╰" if c == sx0 else ("╯" if c == w - 1 else "─")
                fg_rows[h - 2][c] = border
            title = " GRIMOIRE // CATACOMBS "
            tx = sx0 + max(2, (sw - len(title)) // 2)
            for i, ch in enumerate(title):
                if sx0 < tx + i < w - 1:
                    ch_rows[1][tx + i] = ch
                    fg_rows[1][tx + i] = th["gold"]

            # Horizontal section dividers inside Grimoire
            div_rows = []
            if h >= 30:
                div_rows = [8, 17, 23]
            elif h >= 22:
                div_rows = [7, 14]
            for dr in div_rows:
                if 3 < dr < h - 4:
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

    def _log(self, text, col_key="text"):
        col = self.theme.get(col_key, self.theme["text"]) if isinstance(col_key, str) else _rgb(col_key)
        self.log_lines.insert(0, (text, col))
        if len(self.log_lines) > 10:
            del self.log_lines[10:]

    def _set_delta(self, key, txt, col):
        self.deltas[key] = [txt, col, 1.35]

    def _reset_run(self, initial=False):
        self.state = "PLAYING"  # PLAYING | DRAFT | GAMEOVER
        self.px = self.ax0 + self.aw * 0.5
        self.py = self.ay0 + self.ah * 0.52
        self.vx = 0.0
        self.vy = 0.0
        self.dir_x = 0.0
        self.dir_y = 0.0
        self.hold_x = 0.0
        self.hold_y = 0.0

        self.max_hp = 4
        self.hp = 4
        self.invuln_t = 1.1
        self.lvl = 1
        self.xp = 0
        self.xp_next = 6
        self.kills = 0
        self.bosses_slain = 0
        self.next_boss_kills = 16
        self.score = 0.0
        self.cause_of_death = ""

        # Weapons & upgrade ranks
        self.ranks = {
            "blades": 1,
            "lightning": 1,
            "fireball": 0,
            "frost": 0,
            "magnet": 0,
            "aegis": 0,
        }
        self.draft_choices = []
        self.draft_cursor = 0

        self.curse_mult = 1
        self.curse_timer = 0.0
        self.orbit_ang = 0.0
        self.bolt_cd = 0.40
        self.bolt_max_cd = 0.72
        self.fireball_cd = 1.0
        self.fireball_max_cd = 1.35
        self.frost_cd = 2.4
        self.frost_max_cd = 3.2
        self.frost_t = 0.0
        self.frost_r = 0.0
        self.frost_origin = (self.px, self.py)

        self.shock_charge = 1.0
        self.shock_r = 0.0
        self.shock_t = 0.0
        self.shock_origin = (self.px, self.py)
        self.shock_deny_t = 0.0
        self.vacuum_t = 0.0

        self.crash_timer = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.border_flash = 0.0
        self.spawn_t = 0.55
        self.crate_cd = 5.0
        self._next_eid = 1

        self.enemies = []
        self.enemy_orbs = []
        self.boss = None
        self.crates = []
        self.pickups = []
        self.fireballs = []
        self.gems = []
        self.arcs = []
        self.particles = []
        self.popups = []
        self.deltas = {}

        # Initial monsters near outer catacomb edges so hero has clear breathing room
        self._spawn_enemy("swarmer", self.ax0 + 4.0, self.ay0 + max(2.0, self.ah * 0.25))
        self._spawn_enemy("swarmer", self.ax1 - 4.0, self.ay1 - max(2.0, self.ah * 0.25))
        self._spawn_enemy("brute", self.ax1 - 5.0, self.ay0 + max(2.0, self.ah * 0.22))
        self.crates.append([self.ax0 + self.aw * 0.22, self.ay0 + self.ah * 0.72, 2])

        self.log_lines = []
        self._log("Entered Cursed Kernel Catacombs", "accent")
        self._log("Orbiting Blades + Chain Lightning armed", "good")
        if not initial:
            self._log("New run started — survive & draft!", "gold")

    def _spawn_enemy(self, kind, x, y):
        eid = self._next_eid
        self._next_eid += 1
        if kind == "brute":
            hp = 4 + self.lvl // 2
            spd = 4.8 + min(2.4, self.lvl * 0.2)
        elif kind == "necro":
            hp = 3 + self.lvl // 3
            spd = 5.5 + min(2.0, self.lvl * 0.18)
        else:
            hp = 1 + (1 if self.lvl >= 6 else 0)
            spd = 8.4 + min(4.5, self.lvl * 0.42)
        self.enemies.append({
            "id": eid,
            "x": float(x),
            "y": float(y),
            "hp": hp,
            "max_hp": hp,
            "kind": kind,
            "spd": spd,
            "chill": 0.0,
            "orb_cd": 0.0,
            "shot_cd": random.uniform(1.6, 2.8),
            "flash": 0.0,
        })

    def _sparks(self, x, y, count, rgb0, rgb1=(110, 32, 72)):
        if len(self.particles) > 120:
            count = max(1, count // 2)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.42)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.5, 6.5),
                random.choice(("✦", "✧", "*", "·", "+")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        px = max(float(self.ax0 + 1), min(float(self.ax1 - len(txt) - 1), float(x)))
        py = max(float(self.ay0 + 1), min(float(self.ay1 - 1), float(y)))
        self.popups.append([px, py, txt, 0.85, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _prepare_draft(self):
        pool = list(_DRAFT_POOL)
        random.shuffle(pool)
        self.draft_choices = pool[:3]
        self.draft_cursor = 0
        self.state = "DRAFT"
        self.border_flash = 0.28
        self.border_flash_col = 82
        self._log(f"LEVEL {self.lvl}! Choose Relic [1] [2] [3]", "gold")

    def _apply_draft(self, idx):
        if not (0 <= idx < len(self.draft_choices)):
            return
        key, name, _icon, _desc = self.draft_choices[idx]
        self.ranks[key] = self.ranks.get(key, 0) + 1
        rk = self.ranks[key]
        self.state = "PLAYING"
        self.invuln_t = max(self.invuln_t, 0.9)
        self.sfx.play("win")
        self._sparks(self.px, self.py, 14, self.theme["gold"], self.theme["accent"])
        if key == "aegis":
            if self.hp < self.max_hp:
                self.hp = min(self.max_hp, self.hp + 1)
                self._set_delta("hp", "+1 HP", self.theme["good"])
            else:
                self.max_hp = min(6, self.max_hp + 1)
                self.hp = self.max_hp
                self._set_delta("hp", "+1 MAX", self.theme["good"])
            self.shock_charge = 1.0
            self.score += 150 * self.curse_mult
            self._set_delta("score", f"+{150 * self.curse_mult}", self.theme["gold"])
            self._log(f"Drafted {name}: +1 HP & Shockwave full!", "good")
            self._popup(self.px - 4, self.py - 1.5, "CURSED AEGIS!", self.theme["good"])
        elif key == "magnet":
            self.vacuum_t = max(self.vacuum_t, 1.2)
            self._log(f"Drafted {name} Lv{rk}: magnet & haste up!", "accent")
            self._popup(self.px - 4, self.py - 1.5, f"MAGNET LV{rk}!", self.theme["accent"])
        elif key == "blades" and rk == 3:
            self._log("EVOLUTION: PLASMA BLADES unlocked (x2 DMG)!", "gold")
            self._popup(self.px - 6, self.py - 1.5, "PLASMA BLADES!", self.theme["gold"])
        elif key == "lightning" and rk == 3:
            self._log("EVOLUTION: STORM ARC unlocked (x2 DMG)!", "accent")
            self._popup(self.px - 5, self.py - 1.5, "STORM ARC!", self.theme["accent"])
        else:
            self._log(f"Drafted {name} Lv{rk}!", "good")
            self._popup(self.px - 4, self.py - 1.5, f"{name[:10]} LV{rk}", self.theme["gold"])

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
            self._reset_run(initial=False)
            return

        self.ever_played = True

        if self.state == "GAMEOVER":
            if action in ("space", "enter", "action"):
                self.sfx.play("select")
                self._reset_run(initial=False)
            return

        if self.state == "DRAFT":
            if action in ("1", "2", "3"):
                self._apply_draft(int(action) - 1)
            elif action == "left":
                self.draft_cursor = (self.draft_cursor - 1) % max(1, len(self.draft_choices))
                self.sfx.play("select")
            elif action == "right":
                self.draft_cursor = (self.draft_cursor + 1) % max(1, len(self.draft_choices))
                self.sfx.play("select")
            elif action in ("space", "enter", "action"):
                self._apply_draft(self.draft_cursor)
            return

        # PLAYING: smooth dt-normalized movement with anti-PTY-stutter hold window
        haste = 1.0 + self.ranks["magnet"] * 0.12
        spd_x = max(30.0, self.aw * 0.42) * haste
        spd_y = max(14.0, self.ah * 0.56) * haste
        if action == "left":
            self.dir_x = -1.0
            self.hold_x = 0.24
            self.vx = -spd_x
        elif action == "right":
            self.dir_x = 1.0
            self.hold_x = 0.24
            self.vx = spd_x
        elif action in ("up", "jump"):
            self.dir_y = -1.0
            self.hold_y = 0.24
            self.vy = -spd_y
        elif action == "down":
            self.dir_y = 1.0
            self.hold_y = 0.24
            self.vy = spd_y
        elif action in ("space", "enter", "action", "slow"):
            self._trigger_shockwave()

    def _spawn_boss(self):
        t_hp = 8 + self.bosses_slain * 3
        c_hp = 20 + self.bosses_slain * 7
        self.boss = {
            "x": float(self.ax1 - 9),
            "y": self.ay0 + self.ah * 0.5,
            "l_hp": t_hp,
            "l_max": t_hp,
            "r_hp": t_hp,
            "r_max": t_hp,
            "c_hp": c_hp,
            "c_max": c_hp,
            "spd": 4.4 + self.bosses_slain * 0.5,
            "ring_cd": 2.6,
            "ring_tele": 0.0,
            "ring_fire": 0.0,
            "ring_r": 0.0,
            "ring_max_r": max(8.0, min(16.0, self.ah * 0.42)),
            "orb_cd": 0.0,
            "flash": 0.0,
        }
        self.border_flash = 0.30
        self.border_flash_col = 196
        self.sfx.play("crash")
        self._log("BOSS: KERNEL TITAN AWAKENS! Break L/R turrets!", "bad")
        self._popup(self.ax0 + self.aw * 0.5 - 8, self.ay0 + 3, "KERNEL TITAN AWAKENS!", self.theme["bad"])

    def _damage_boss(self, hx, hy, dmg, from_orb=False):
        b = self.boss
        if b is None:
            return False
        if from_orb and b["orb_cd"] > 0.0:
            return False
        t_off = 5.0
        hit = False
        if b["l_hp"] > 0 and abs(hx - (b["x"] - t_off)) <= 2.8 and abs(hy - b["y"]) <= 2.0:
            b["l_hp"] = max(0, b["l_hp"] - dmg)
            b["flash"] = 0.14
            hit = True
            self._sparks(hx, hy, 5, self.theme["gold"], self.theme["bad"])
            if b["l_hp"] <= 0:
                pts = 150 * self.curse_mult
                self.score += pts
                self._set_delta("score", f"+{pts}", self.theme["gold"])
                self.gems.append([b["x"] - t_off, b["y"], 3])
                self._shake(0.20, 1.2)
                self._sparks(b["x"] - t_off, b["y"], 14, self.theme["gold"], self.theme["bad"])
                self.sfx.play("coin")
                self._log(f"Titan Left Turret shattered! +{pts}", "gold")
                self._popup(b["x"] - t_off - 4, b["y"] - 2, "L-TURRET DOWN!", self.theme["gold"])
        elif b["r_hp"] > 0 and abs(hx - (b["x"] + t_off)) <= 2.8 and abs(hy - b["y"]) <= 2.0:
            b["r_hp"] = max(0, b["r_hp"] - dmg)
            b["flash"] = 0.14
            hit = True
            self._sparks(hx, hy, 5, self.theme["gold"], self.theme["bad"])
            if b["r_hp"] <= 0:
                pts = 150 * self.curse_mult
                self.score += pts
                self._set_delta("score", f"+{pts}", self.theme["gold"])
                self.gems.append([b["x"] + t_off, b["y"], 3])
                self._shake(0.20, 1.2)
                self._sparks(b["x"] + t_off, b["y"], 14, self.theme["gold"], self.theme["bad"])
                self.sfx.play("coin")
                self._log(f"Titan Right Turret shattered! +{pts}", "gold")
                self._popup(b["x"] + t_off - 4, b["y"] - 2, "R-TURRET DOWN!", self.theme["gold"])
        elif abs(hx - b["x"]) <= 3.6 and abs(hy - b["y"]) <= 2.2:
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            dealt = dmg * (2 if exposed else 1)
            b["c_hp"] = max(0, b["c_hp"] - dealt)
            b["flash"] = 0.14
            hit = True
            self._sparks(hx, hy, 6, self.theme["accent"], self.theme["bad"])
            if b["c_hp"] <= 0:
                self.kills += 1
                self.bosses_slain += 1
                self.next_boss_kills = self.kills + 18 + self.bosses_slain * 4
                pts = 400 * self.curse_mult
                self.score += pts
                self.best = max(self.best, int(self.score))
                self._set_delta("score", f"+{pts}", self.theme["gold"])
                for dx, dy in ((-3, 0), (0, -1), (3, 0), (0, 1)):
                    gx = max(self.ax0 + 2.0, min(self.ax1 - 2.0, b["x"] + dx))
                    gy = max(self.ay0 + 1.0, min(self.ay1 - 1.0, b["y"] + dy))
                    self.gems.append([gx, gy, 3])
                self.pickups.append([b["x"], b["y"], "U", 14.0])
                self.hitstop_t = 0.055
                self._shake(0.30, 1.5)
                self.border_flash = 0.30
                self.border_flash_col = 226
                self._sparks(b["x"], b["y"], 22, self.theme["gold"], self.theme["bad"])
                self.sfx.play("win")
                self._log(f"KERNEL TITAN SLAIN! +{pts} pts & Vacuum drop!", "gold")
                self._popup(b["x"] - 6, b["y"] - 2, f"TITAN +{pts}!", self.theme["gold"])
                self.boss = None
        if hit and from_orb and self.boss is not None:
            self.boss["orb_cd"] = 0.22
        return hit

    def _break_crate(self, crate):
        cx, cy = crate[0], crate[1]
        self._sparks(cx, cy, 10, self.theme["gold"], self.theme["warn"])
        if self.hp < self.max_hp and random.random() < 0.52:
            pkind = "+"
        else:
            pkind = random.choices(["U", "!", "+"], weights=[55, 28, 17])[0]
        self.pickups.append([cx, cy, pkind, 12.0])
        self.sfx.play("coin")
        names = {"U": "Magnet Vacuum", "+": "Blood Chalice", "!": "Curse Overdrive"}
        self._log(f"Relic Crate broken -> {names[pkind]}", "warn")

    def _trigger_shockwave(self):
        if self.shock_charge < 0.99:
            self.shock_deny_t = 0.45
            self.sfx.play("select")
            pct = int(self.shock_charge * 100)
            self._log(f"Shockwave charging ({pct}% — wait for 100%)", "muted")
            self._popup(self.px - 4, self.py - 1.5, f"SHOCK {pct}%", self.theme["muted"])
            return
        self.shock_charge = 0.0
        self.shock_t = 0.44
        self.shock_r = 1.2
        self.shock_origin = (self.px, self.py)
        self.hitstop_t = 0.042
        self._shake(0.24, 1.3)
        self.border_flash = 0.24
        self.border_flash_col = 201
        self.sfx.play("boost")
        self._log("SHOCKWAVE unleashed! Hordes blasted back!", "accent2")
        self._popup(self.px - 4, self.py - 1.5, "SHOCKWAVE!", self.theme["accent2"])

        rad = max(11.0, self.aw * 0.14)
        for e in self.enemies:
            dx = (e["x"] - self.px) * 0.5
            dy = e["y"] - self.py
            d = math.hypot(dx, dy)
            if d < rad:
                e["hp"] -= 2 + self.lvl // 4
                e["flash"] = 0.16
                if d > 0.1:
                    e["x"] = max(self.ax0 + 2.0, min(self.ax1 - 2.0, e["x"] + (dx / d) * 10.0))
                    e["y"] = max(self.ay0 + 1.0, min(self.ay1 - 1.0, e["y"] + (dy / d) * 3.5))
                self._sparks(e["x"], e["y"], 5, self.theme["accent2"], self.theme["accent"])
        # Shockwave clears nearby necro bone orbs too!
        self.enemy_orbs = [ob for ob in self.enemy_orbs if math.hypot((ob[0] - self.px) * 0.5, ob[1] - self.py) >= rad]
        if self.boss is not None:
            if math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py) < rad + 2.0:
                self._damage_boss(self.boss["x"], self.boss["y"], 2)
        for cr in self.crates:
            if math.hypot((cr[0] - self.px) * 0.5, cr[1] - self.py) < rad:
                cr[2] = 0

    @staticmethod
    def _bresenham(x0, y0, x1, y1, max_steps=260):
        pts = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        for _ in range(max_steps):
            pts.append((x, y))
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x += sx
            if e2 <= dx:
                err += dx
                y += sy
        return pts

    def _fire_chain_lightning(self):
        rk = self.ranks["lightning"]
        storm = rk >= 3
        max_hops = min(7, 2 + rk)
        dmg = 2 if storm else 1
        hit_ids = set()
        cx, cy = self.px, self.py
        chain_pts = []
        reach = max(18.0, self.aw * (0.28 if storm else 0.22))
        for _ in range(max_hops):
            best_e = None
            best_d = reach
            for e in self.enemies:
                if e["id"] in hit_ids or e["hp"] <= 0:
                    continue
                d = math.hypot((e["x"] - cx) * 0.5, e["y"] - cy)
                if d < best_d:
                    best_d = d
                    best_e = e
            if best_e is None:
                break
            hit_ids.add(best_e["id"])
            best_e["hp"] -= dmg
            best_e["flash"] = 0.14
            chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(best_e["x"])), int(round(best_e["y"]))))
            self._sparks(best_e["x"], best_e["y"], 4, (220, 255, 255), self.theme["accent"])
            cx, cy = best_e["x"], best_e["y"]
        if self.boss is not None and math.hypot((self.boss["x"] - cx) * 0.5, self.boss["y"] - cy) < reach:
            b = self.boss
            t_off = 5.0
            tx = b["x"] - t_off if b["l_hp"] > 0 else (b["x"] + t_off if b["r_hp"] > 0 else b["x"])
            chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(tx)), int(round(b["y"]))))
            self._damage_boss(tx, b["y"], dmg)
        elif not chain_pts and self.crates:
            cr = self.crates[0]
            if math.hypot((cr[0] - cx) * 0.5, cr[1] - cy) < reach:
                cr[2] -= 1
                chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(cr[0])), int(round(cr[1]))))
        if chain_pts:
            self.arcs.append([chain_pts, 0.18, 0.18, storm])
            self.sfx.play("laser")

    def _fire_piercing_fireball(self):
        tx, ty = None, None
        best_d = 999.0
        for e in self.enemies:
            if e["hp"] > 0:
                d = math.hypot((e["x"] - self.px) * 0.5, e["y"] - self.py)
                if d < best_d:
                    best_d, tx, ty = d, e["x"], e["y"]
        if self.boss is not None:
            d = math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py)
            if d < best_d:
                tx, ty = self.boss["x"], self.boss["y"]
        if tx is None:
            return
        dx, dy = tx - self.px, ty - self.py
        dn = max(0.5, math.hypot(dx * 0.5, dy))
        spd = max(18.0, self.aw * 0.25)
        vx = (dx / dn) * spd
        vy = (dy / dn) * (spd * 0.48)
        rk = self.ranks["fireball"]
        pierces = 2 + rk * 2
        dmg = 2 + (1 if rk >= 3 else 0)
        self.fireballs.append([self.px, self.py, vx, vy, pierces, 2.4, set(), dmg])
        self._sparks(self.px, self.py, 4, self.theme["gold"], self.theme["warn"])

    def _trigger_frost_nova(self):
        rk = self.ranks["frost"]
        self.frost_t = 0.45
        self.frost_r = 1.2
        self.frost_origin = (self.px, self.py)
        rad = max(9.5, self.aw * (0.12 + rk * 0.02))
        hit_any = False
        for e in self.enemies:
            if math.hypot((e["x"] - self.px) * 0.5, e["y"] - self.py) < rad:
                e["hp"] -= 1 + (1 if rk >= 3 else 0)
                e["chill"] = 2.6 + rk * 0.4
                e["flash"] = 0.14
                hit_any = True
        if self.boss is not None and math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py) < rad:
            self._damage_boss(self.boss["x"], self.boss["y"], 1 + (1 if rk >= 3 else 0))
            hit_any = True
        if hit_any:
            self._popup(self.px - 4, self.py - 1.5, "GLACIAL NOVA!", self.theme["accent"])

    def _kill_enemy(self, e):
        self.kills += 1
        self.curse_timer = 4.4
        if self.kills % 6 == 0 and self.curse_mult < 5:
            self.curse_mult += 1
            self._set_delta("curse", f"x{self.curse_mult}!", self.theme["accent2"])
            self._log(f"CURSE escalated to x{self.curse_mult}! (+Score, faster hordes)", "accent2")
        base_pts = 65 if e["kind"] == "brute" else (55 if e["kind"] == "necro" else 25)
        pts = base_pts * self.curse_mult
        self.score += pts
        self._set_delta("score", f"+{pts}", self.theme["gold"])
        val = 2 if e["kind"] in ("brute", "necro") else 1
        self.gems.append([e["x"], e["y"], val])
        self._sparks(e["x"], e["y"], 6, self.theme["warn"], self.theme["bad"])
        if int(self.score) > self.best:
            self.best = int(self.score)

    def _gain_xp(self, amt):
        self.xp += amt
        pts = 15 * amt * self.curse_mult
        self.score += pts
        if int(self.score) > self.best:
            self.best = int(self.score)
        if self.xp >= self.xp_next:
            self.xp -= self.xp_next
            self.lvl += 1
            self.xp_next = 6 + self.lvl * 4
            self.sfx.play("win")
            self._sparks(self.px, self.py, 14, self.theme["good"], self.theme["gold"])
            self._prepare_draft()

    def _take_damage(self, source_name, download_done):
        if self.invuln_t > 0.0 or self.state != "PLAYING":
            return
        self.hp -= 1
        self.invuln_t = 1.15
        self.hitstop_t = 0.050
        self._shake(0.24, 1.3)
        self.border_flash = 0.28
        self.border_flash_col = 196
        self._set_delta("hp", "-1 HP", self.theme["bad"])
        self._sparks(self.px, self.py, 14, self.theme["gold"], self.theme["bad"])
        if self.hp <= 0:
            self.best = max(self.best, int(self.score))
            self.state = "GAMEOVER"
            self.cause_of_death = source_name
            self.crash_timer = 0.50
            self.sfx.play("crash")
            self._log(f"SLAIN by {source_name} at LVL {self.lvl}!", "bad")
        else:
            self.sfx.play("deflect")
            self._log(f"Hit by {source_name}! ({self.hp}/{self.max_hp} HP left)", "bad")
            self._popup(self.px - 3, self.py - 1.5, f"-1 HP ({self.hp})", self.theme["bad"])

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, float(dt)))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shock_deny_t = max(0.0, self.shock_deny_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t <= 0.0:
            self.shake_mag = 0.0

        for k in list(self.deltas.keys()):
            self.deltas[k][2] -= dt
            if self.deltas[k][2] <= 0.0:
                del self.deltas[k]

        if self.show_help or self.state in ("DRAFT", "GAMEOVER"):
            return

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.vacuum_t = max(0.0, self.vacuum_t - dt)

        if self.curse_timer > 0.0:
            self.curse_timer = max(0.0, self.curse_timer - dt)
            if self.curse_timer <= 0.0 and self.curse_mult > 1:
                self.curse_mult -= 1
                self.curse_timer = 3.2 if self.curse_mult > 1 else 0.0
                self._log(f"Curse faded to x{self.curse_mult}", "muted")

        self.shock_charge = min(1.0, self.shock_charge + dt * 0.20)
        if self.shock_t > 0.0:
            self.shock_t = max(0.0, self.shock_t - dt)
            self.shock_r += dt * max(26.0, self.aw * 0.34)
        if self.frost_t > 0.0:
            self.frost_t = max(0.0, self.frost_t - dt)
            self.frost_r += dt * max(22.0, self.aw * 0.28)

        self.orbit_ang += dt * (4.2 + self.ranks["blades"] * 0.55)

        self.arcs = [[a[0], a[1] - dt, a[2], a[3]] for a in self.arcs if a[1] - dt > 0.0]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles
            if p[5] - dt > 0.0 and self.ax0 <= p[0] <= self.ax1 and self.ay0 <= p[1] <= self.ay1
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.4, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0.0
        ]

        # Smooth dt-normalized movement with hold window against PTY key-repeat pause
        haste = 1.0 + self.ranks["magnet"] * 0.12
        spd_x = max(30.0, self.aw * 0.42) * haste
        spd_y = max(14.0, self.ah * 0.56) * haste
        if self.hold_x > 0.0:
            self.hold_x = max(0.0, self.hold_x - dt)
            self.vx = self.dir_x * spd_x
        else:
            self.vx *= math.exp(-dt * 11.0)
        if self.hold_y > 0.0:
            self.hold_y = max(0.0, self.hold_y - dt)
            self.vy = self.dir_y * spd_y
        else:
            self.vy *= math.exp(-dt * 11.0)

        self.px = max(float(self.ax0 + 2), min(float(self.ax1 - 2), self.px + self.vx * dt))
        self.py = max(float(self.ay0 + 1), min(float(self.ay1 - 1), self.py + self.vy * dt))

        # Weapon 1: Orbiting Blades (with per-enemy orb_cd = 0.22s!)
        b_rk = self.ranks["blades"]
        plasma = b_rk >= 3
        num_orbs = min(7, 1 + b_rk)
        orb_dmg = 2 if plasma else 1
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            ox = self.px + self.orb_rx * math.cos(ang)
            oy = self.py + self.orb_ry * math.sin(ang)
            for e in self.enemies:
                if e["hp"] > 0 and e["orb_cd"] <= 0.0 and abs(e["x"] - ox) <= 2.2 and abs(e["y"] - oy) <= 1.15:
                    e["hp"] -= orb_dmg
                    e["orb_cd"] = 0.22
                    e["flash"] = 0.14
                    self._sparks(e["x"], e["y"], 4, self.theme["gold"] if plasma else self.theme["accent"], self.theme["accent2"])
            if self.boss is not None:
                self._damage_boss(ox, oy, orb_dmg, from_orb=True)
            for cr in self.crates:
                if cr[2] > 0 and abs(cr[0] - ox) <= 2.2 and abs(cr[1] - oy) <= 1.1:
                    cr[2] -= 1

        # Weapon 2: Chain Lightning
        self.bolt_max_cd = max(0.28, 0.78 - self.ranks["lightning"] * 0.08)
        self.bolt_cd -= dt
        if self.bolt_cd <= 0.0:
            self._fire_chain_lightning()
            self.bolt_cd = self.bolt_max_cd

        # Weapon 3: Piercing Fireball
        if self.ranks["fireball"] > 0:
            self.fireball_max_cd = max(0.65, 1.45 - self.ranks["fireball"] * 0.14)
            self.fireball_cd -= dt
            if self.fireball_cd <= 0.0:
                self._fire_piercing_fireball()
                self.fireball_cd = self.fireball_max_cd

        # Weapon 4: Glacial Nova
        if self.ranks["frost"] > 0:
            self.frost_max_cd = max(1.9, 3.4 - self.ranks["frost"] * 0.28)
            self.frost_cd -= dt
            if self.frost_cd <= 0.0:
                self._trigger_frost_nova()
                self.frost_cd = self.frost_max_cd

        # Advance Fireballs (tracks unique enemy IDs, not list indices!)
        next_fb = []
        for fb in self.fireballs:
            fb[0] += fb[2] * dt
            fb[1] += fb[3] * dt
            fb[5] -= dt
            if fb[5] <= 0.0 or not (self.ax0 <= fb[0] <= self.ax1 and self.ay0 <= fb[1] <= self.ay1):
                continue
            for e in self.enemies:
                if e["hp"] > 0 and e["id"] not in fb[6] and abs(e["x"] - fb[0]) <= 2.3 and abs(e["y"] - fb[1]) <= 1.2:
                    e["hp"] -= fb[7]
                    e["flash"] = 0.14
                    fb[4] -= 1
                    fb[6].add(e["id"])
                    self._sparks(e["x"], e["y"], 5, self.theme["gold"], self.theme["bad"])
                    if fb[4] <= 0:
                        break
            if fb[4] > 0 and self.boss is not None and self._damage_boss(fb[0], fb[1], fb[7]):
                fb[4] -= 1
            for cr in self.crates:
                if cr[2] > 0 and abs(cr[0] - fb[0]) <= 2.2 and abs(cr[1] - fb[1]) <= 1.1:
                    cr[2] = 0
            if fb[4] > 0:
                next_fb.append(fb)
        self.fireballs = next_fb

        # Advance Necro Bone Orbs
        kept_orbs = []
        for ob in self.enemy_orbs:
            ob[0] += ob[2] * dt
            ob[1] += ob[3] * dt
            ob[4] -= dt
            if ob[4] <= 0.0 or not (self.ax0 <= ob[0] <= self.ax1 and self.ay0 <= ob[1] <= self.ay1):
                continue
            if abs(ob[0] - self.px) <= 1.6 and abs(ob[1] - self.py) <= 0.85:
                self._take_damage("Necro Bone Orb", download_done)
                if self.state != "PLAYING":
                    return
                continue
            kept_orbs.append(ob)
        self.enemy_orbs = kept_orbs

        # Crates
        kept_crates = []
        for cr in self.crates:
            if abs(cr[0] - self.px) <= 2.4 and abs(cr[1] - self.py) <= 1.2:
                cr[2] = 0
            if cr[2] <= 0:
                self._break_crate(cr)
            else:
                kept_crates.append(cr)
        self.crates = kept_crates
        self.crate_cd -= dt
        if self.crate_cd <= 0.0 and len(self.crates) < 2:
            self.crates.append([
                random.uniform(self.ax0 + 5.0, self.ax1 - 5.0),
                random.uniform(self.ay0 + 2.0, self.ay1 - 2.0),
                2,
            ])
            self.crate_cd = random.uniform(7.5, 11.0)

        # Pickups
        kept_pk = []
        for pk in self.pickups:
            pk[3] -= dt
            if pk[3] <= 0.0:
                continue
            if abs(pk[0] - self.px) <= 2.6 and abs(pk[1] - self.py) <= 1.3:
                if pk[2] == "U":
                    self.vacuum_t = 1.8
                    self.border_flash = 0.22
                    self.border_flash_col = 51
                    self.sfx.play("boost")
                    self._log("MAGNET VACUUM! Pulling all XP gems!", "accent")
                    self._popup(self.px - 5, self.py - 1.5, "MAGNET VACUUM!", self.theme["accent"])
                elif pk[2] == "+":
                    if self.hp < self.max_hp:
                        self.hp += 1
                        self._set_delta("hp", "+1 HP", self.theme["good"])
                        self._log("Blood Chalice: healed +1 HP!", "good")
                        self._popup(self.px - 3, self.py - 1.5, "HEAL +1 HP!", self.theme["good"])
                    else:
                        pts = 200 * self.curse_mult
                        self.score += pts
                        self._set_delta("score", f"+{pts}", self.theme["gold"])
                        self._log(f"Full HP Chalice bonus +{pts} pts!", "gold")
                        self._popup(self.px - 4, self.py - 1.5, f"BONUS +{pts}!", self.theme["gold"])
                    self.sfx.play("win")
                else:
                    self.shock_charge = 1.0
                    self.curse_mult = min(5, self.curse_mult + 1)
                    self.curse_timer = 5.5
                    self.border_flash = 0.22
                    self.border_flash_col = 201
                    self.sfx.play("boost")
                    self._set_delta("curse", f"x{self.curse_mult}", self.theme["accent2"])
                    self._log(f"OVERDRIVE! Shockwave FULL & Curse x{self.curse_mult}!", "accent2")
                    self._popup(self.px - 5, self.py - 1.5, f"OVERDRIVE x{self.curse_mult}!", self.theme["accent2"])
                continue
            kept_pk.append(pk)
        self.pickups = kept_pk

        # Enemy movement, necro attacks & deaths
        curse_spd = 1.0 + 0.06 * (self.curse_mult - 1)
        alive = []
        for e in self.enemies:
            if e["hp"] <= 0:
                self._kill_enemy(e)
                continue
            e["chill"] = max(0.0, e["chill"] - dt)
            e["orb_cd"] = max(0.0, e["orb_cd"] - dt)
            e["flash"] = max(0.0, e["flash"] - dt)
            chill_m = 0.42 if e["chill"] > 0.0 else 1.0
            dx = self.px - e["x"]
            dy = self.py - e["y"]
            d = math.hypot(dx * 0.5, dy) + 0.01
            spd = e["spd"] * chill_m * curse_spd
            if e["kind"] == "necro" and d < 12.0:
                # Hover at mid-range and fire dodgeable bone orbs
                e["shot_cd"] -= dt * chill_m
                if e["shot_cd"] <= 0.0 and len(self.enemy_orbs) < 10:
                    e["shot_cd"] = 2.6
                    os_x = (dx / d) * 14.0
                    os_y = (dy / d) * 7.0
                    self.enemy_orbs.append([e["x"], e["y"], os_x, os_y, 3.2])
            else:
                e["x"] = max(self.ax0 + 1.5, min(self.ax1 - 1.5, e["x"] + (dx / d) * spd * dt * 0.85))
                e["y"] = max(self.ay0 + 1.0, min(self.ay1 - 1.0, e["y"] + (dy / d) * spd * dt * 0.48))
            alive.append(e)
        self.enemies = alive

        # Boss Titan update
        if self.boss is not None:
            b = self.boss
            b["orb_cd"] = max(0.0, b["orb_cd"] - dt)
            b["flash"] = max(0.0, b["flash"] - dt)
            if b["ring_tele"] > 0.0:
                b["ring_tele"] = max(0.0, b["ring_tele"] - dt)
                if b["ring_tele"] <= 0.0:
                    b["ring_fire"] = 0.36
                    b["ring_r"] = b["ring_max_r"] * (0.72 if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else 1.0)
                    self._shake(0.18, 1.0)
                    self.sfx.play("laser")
            elif b["ring_fire"] > 0.0:
                b["ring_fire"] = max(0.0, b["ring_fire"] - dt)
            else:
                dx = self.px - b["x"]
                dy = self.py - b["y"]
                d = math.hypot(dx * 0.5, dy) + 0.01
                b["x"] = max(self.ax0 + 7.0, min(self.ax1 - 7.0, b["x"] + (dx / d) * b["spd"] * dt * 0.72))
                b["y"] = max(self.ay0 + 2.5, min(self.ay1 - 2.5, b["y"] + (dy / d) * b["spd"] * dt * 0.42))
                b["ring_cd"] -= dt
                if b["ring_cd"] <= 0.0:
                    b["ring_tele"] = 0.95
                    b["ring_r"] = b["ring_max_r"] * (0.72 if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else 1.0)
                    b["ring_cd"] = 3.6

        # Gems magnet pull
        mag_rad = 999.0 if self.vacuum_t > 0.0 else (9.5 * (1.0 + self.ranks["magnet"] * 0.45))
        pull_x = 68.0 if self.vacuum_t > 0.0 else 28.0
        pull_y = 32.0 if self.vacuum_t > 0.0 else 14.0
        kept_g = []
        for g in self.gems:
            dx = self.px - g[0]
            dy = self.py - g[1]
            d = math.hypot(dx * 0.5, dy)
            if d < mag_rad and d > 0.1:
                g[0] += (dx / d) * pull_x * dt
                g[1] += (dy / d) * pull_y * dt
            if abs(g[0] - self.px) <= 2.1 and abs(g[1] - self.py) <= 1.1:
                self.sfx.play("coin")
                self._gain_xp(g[2])
                if self.state != "PLAYING":
                    kept_g.extend(self.gems[self.gems.index(g) + 1:])
                    break
            else:
                kept_g.append(g)
        self.gems = kept_g
        if self.state != "PLAYING":
            return

        # Fair wave spawning (depends on lvl & curse, NEVER broken by large screen height!)
        max_enemies = min(28, 12 + self.lvl * 2)
        self.spawn_t -= dt
        if self.spawn_t <= 0.0 and len(self.enemies) < max_enemies:
            edge = random.choice(("l", "r", "t", "b"))
            if edge == "l":
                sx, sy = self.ax0 + 1.5, random.uniform(self.ay0 + 1.0, self.ay1 - 1.0)
            elif edge == "r":
                sx, sy = self.ax1 - 1.5, random.uniform(self.ay0 + 1.0, self.ay1 - 1.0)
            elif edge == "t":
                sx, sy = random.uniform(self.ax0 + 3.0, self.ax1 - 3.0), self.ay0 + 1.0
            else:
                sx, sy = random.uniform(self.ax0 + 3.0, self.ax1 - 3.0), self.ay1 - 1.0

            if self.kills >= self.next_boss_kills and self.boss is None:
                self._spawn_boss()
            else:
                roll = random.random()
                if self.lvl >= 2 and roll < 0.18:
                    self._spawn_enemy("necro", sx, sy)
                elif roll < 0.42:
                    self._spawn_enemy("brute", sx, sy)
                else:
                    self._spawn_enemy("swarmer", sx, sy)
            self.spawn_t = max(0.32, 0.92 - self.lvl * 0.055 - (self.curse_mult - 1) * 0.05)

        # Contact & Boss Laser Ring collision
        if self.invuln_t <= 0.0:
            for e in self.enemies:
                if abs(e["x"] - self.px) <= 1.7 and abs(e["y"] - self.py) <= 0.9:
                    nm = {"brute": "Iron Brute", "necro": "Cursed Acolyte", "swarmer": "Catacomb Wraith"}[e["kind"]]
                    self._take_damage(nm, download_done)
                    return
            if self.boss is not None:
                b = self.boss
                if abs(b["x"] - self.px) <= 3.5 and abs(b["y"] - self.py) <= 1.8:
                    self._take_damage("Kernel Titan", download_done)
                    return
                if b["ring_fire"] > 0.0:
                    d_ring = math.hypot((self.px - b["x"]) * 0.5, self.py - b["y"])
                    if abs(d_ring - b["ring_r"] * 0.5) <= 1.25:
                        self._take_damage("Titan Laser Ring", download_done)
                        return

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

        def put_arena_str(r, c, s, fg, bg_ov=None):
            rr = r + sh_y
            if not (ay0 <= rr <= ay1):
                return
            cr = ch_rows[rr]
            fr = fg_rows[rr]
            br = bg_rows[rr]
            base_c = c + sh_x
            for i, ch in enumerate(s):
                cc = base_c + i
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

        def stamp_glow(r0, c0, rgb, rad_r, rad_c, strength=0.35):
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
                        f = (1.0 - d2) * strength
                        br[cc] = _add_rgb(br[cc], rgb, f)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)

        # Flickering gothic corner braziers atop stone pedestals
        if self.aw >= 48 and self.ah >= 14:
            flame_ch = "✦" if int(self.t * 9) % 2 == 0 else "✧"
            flame_col = _lerp_rgb(th["warn"], th["bad"], 0.35 + 0.35 * pulse)
            for br_r in (ay0 + 1, ay1 - 2):
                for br_c in (ax0 + 2, ax1 - 2):
                    put_arena(br_r, br_c, flame_ch, flame_col)

        # Expanding Frost Nova ring
        if self.frost_t > 0.0:
            fx, fy = self.frost_origin
            ff = self.frost_t / 0.45
            fcol = _lerp_rgb(th["border"], th["accent"], ff)
            for ai in range(28):
                a = 2.0 * math.pi * ai / 28.0
                put_arena(int(round(fy + self.frost_r * 0.46 * math.sin(a))), int(round(fx + self.frost_r * math.cos(a))), "◎" if ai % 2 == 0 else "○", fcol)

        # Expanding Shockwave ring
        if self.shock_t > 0.0:
            ox, oy = self.shock_origin
            sf = self.shock_t / 0.44
            scol = _lerp_rgb(th["border"], th["accent2"], sf)
            for ai in range(32):
                a = 2.0 * math.pi * ai / 32.0
                put_arena(int(round(oy + self.shock_r * 0.46 * math.sin(a))), int(round(ox + self.shock_r * math.cos(a))), "○" if sf > 0.4 else "·", scol)

        # Boss Titan Telegraph / Laser Ring
        if self.boss is not None and (self.boss["ring_tele"] > 0.0 or self.boss["ring_fire"] > 0.0):
            b = self.boss
            firing = b["ring_fire"] > 0.0
            r_rad = b["ring_r"]
            steps = 36
            for ai in range(steps):
                if not firing and (ai + int(self.t * 16)) % 2 == 0:
                    continue
                a = 2.0 * math.pi * ai / steps
                rr = int(round(b["y"] + r_rad * 0.48 * math.sin(a)))
                cc = int(round(b["x"] + r_rad * math.cos(a)))
                if firing:
                    put_arena(rr, cc, "◎" if ai % 2 == 0 else "✦", th["bad"])
                else:
                    put_arena(rr, cc, "·", th["warn"])

        # Destructible Relic Crates
        crate_col = _lerp_rgb(th["warn"], th["gold"], pulse)
        for cx, cy, _ in self.crates:
            put_arena_str(int(round(cy)), int(round(cx)) - 1, "[?]", crate_col)

        # Pickups
        for px, py, kind, _ in self.pickups:
            col = th["accent"] if kind == "U" else (th["good"] if kind == "+" else th["accent2"])
            put_arena_str(int(round(py)), int(round(px)) - 1, f"[{kind}]", col)

        # XP Gems
        for gx, gy, val in self.gems:
            col = th["accent"] if self.vacuum_t > 0.0 else (th["gold"] if val > 1 else th["good"])
            put_arena(int(round(gy)), int(round(gx)), "◆" if val > 1 else "◇", col)

        # Chain Lightning / Storm Arc
        for pts, ttl, mttl, storm in self.arcs:
            af = ttl / max(0.01, mttl)
            col = _lerp_rgb(th["accent"], (255, 255, 255), af)
            glyphs = ("╱", "━" if storm else "─", "╲")
            for idx, (lx, ly) in enumerate(pts):
                put_arena(ly, lx, glyphs[idx % 3], col)

        # Piercing Fireballs
        for fb in self.fireballs:
            fr, fc = int(round(fb[1])), int(round(fb[0]))
            put_arena(fr, fc, "◉", th["gold"])
            put_arena(int(round(fb[1] - fb[3] * 0.08)), int(round(fb[0] - fb[2] * 0.08)), "✦", th["warn"])

        # Necro Bone Orbs
        for ob in self.enemy_orbs:
            put_arena(int(round(ob[1])), int(round(ob[0])), "●", th["accent2"])

        # Distinct Monster Silhouettes
        wide_spr = self.aw >= 70
        for e in self.enemies:
            r, c = int(round(e["y"])), int(round(e["x"]))
            chilled = e["chill"] > 0.0
            if e["flash"] > 0.0:
                col = (255, 255, 255)
            elif chilled:
                col = th["accent"]
            elif e["kind"] == "brute":
                col = th["warn"]
            elif e["kind"] == "necro":
                col = th["accent2"]
            else:
                col = th["bad"]

            if e["kind"] == "brute":
                if wide_spr:
                    body = "[█▓█]" if e["hp"] > e["max_hp"] * 0.5 else "[▓▒▓]"
                    put_arena_str(r, c - 2, body, col)
                    if e["hp"] < e["max_hp"]:
                        pips = "▪" * max(1, min(3, e["hp"]))
                        put_arena_str(r - 1, c - 1, pips, th["gold"])
                else:
                    put_arena_str(r, c - 1, "▓█▓" if e["hp"] > 1 else "▒▓▒", col)
            elif e["kind"] == "necro":
                put_arena_str(r, c - 1, "╱❖╲" if pulse > 0.5 else "╲❖╱", col)
            else:
                if wide_spr:
                    put_arena_str(r, c - 1, "‹v›" if pulse > 0.5 else "‹▾›", col)
                else:
                    put_arena(r, c, "v" if pulse > 0.5 else "▾", col)

        # Multi-part Gothic Kernel Titan Boss
        if self.boss is not None:
            b = self.boss
            br, bc = int(round(b["y"])), int(round(b["x"]))
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            core_c = (255, 255, 255) if b["flash"] > 0.0 else _lerp_rgb(th["gold"] if exposed else th["bad"], (255, 255, 255), pulse * 0.4)
            stamp_glow(br, bc, th["bad"], 3, 7, 0.34)
            put_arena_str(br - 2, bc - 3, "╭═◢╬◣═╮", th["bad"])
            put_arena_str(br - 1, bc - 3, "║▓╬╦╬▓║", th["warn"])
            put_arena_str(br, bc - 3, "╠╬═◉═╬╣", core_c)
            put_arena_str(br + 1, bc - 3, "║▓╬╩╬▓║", th["warn"])
            put_arena_str(br + 2, bc - 3, "╰═◥╬◤═╯", th["bad"])
            if b["l_hp"] > 0:
                put_arena_str(br, bc - 6, "◄╬═", th["gold"])
            else:
                put_arena_str(br, bc - 5, "✕·", th["muted"])
            if b["r_hp"] > 0:
                put_arena_str(br, bc + 4, "═╬►", th["gold"])
            else:
                put_arena_str(br, bc + 4, "·✕", th["muted"])
            # Compact boss HP strip directly above Titan
            cf = int(round((b["c_hp"] / float(max(1, b["c_max"]))) * 6))
            lf = "◄" if b["l_hp"] > 0 else "·"
            rf = "►" if b["r_hp"] > 0 else "·"
            tag = f"{lf}[{'█' * cf}{'░' * (6 - cf)}]{rf}"
            put_arena_str(br - 3, bc - len(tag) // 2, tag, th["gold"] if exposed else th["bad"])

        # Orbiting Runic / Plasma Blades
        b_rk = self.ranks["blades"]
        plasma = b_rk >= 3
        num_orbs = min(7, 1 + b_rk)
        orb_col = th["gold"] if plasma else th["accent"]
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            oc = int(round(self.px + self.orb_rx * math.cos(ang)))
            orr = int(round(self.py + self.orb_ry * math.sin(ang)))
            put_arena_str(orr, oc - 1, "✧❖✧" if plasma else "‹◈›", orb_col)

        # Particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put_arena(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Bold Hero Sprite + Runic Aura
        pr, pc = int(round(self.py)), int(round(self.px))
        aura = th["accent2"] if self.curse_mult >= 3 else th["accent"]
        stamp_glow(pr, pc, aura, 2, 5, 0.30 + 0.08 * pulse)
        if self.state == "GAMEOVER":
            put_arena_str(pr, pc - 1, "✦✕✦", th["bad"])
        else:
            blink = self.invuln_t > 0.0 and int(self.t * 16) % 2 == 1
            h_col = th["bad"] if blink else (255, 255, 255)
            put_arena(pr, pc - 1, "‹", aura)
            put_arena(pr, pc, "@", h_col)
            put_arena(pr, pc + 1, "›", aura)
            if self.ah >= 14:
                put_arena(pr - 1, pc, "ˆ", aura)
                put_arena(pr + 1, pc, "ˬ", aura)

        # Floating combat popups (clamped inside arena)
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(ay0, min(ay1, int(round(py))))
            ci = max(ax0, min(ax1 - len(txt), int(round(px))))
            col = _lerp_rgb(th["muted"], rgb, min(1.0, ttl * 2.0))
            put_arena_str(ri, ci, txt, col)

        # Row 0: Top HUD Bar
        hearts = ("♥" * self.hp) + ("·" * max(0, self.max_hp - self.hp))
        shk_s = "SHOCK READY!" if self.shock_charge >= 0.99 else f"SHOCK {int(self.shock_charge * 100):2d}%"
        shk_c = th["bad"] if self.shock_deny_t > 0.0 else (th["accent2"] if self.shock_charge >= 0.99 else th["muted"])
        put_ui(0, 1, hearts, th["bad"])
        c_pos = 1 + len(hearts) + 2
        lvl_s = f"LVL {self.lvl}"
        put_ui(0, c_pos, lvl_s, th["good"])
        c_pos += len(lvl_s) + 2
        put_ui(0, c_pos, f"[{shk_s}]", shk_c)
        c_pos += len(shk_s) + 4
        if self.curse_mult > 1 and c_pos + 12 < w - 28:
            put_ui(0, c_pos, f"CURSE x{self.curse_mult} ({self.curse_timer:.1f}s)", th["accent2"])

        right_s = f"KILLS {self.kills}  ·  SCORE {int(self.score):06d}  ·  BEST {self.best:06d}"
        put_ui(0, max(c_pos + 2, w - len(right_s) - 1), right_s, th["gold"])

        # Right Grimoire Sidebar (wide) OR Compact Log Strip (narrow)
        if self.wide:
            sx = self.sx0 + 2
            sw = w - sx - 2
            # Section 1: Hero & Curse Status
            put_ui(2, sx, "CURSED KERNEL CATACOMBS", th["accent"])
            hp_d = self.deltas.get("hp")
            hp_txt = f"HP    : {hearts} ({self.hp}/{self.max_hp})" + (f" {hp_d[0]}" if hp_d else "")
            put_ui(3, sx, hp_txt[:sw], th["bad"] if self.hp <= 1 else th["text"])
            sc_d = self.deltas.get("score")
            sc_txt = f"SCORE : {int(self.score):06d}" + (f" {sc_d[0]}" if sc_d else "")
            put_ui(4, sx, sc_txt[:sw], th["gold"])
            cu_d = self.deltas.get("curse")
            cu_txt = f"CURSE : x{self.curse_mult}  ({self.curse_timer:3.1f}s)" + (f" {cu_d[0]}" if cu_d else "")
            put_ui(5, sx, cu_txt[:sw], th["accent2"] if self.curse_mult > 1 else th["muted"])
            # Shockwave meter
            gw = max(8, min(18, sw - 12))
            sf = int(round(self.shock_charge * gw))
            put_ui(6, sx, f"SHOCK : [{'█' * sf}{'░' * (gw - sf)}] {int(self.shock_charge * 100):3d}%"[:sw], shk_c)
            put_ui(7, sx, f"TITAN : in {max(0, self.next_boss_kills - self.kills)} kills"[:sw] if self.boss is None else "TITAN : ACTIVE ON FLOOR!"[:sw], th["bad"] if self.boss else th["muted"])

            # Section 2: Arsenal & Cooldowns
            ar_top = 9 if h >= 30 else 8
            if ar_top + 6 < h - 3:
                put_ui(ar_top, sx, "ARSENAL & EVOLUTIONS", th["gold"])
                b_lbl = "PLASMA BLADES" if self.ranks["blades"] >= 3 else "ORBIT BLADES "
                l_lbl = "STORM ARC    " if self.ranks["lightning"] >= 3 else "CHAIN LIGHTN "
                f_lbl = "HELLFIRE BOLT"
                i_lbl = "GLACIAL NOVA "
                bw = max(6, min(10, sw - 21))

                def cd_bar(rem, mx):
                    p = 1.0 - max(0.0, min(1.0, rem / max(0.05, mx)))
                    n = int(round(p * bw))
                    return "▓" * n + "░" * (bw - n)

                put_ui(ar_top + 1, sx, f"❖ {b_lbl} Lv{self.ranks['blades']} [ACTIVE]"[:sw], th["gold"] if plasma else th["accent"])
                put_ui(ar_top + 2, sx, f"╱ {l_lbl} Lv{self.ranks['lightning']} [{cd_bar(self.bolt_cd, self.bolt_max_cd)}]"[:sw], th["accent"])
                if self.ranks["fireball"] > 0:
                    put_ui(ar_top + 3, sx, f"◉ {f_lbl} Lv{self.ranks['fireball']} [{cd_bar(self.fireball_cd, self.fireball_max_cd)}]"[:sw], th["warn"])
                else:
                    put_ui(ar_top + 3, sx, f"◉ {f_lbl} -- [DRAFT]"[:sw], th["muted"])
                if self.ranks["frost"] > 0:
                    put_ui(ar_top + 4, sx, f"◎ {i_lbl} Lv{self.ranks['frost']} [{cd_bar(self.frost_cd, self.frost_max_cd)}]"[:sw], th["accent"])
                else:
                    put_ui(ar_top + 4, sx, f"◎ {i_lbl} -- [DRAFT]"[:sw], th["muted"])
                put_ui(ar_top + 5, sx, f"U BLOOD MAGNET  Lv{self.ranks['magnet']}  +AEGIS Lv{self.ranks['aegis']}"[:sw], th["good"])

            # Section 3: Boss Telemetry (if tall)
            log_top = 18 if h >= 30 else 15
            if h >= 30:
                put_ui(18, sx, "BOSS & CATACOMB INTEL", th["gold"])
                if self.boss is not None:
                    b = self.boss
                    c_pct = int(round(100 * b["c_hp"] / float(max(1, b["c_max"]))))
                    put_ui(19, sx, f"CORE  : {b['c_hp']}/{b['c_max']} ({c_pct}%)"[:sw], th["bad"])
                    put_ui(20, sx, f"TURRET: L={b['l_hp']}/{b['l_max']}  R={b['r_hp']}/{b['r_max']}"[:sw], th["gold"])
                    exp = "CORE EXPOSED (x2 DMG!)" if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else "Destroy turrets for x2 dmg"
                    put_ui(21, sx, exp[:sw], th["good"] if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else th["muted"])
                else:
                    put_ui(19, sx, f"HORDES: {len(self.enemies):2d} active · {len(self.gems):2d} gems"[:sw], th["text"])
                    put_ui(20, sx, "CRATES: [?] -> [U]Vac [+]HP [!]OD"[:sw], th["warn"])
                    put_ui(21, sx, "KEYS  : [Space] Shockwave [?] Help"[:sw], th["muted"])
                log_top = 24

            # Section 4: Persistent Event Log
            if log_top < h - 3:
                put_ui(log_top, sx, "CHRONICLE LOG", th["gold"])
                avail = max(1, (h - 2) - (log_top + 1))
                for li, (ltxt, lcol) in enumerate(self.log_lines[:avail]):
                    col = lcol if li == 0 else _lerp_rgb(th["muted"], lcol, max(0.35, 1.0 - li * 0.14))
                    prefix = "▸ " if li == 0 else "  "
                    put_ui(log_top + 1 + li, sx, (prefix + ltxt)[:sw], col)
        else:
            # Compact bottom combat log line on narrow screens
            if self.log_lines:
                ltxt, lcol = self.log_lines[0]
                put_ui(h - 2, 1, f"▸ {ltxt}"[: w - 2], lcol)

        # Row h-1: Visible XP Progress Bar (guaranteed inside h!)
        xp_label = f" LVL {self.lvl} XP {self.xp}/{self.xp_next} "
        xp_hint = " NEXT: DRAFT [1-3] "
        bar_w = max(8, w - len(xp_label) - len(xp_hint) - 2)
        xp_fill = max(0, min(bar_w, int(round((self.xp / float(max(1, self.xp_next))) * bar_w))))
        xp_col = th["accent2"] if self.curse_mult >= 3 else th["good"]
        put_ui(h - 1, 0, xp_label, th["gold"])
        put_ui(h - 1, len(xp_label), "━" * xp_fill, xp_col)
        put_ui(h - 1, len(xp_label) + xp_fill, "─" * (bar_w - xp_fill), th["muted"])
        put_ui(h - 1, w - len(xp_hint), xp_hint, th["accent"])

        # Modal Overlay: LEVEL-UP DRAFT CARDS
        if self.state == "DRAFT" and self.draft_choices:
            self._draw_draft_overlay(ch_rows, fg_rows, bg_rows)

        # Modal Overlay: GAME OVER SUMMARY
        if self.state == "GAMEOVER":
            self._draw_gameover_overlay(ch_rows, fg_rows, bg_rows)

        # Modal Overlay: [?] HELP & SYMBOL LEGEND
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

    def _draw_draft_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.aw - 2 if self.wide else self.w - 4, 78)
        bh = min(self.h - 4, 13)
        cx = (self.ax0 + self.ax1) // 2 if self.wide else self.w // 2
        c0 = max(1, cx - bw // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, f"LEVEL {self.lvl} — CHOOSE A GRIMOIRE RELIC", th["gold"], th["panel"])
        self._put_box_line(ch_rows, fg_rows, r0 + 2, c0 + 3, "Press [1], [2], [3] or [←/→] + [Space/Enter] to claim:"[: bw - 6], th["muted"])
        card_w = max(18, (bw - 8) // 3)
        for idx, (key, name, icon, desc) in enumerate(self.draft_choices):
            sel = idx == self.draft_cursor
            cx0 = c0 + 2 + idx * (card_w + 2)
            cb_col = th["gold"] if sel else th["border"]
            c_bg = _lerp_rgb(th["panel"], th["bg2"], 0.55) if sel else th["bg"]
            self._draw_box(ch_rows, fg_rows, bg_rows, r0 + 4, cx0, min(7, bh - 5), card_w, f"[{idx + 1}]", cb_col, c_bg)
            rk = self.ranks.get(key, 0)
            self._put_box_line(ch_rows, fg_rows, r0 + 5, cx0 + 2, f"{icon} {name}"[: card_w - 4], th["gold"] if sel else th["accent"])
            self._put_box_line(ch_rows, fg_rows, r0 + 6, cx0 + 2, f"Lv {rk} -> Lv {rk + 1}"[: card_w - 4], th["good"])
            # Wrap desc onto 2 lines
            d1 = desc[: card_w - 4]
            d2 = desc[card_w - 4: (card_w - 4) * 2]
            self._put_box_line(ch_rows, fg_rows, r0 + 7, cx0 + 2, d1, th["text"])
            if d2 and r0 + 8 < r0 + bh - 2:
                self._put_box_line(ch_rows, fg_rows, r0 + 8, cx0 + 2, d2, th["muted"])

    def _draw_gameover_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 54)
        bh = min(self.h - 4, 12)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "CATACOMB FALLEN // GAME OVER", th["bad"], th["panel"])
        lines = [
            (f"Slain by   : {self.cause_of_death}", th["bad"]),
            (f"Final Score: {int(self.score):06d}   (Best: {self.best:06d})", th["gold"]),
            (f"Level      : {self.lvl}   Kills: {self.kills}   Titans: {self.bosses_slain}", th["text"]),
            (f"Arsenal    : Blades Lv{self.ranks['blades']}  Arc Lv{self.ranks['lightning']}  Fire Lv{self.ranks['fireball']}  Ice Lv{self.ranks['frost']}", th["accent"]),
            ("", th["text"]),
            ("Press [r] or [Space] to descend again!", th["good"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _draw_help_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 68)
        bh = min(self.h - 2, 17)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "VAMPIRE SHELL // CATACOMBS LEGEND", th["accent"], th["panel"])
        lines = [
            ("GOAL: Survive kernel hordes, gather XP gems, draft relics!", th["gold"]),
            ("CONTROLS:", th["accent"]),
            ("  [Arrows/WASD/hjkl] Move   [Space/Enter] Shockwave Blast", th["text"]),
            ("  [1/2/3] Pick Level-Up Card   [r] Restart   [?] Close Help", th["text"]),
            ("ENTITIES & PICKUPS:", th["accent"]),
            ("  ‹@› Hero   ‹◈›/✧❖✧ Orbiting Blades   ╱─╲ Chain Lightning", th["good"]),
            ("  ‹v› Wraith   [█▓█] Iron Brute   ╱❖╲ Necro (fires ● orbs)", th["bad"]),
            ("  ◄[████]► Kernel Titan Boss (break L/R turrets for x2 dmg!)", th["warn"]),
            ("  ◇/◆ XP Gems   [?] Crate -> [U]Vacuum [+]Heal [!]Overdrive", th["gold"]),
            ("CURSE xN: Every 6 kills boosts Score xN & enemy speed.", th["accent2"]),
            ("Press [?], [Esc], or [Space] to return to combat.", th["muted"]),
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
