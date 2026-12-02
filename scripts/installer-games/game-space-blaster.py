import math
import random
import time


_SENTINEL = object()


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


def _blend_bg(base, tint, alpha):
    if alpha <= 0.0:
        return base
    if alpha >= 1.0:
        return tint
    return (
        _clamp(base[0] + (tint[0] - base[0]) * alpha),
        _clamp(base[1] + (tint[1] - base[1]) * alpha),
        _clamp(base[2] + (tint[2] - base[2]) * alpha),
    )


def _add_rgb(base, add, scale):
    return (
        _clamp(base[0] + add[0] * scale),
        _clamp(base[1] + add[1] * scale),
        _clamp(base[2] + add[2] * scale),
    )


DEFAULT_THEME = {
    "key": "sector9",
    "name": "DEEP SECTOR 9",
    "bg": (6, 8, 18),
    "bg2": (12, 16, 34),
    "panel": (12, 15, 30),
    "border": (52, 86, 138),
    "text": (236, 245, 255),
    "muted": (122, 144, 182),
    "accent": (64, 238, 255),
    "accent2": (248, 78, 212),
    "good": (92, 248, 158),
    "warn": (255, 192, 68),
    "bad": (255, 58, 92),
    "gold": (255, 228, 90),
}


class Game:
    V2_KEYS = True
    TITLE = "SPACE BLASTER"
    CONTROLS = "[←→↑↓/WASD] Полёт · [Space/Enter] Нова-Луч/Залп · [1-3] Ведомые · [X] Ракеты · [r] Рестарт · [?] Легенда"

    FORMATIONS = (
        ("TIGHT FOCUS", 4.5, 0.8),
        ("WIDE SPREAD", 9.0, 0.4),
        ("FLANK GUARD", 6.5, -1.2),
    )

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}

        self.best = 0
        self.score = 0.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.border_flash_rgb = self.theme["accent"]
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.ship_x = 0.0
        self.ship_y = 0.0
        self.ship_vx = 0.0
        self.ship_vy = 0.0
        self.move_dir_x = 0
        self.move_dir_y = 0
        self.move_hold_x = 0.0
        self.move_hold_y = 0.0

        self.formation_idx = 0
        self.wing_l_x = 0.0
        self.wing_l_y = 0.0
        self.wing_r_x = 0.0
        self.wing_r_y = 0.0

        self.fire_cd = 0.0
        self.manual_fire_cd = 0.0
        self.missile_cd = 0.0
        self.manual_missile_cd = 0.0
        self.nova_charge = 1.0
        self.nova_ready_notified = True
        self.nova_beam_t = 0.0
        self.nova_tick_cd = 0.0
        self.nova_sweep_y = 0.0

        self.shield = True
        self.spread_t = 0.0
        self.spread_max_t = 8.0
        self.missile_t = 0.0
        self.missile_max_t = 8.5

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.kills = 0
        self.wave = 1
        self.t = 0.0
        self.spawn_t = 0.8
        self.next_boss_kills = 10
        self.bosses_slain = 0
        self.score_delta_txt = ""
        self.score_delta_t = 0.0
        self.score_delta_rgb = self.theme["gold"]

        # shots: [x, y, vx, vy, is_wing]
        self.shots = []
        # missiles: [x, y, vx, vy, ttl]
        self.missiles = []
        # e_shots: [x, y, vx, vy]
        self.e_shots = []
        # powerups: [x, y, kind]  "W" | "S" | "M"
        self.powerups = []
        # enemies: [x, y, vx, vy, kind, hp, max_hp, shoot_cd, aux_t, state, flash_t]
        self.enemies = []
        self.boss = None
        self.particles = []
        self.popups = []
        self.stars = []

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self._compute_layout()
        self._build_stars()
        self._rebuild_bg()
        self._log("DEEP SECTOR 9 ARMADA DETECTED!", self.theme["accent"])
        self._log("[1-3] WINGMEN · [SPACE] NOVA BEAM", self.theme["gold"])
        self._reset_run()

    def _compute_layout(self):
        self.wide = self.w >= 110
        if self.wide:
            self.stage_w = max(72, int(self.w * 0.72))
            self.hud_x = self.stage_w + 1
            self.hud_w = self.w - self.hud_x
        else:
            self.stage_w = self.w
            self.hud_x = self.w
            self.hud_w = 0

        if self.wide and self.h >= 24:
            self.floor_r = self.h - 3
        else:
            self.floor_r = self.h - 2
        self.play_top = 2 if self.wide else 1
        self.play_bot = self.floor_r - 1
        self.min_ship_y = max(float(self.play_top + 4), float(int(self.floor_r * 0.36)))
        self.hero_tall = self.h >= 22

    def _build_stars(self):
        cnt = max(24, min(140, (self.stage_w * self.floor_r) // 58))
        rng = random.Random(9009 + self.stage_w + self.h)
        self.stars = [
            (
                rng.uniform(1, max(2, self.stage_w - 2)),
                rng.uniform(self.play_top, max(self.play_top + 1, self.play_bot)),
                rng.choice((1.4, 3.0, 5.2)),
                rng.choice(("·", "·", "∙", "✦")),
                rng.choice(((100, 140, 210), (185, 145, 225), (225, 195, 130), (115, 200, 230))),
                rng.uniform(0.0, 6.28),
            )
            for _ in range(cnt)
        ]

    def _log(self, msg, rgb=None):
        col = rgb if rgb is not None else self.theme["text"]
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_score(self, txt, rgb):
        self.score_delta_txt = txt
        self.score_delta_t = 1.25
        self.score_delta_rgb = rgb

    def _set_border_flash(self, dur, rgb, col256=51):
        self.border_flash = max(self.border_flash, dur)
        self.border_flash_rgb = rgb
        self.border_flash_col = col256

    def set_theme(self, theme):
        if isinstance(theme, dict):
            merged = dict(DEFAULT_THEME)
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v[0], v[1], v[2])
                else:
                    merged[k] = v
            self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        old_sw = max(1.0, float(self.stage_w))
        old_fb = max(1.0, float(self.play_bot))
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        sx = self.stage_w / old_sw
        sy = self.play_bot / old_fb
        self.ship_x = max(5.0, min(float(self.stage_w - 6), self.ship_x * sx))
        self.ship_y = max(self.min_ship_y, min(float(self.play_bot - 1), self.ship_y * sy))
        self.wing_l_x, self.wing_l_y = self.ship_x - 5.0, self.ship_y
        self.wing_r_x, self.wing_r_y = self.ship_x + 5.0, self.ship_y
        for e in self.enemies:
            e[0] = max(4.0, min(float(self.stage_w - 5), e[0] * sx))
            e[1] = max(float(self.play_top + 1), min(float(self.play_bot - 3), e[1] * sy))
        if self.boss is not None:
            self.boss["x"] = max(14.0, min(float(self.stage_w - 15), self.boss["x"] * sx))
            self.boss["y"] = max(float(self.play_top + 3), min(self.min_ship_y - 3.0, self.boss["y"] * sy))
        self._build_stars()
        self._ansi_cache.clear()
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        sw = self.stage_w
        th = self.theme
        bg0 = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        acc = th["accent"]
        acc2 = th["accent2"]
        gold = th["gold"]

        # Precompute Layered Deep Sector 9 Nebulae ONCE here (0ms math.sqrt in render()!)
        neb1_c = _blend_bg(bg0, acc2, 0.34)
        neb2_c = _blend_bg(bg0, acc, 0.30)
        neb3_c = _blend_bg(bg0, gold, 0.20)
        n1_r, n1_c = self.floor_r * 0.28, sw * 0.24
        n2_r, n2_c = self.floor_r * 0.66, sw * 0.74
        n3_r, n3_c = self.floor_r * 0.35, sw * 0.78
        rad1_r, rad1_c = max(4.0, self.floor_r * 0.34), max(10.0, sw * 0.28)
        rad2_r, rad2_c = max(4.0, self.floor_r * 0.32), max(10.0, sw * 0.26)
        rad3_r, rad3_c = max(3.0, self.floor_r * 0.22), max(8.0, sw * 0.16)

        ch_grid = []
        fg_grid = []
        bg_grid = []
        hud_hdr_bg = _blend_bg(panel, acc, 0.16)

        for r in range(h):
            t_v = r / max(1, h - 1)
            base_row_bg = _blend_bg(panel, bg0, 0.35) if r == 0 else _lerp_rgb(bg0, bg2, t_v)
            ch_row = [" "] * w
            fg_row = [None] * w
            bg_row = [base_row_bg] * w

            if 1 <= r < self.floor_r:
                dr1 = (r - n1_r) / rad1_r
                dr2 = (r - n2_r) / rad2_r
                dr3 = (r - n3_r) / rad3_r
                dr1_sq = dr1 * dr1
                dr2_sq = dr2 * dr2
                dr3_sq = dr3 * dr3
                # Only blend cells inside nebula bounding bands for speed even during resize!
                for c in range(sw):
                    col = base_row_bg
                    if dr1_sq < 1.0:
                        dc1 = (c - n1_c) / rad1_c
                        d2 = dr1_sq + dc1 * dc1
                        if d2 < 1.0:
                            col = _blend_bg(col, neb1_c, (1.0 - d2) * 0.55)
                    if dr2_sq < 1.0:
                        dc2 = (c - n2_c) / rad2_c
                        d2 = dr2_sq + dc2 * dc2
                        if d2 < 1.0:
                            col = _blend_bg(col, neb2_c, (1.0 - d2) * 0.52)
                    if dr3_sq < 1.0:
                        dc3 = (c - n3_c) / rad3_c
                        d2 = dr3_sq + dc3 * dc3
                        if d2 < 1.0:
                            col = _blend_bg(col, neb3_c, (1.0 - d2) * 0.45)
                    if col != base_row_bg:
                        bg_row[c] = col

            # Visible subtle tactical engagement ceiling boundary line!
            if r == int(round(self.min_ship_y)) - 1 and 2 <= r < self.floor_r - 2:
                ceil_col = _lerp_rgb(bg2, border, 0.55)
                for cc in range(2, sw - 2):
                    if cc % 4 == 0:
                        ch_row[cc] = "┈"
                        fg_row[cc] = ceil_col
                lbl = " FLIGHT CEILING "
                lx = max(3, sw - len(lbl) - 3)
                for i, ch in enumerate(lbl):
                    if lx + i < sw - 1:
                        ch_row[lx + i] = ch
                        fg_row[lx + i] = _lerp_rgb(bg2, th["muted"], 0.58)

            if self.wide:
                div_c = self.stage_w
                ch_row[div_c] = "┃"
                fg_row[div_c] = border
                bg_row[div_c] = panel
                p_bg = hud_hdr_bg if r in (1, 2) else panel
                for cc in range(self.hud_x, w):
                    bg_row[cc] = p_bg
                if r == 0:
                    ch_row[div_c] = "┳"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "━"
                        fg_row[cc] = border
                        bg_row[cc] = panel
                elif r == h - 1:
                    ch_row[div_c] = "┻"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "━"
                        fg_row[cc] = border
                        bg_row[cc] = panel
                elif r in (3, h - 3):
                    ch_row[div_c] = "┣"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "─"
                        fg_row[cc] = border

            ch_grid.append(ch_row)
            fg_grid.append(fg_row)
            bg_grid.append(bg_row)

        if self.wide:
            top_bar = " ◈ DEEP SECTOR 9 · DREADNOUGHT ARMADA · COMBAT GRID ◈ "
            for cc in range(sw):
                ch_grid[0][cc] = "━"
                fg_grid[0][cc] = border
                bg_grid[0][cc] = panel
                ch_grid[h - 1][cc] = "━"
                fg_grid[h - 1][cc] = border
                bg_grid[h - 1][cc] = panel
            sx = max(2, (sw - len(top_bar)) // 2)
            for i, ch in enumerate(top_bar):
                if sx + i < sw - 1:
                    ch_grid[0][sx + i] = ch
                    fg_grid[0][sx + i] = acc if ch == "◈" else th["text"]

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    def _reset_run(self):
        self.ship_x = float(self.stage_w * 0.5)
        self.ship_y = float(max(self.min_ship_y + 1.0, self.play_bot - 2.2))
        self.ship_vx = 0.0
        self.ship_vy = 0.0
        self.move_dir_x = 0
        self.move_dir_y = 0
        self.move_hold_x = 0.0
        self.move_hold_y = 0.0
        _, wdx, wdy = self.FORMATIONS[self.formation_idx]
        self.wing_l_x, self.wing_l_y = self.ship_x - wdx, self.ship_y + wdy
        self.wing_r_x, self.wing_r_y = self.ship_x + wdx, self.ship_y + wdy

        self.fire_cd = 0.1
        self.manual_fire_cd = 0.0
        self.missile_cd = 0.0
        self.manual_missile_cd = 0.0
        self.nova_charge = 1.0
        self.nova_ready_notified = True
        self.nova_beam_t = 0.0
        self.nova_tick_cd = 0.0
        self.shield = True
        self.spread_t = 0.0
        self.missile_t = 0.0
        self.crash_timer = 0.0
        self.kills = 0
        self.wave = 1
        self.next_boss_kills = 10
        self.boss = None
        self.shots = []
        self.missiles = []
        self.e_shots = []
        self.powerups = []
        self.enemies = []
        self.particles = []
        self.popups = []
        self._spawn_initial_wave()

    def _spawn_initial_wave(self):
        sw = self.stage_w
        y0 = float(self.play_top + 2)
        self._spawn_vwing(sw * 0.50, y0 + 1.5)
        self.enemies.append([sw * 0.22, y0 + 3.0, 11.0, 0.0, "diver", 2, 2, 1.4, 1.6, "patrol", 0.0])
        self.enemies.append([sw * 0.78, y0 + 3.0, -11.0, 0.0, "diver", 2, 2, 1.6, 2.0, "patrol", 0.0])
        if sw >= 90 and self.floor_r >= 22:
            self.enemies.append([sw * 0.50, y0 + 5.5, 9.0, 0.0, "cruiser", 4, 4, 2.0, 0.0, "patrol", 0.0])

    def _spawn_vwing(self, cx, cy):
        vx = random.choice((-13.0, 13.0))
        offsets = ((-12.0, -2.0), (-6.0, -1.0), (0.0, 0.0), (6.0, -1.0), (12.0, -2.0)) if self.stage_w >= 86 else ((-6.0, -1.0), (0.0, 0.0), (6.0, -1.0))
        for dx, dy in offsets:
            ex = max(5.0, min(float(self.stage_w - 6), cx + dx))
            ey = max(float(self.play_top + 1), min(self.min_ship_y - 2.0, cy + dy))
            self.enemies.append([ex, ey, vx, 0.0, "vwing", 1, 1, random.uniform(1.1, 2.5), random.uniform(0.0, 6.28), "patrol", 0.0])

    def _spawn_boss(self):
        big = self.stage_w >= 86 and self.floor_r >= 22
        w_hp = (7 if big else 4) + (self.wave - 1) * 2
        c_hp = (14 if big else 8) + (self.wave - 1) * 3
        self.boss = {
            "x": self.stage_w * 0.5,
            "y": float(self.play_top + (4 if big else 2)),
            "vx": 12.0 + self.wave * 1.2,
            "l_hp": w_hp,
            "l_max": w_hp,
            "r_hp": w_hp,
            "r_max": w_hp,
            "c_hp": c_hp,
            "c_max": c_hp,
            "exposed_announced": False,
            "shoot_cd": 0.9,
            "beam_cd": 3.4,
            "beam_tele": 0.0,
            "beam_fire": 0.0,
            "flash_t": 0.0,
            "big": big,
        }
        self._popup(self.stage_w * 0.5 - 10, max(float(self.play_top + 5), self.floor_r * 0.42), "⚠ DREADNOUGHT ARRIVED! ⚠", self.theme["bad"])
        self._log(f"WAVE {self.wave} DREADNOUGHT ENGAGED! TARGET BAYS!", self.theme["bad"])
        self._set_border_flash(0.32, self.theme["bad"], 196)
        if self.ever_played:
            self.sfx.play("boost")

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 35)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-1.2, 1.2),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-7.0, 7.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 0.78, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _activate_player(self):
        if not self.ever_played:
            self.ever_played = True
            self.score = 0.0
            self.kills = 0
            self.wave = 1
            self.next_boss_kills = 10
            self.e_shots = [s for s in self.e_shots if abs(s[0] - self.ship_x) > 8.0 or abs(s[1] - self.ship_y) > 4.0]
            self._log("PILOT CONTROL LIVE · ENGAGE ARMADA!", self.theme["good"])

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
            self.score = 0.0
            self.score_delta_t = 0.0
            self.score_delta_txt = ""
            self.bosses_slain = 0
            self._reset_run()
            self._set_border_flash(0.18, self.theme["accent"], 51)
            self._log("SORTIE RESTARTED · WAVE 1", self.theme["accent"])
            self.sfx.play("select")
            return

        if self.crash_timer > 0:
            if action in ("space", "enter", "action"):
                self.crash_timer = 0.0
                self._reset_run()
                self.sfx.play("select")
            return

        if action in ("1", "2", "3"):
            self._activate_player()
            self.formation_idx = int(action) - 1
            fname, _, _ = self.FORMATIONS[self.formation_idx]
            self._log(f"WINGMAN FORMATION -> {fname}", self.theme["accent"])
            self._set_border_flash(0.14, self.theme["accent"], 51)
            self.sfx.play("select")
            return

        max_vx = max(50.0, self.stage_w * 0.52)
        max_vy = max(22.0, self.floor_r * 0.72)

        if action == "left":
            self._activate_player()
            self.move_dir_x = -1
            self.move_hold_x = 0.24
            self.ship_vx = -max_vx
        elif action == "right":
            self._activate_player()
            self.move_dir_x = 1
            self.move_hold_x = 0.24
            self.ship_vx = max_vx
        elif action in ("up", "jump"):
            self._activate_player()
            self.move_dir_y = -1
            self.move_hold_y = 0.24
            self.ship_vy = -max_vy
        elif action == "down":
            self._activate_player()
            self.move_dir_y = 1
            self.move_hold_y = 0.24
            self.ship_vy = max_vy
        elif action in ("space", "enter", "action"):
            self._activate_player()
            if self.nova_charge >= 0.99:
                self._trigger_nova(from_user=True)
            elif self.manual_fire_cd <= 0.0:
                self._fire_player(from_user=True, overcharge=True)
                self.manual_fire_cd = 0.16
        elif action == "slow":
            self._activate_player()
            if self.manual_missile_cd <= 0.0:
                self._fire_missiles()
                self.manual_missile_cd = 0.75 if self.missile_t > 0 else 1.85
                self.sfx.play("laser")
                self._log("TACTICAL HOMING SALVO LAUNCHED", self.theme["accent2"])

    def _trigger_nova(self, from_user=False):
        self.nova_charge = 0.0
        self.nova_ready_notified = False
        self.nova_beam_t = 0.48
        self.nova_tick_cd = 0.0
        self.nova_sweep_y = self.ship_y
        self.hitstop_t = 0.045
        self._shake(0.32, 1.4)
        self._set_border_flash(0.34, self.theme["gold"], 226)
        cleared = len(self.e_shots)
        self.e_shots = []
        for e in self.enemies:
            if e[4] == "cruiser":
                e[9] = "patrol"
                e[8] = 0.0
        if from_user:
            self.sfx.play("boost")
            self._popup(self.ship_x + 4, max(float(self.play_top + 2), self.ship_y - 2.0), "NOVA BEAM!", self.theme["gold"])
            self._log(f"NOVA BEAM FIRED! CLEARED {cleared} SHOTS", self.theme["gold"])

    def _fire_player(self, from_user=False, overcharge=False):
        sy = max(float(self.play_top), self.ship_y - 1.2)
        bvy = -max(30.0, self.floor_r * 1.28)
        self.shots.append([self.ship_x, sy, 0.0, bvy, False])
        if self.spread_t > 0 or overcharge:
            self.shots.append([self.ship_x - 1.8, sy, -10.5, bvy * 0.94, False])
            self.shots.append([self.ship_x + 1.8, sy, 10.5, bvy * 0.94, False])
        # Twin Wingmen fire synchronized shots!
        if self.formation_idx == 0:  # Tight focus
            self.shots.append([self.wing_l_x, max(float(self.play_top), self.wing_l_y - 0.8), 0.0, bvy * 1.05, True])
            self.shots.append([self.wing_r_x, max(float(self.play_top), self.wing_r_y - 0.8), 0.0, bvy * 1.05, True])
        elif self.formation_idx == 1:  # Wide spread
            self.shots.append([self.wing_l_x, max(float(self.play_top), self.wing_l_y - 0.8), -6.5, bvy * 0.96, True])
            self.shots.append([self.wing_r_x, max(float(self.play_top), self.wing_r_y - 0.8), 6.5, bvy * 0.96, True])
        else:  # Flank guard angled inward/outward
            self.shots.append([self.wing_l_x, max(float(self.play_top), self.wing_l_y - 0.8), 4.0, bvy, True])
            self.shots.append([self.wing_r_x, max(float(self.play_top), self.wing_r_y - 0.8), -4.0, bvy, True])
        if from_user:
            self.sfx.play("laser")

    def _fire_missiles(self):
        sy = max(float(self.play_top), self.ship_y - 0.8)
        mvy = -max(18.0, self.floor_r * 0.55)
        self.missiles.append([self.wing_l_x, sy, -9.0, mvy, 4.2])
        self.missiles.append([self.wing_r_x, sy, 9.0, mvy, 4.2])

    def _maybe_drop_powerup(self, x, y, guaranteed=False):
        if guaranteed or (self.kills > 0 and self.kills % 5 == 0):
            if not self.shield:
                kind = "S"
            else:
                kind = random.choice(("W", "M", "M" if self.missile_t <= 0 else "W"))
            self.powerups.append([x, y, kind])

    def _damage_boss_part(self, bx, by, dmg, from_nova=False):
        b = self.boss
        if b is None:
            return False
        w_off = 9.0 if b["big"] else 4.8
        # Left Weapon Bay
        if b["l_hp"] > 0 and abs(bx - (b["x"] - w_off)) <= 3.6 and abs(by - (b["y"] + 0.6)) <= 2.2:
            b["l_hp"] = max(0, b["l_hp"] - dmg)
            b["flash_t"] = 0.065
            self._sparks(bx, by, 6, self.theme["gold"], self.theme["bad"])
            if b["l_hp"] <= 0:
                self.score += 180
                self.hitstop_t = 0.042
                self._shake(0.22, 1.2)
                self._sparks(b["x"] - w_off, b["y"] + 0.6, 18, (255, 250, 180), self.theme["bad"])
                self._flash_score("+180 BAY", self.theme["gold"])
                self._log("DREADNOUGHT PORT WEAPON BAY DESTROYED +180", self.theme["gold"])
                if self.ever_played:
                    self.sfx.play("coin")
                    self._popup(b["x"] - w_off, max(float(self.play_top + 2), b["y"]), "PORT BAY +180!", self.theme["gold"])
                self._maybe_drop_powerup(b["x"] - w_off, b["y"] + 1.0, guaranteed=True)
                self._check_boss_exposed()
            return True
        # Right Weapon Bay
        if b["r_hp"] > 0 and abs(bx - (b["x"] + w_off)) <= 3.6 and abs(by - (b["y"] + 0.6)) <= 2.2:
            b["r_hp"] = max(0, b["r_hp"] - dmg)
            b["flash_t"] = 0.065
            self._sparks(bx, by, 6, self.theme["gold"], self.theme["bad"])
            if b["r_hp"] <= 0:
                self.score += 180
                self.hitstop_t = 0.042
                self._shake(0.22, 1.2)
                self._sparks(b["x"] + w_off, b["y"] + 0.6, 18, (255, 250, 180), self.theme["bad"])
                self._flash_score("+180 BAY", self.theme["gold"])
                self._log("DREADNOUGHT STARBOARD BAY DESTROYED +180", self.theme["gold"])
                if self.ever_played:
                    self.sfx.play("coin")
                    self._popup(b["x"] + w_off - 4, max(float(self.play_top + 2), b["y"]), "STBD BAY +180!", self.theme["gold"])
                self._maybe_drop_powerup(b["x"] + w_off, b["y"] + 1.0, guaranteed=True)
                self._check_boss_exposed()
            return True
        # Central Reactor Core (2x DMG when both Weapon Bays down!)
        if abs(bx - b["x"]) <= (4.8 if b["big"] else 3.2) and abs(by - b["y"]) <= 2.4:
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            b["c_hp"] = max(0, b["c_hp"] - (dmg * (2 if exposed and not from_nova else 1)))
            b["flash_t"] = 0.065
            self._sparks(bx, by, 6, (200, 255, 255), self.theme["bad"])
            if b["c_hp"] <= 0:
                self.kills += 1
                self.bosses_slain += 1
                self.wave += 1
                self.next_boss_kills = self.kills + 12
                self.score += 500
                self.hitstop_t = 0.060
                self._shake(0.34, 1.6)
                self._set_border_flash(0.36, self.theme["gold"], 226)
                self._sparks(b["x"], b["y"], 28, (255, 255, 225), self.theme["bad"])
                self._flash_score("+500 BOSS!", self.theme["gold"])
                self._log(f"DREADNOUGHT DESTROYED! +500 -> WAVE {self.wave}", self.theme["good"])
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("win")
                    self._popup(b["x"] - 8, max(float(self.play_top + 2), b["y"]), "DREADNOUGHT +500!", self.theme["gold"])
                self._maybe_drop_powerup(b["x"], b["y"] + 0.8, guaranteed=True)
                self.boss = None
            return True
        return False

    def _check_boss_exposed(self):
        b = self.boss
        if b is not None and b["l_hp"] <= 0 and b["r_hp"] <= 0 and not b["exposed_announced"]:
            b["exposed_announced"] = True
            self._set_border_flash(0.28, self.theme["gold"], 226)
            self._log("BOSS SHIELDS DOWN! CORE EXPOSED (2x DMG!)", self.theme["warn"])
            if self.ever_played:
                self.sfx.play("boost")
                self._popup(b["x"] - 9, max(float(self.play_top + 2), b["y"] + 2.0), "CORE EXPOSED 2x!", self.theme["gold"])

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        if self.show_help:
            return

        self.border_flash = max(0.0, self.border_flash - dt)
        self.nova_beam_t = max(0.0, self.nova_beam_t - dt)
        self.nova_tick_cd = max(0.0, self.nova_tick_cd - dt)
        self.manual_fire_cd = max(0.0, self.manual_fire_cd - dt)
        self.manual_missile_cd = max(0.0, self.manual_missile_cd - dt)
        self.spread_t = max(0.0, self.spread_t - dt)
        self.missile_t = max(0.0, self.missile_t - dt)
        self.score_delta_t = max(0.0, self.score_delta_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        prev_nc = self.nova_charge
        self.nova_charge = min(1.0, self.nova_charge + dt * 0.22)
        if prev_nc < 0.99 <= self.nova_charge and not self.nova_ready_notified:
            self.nova_ready_notified = True
            if self.ever_played:
                self.sfx.play("select")
                self._log("NOVA BEAM 100% CHARGED! PRESS [SPACE]", self.theme["gold"])

        if self.nova_beam_t > 0:
            self.nova_sweep_y = max(float(self.play_top), self.nova_sweep_y - dt * (self.floor_r * 2.8))

        play_span = max(1.0, float(self.play_bot - self.play_top))
        self.stars = [
            (sx, self.play_top + ((sy - self.play_top + dt * spd) % play_span), spd, ch, rgb, ph)
            for sx, sy, spd, ch, rgb, ph in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.stage_w and self.play_top <= p[1] < self.floor_r
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.5, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Pre-input patrol showcase (smoothly dodges until pilot takes stick!)
        max_vx = max(50.0, self.stage_w * 0.52)
        max_vy = max(22.0, self.floor_r * 0.72)
        if not self.ever_played:
            danger = [es for es in self.e_shots if 0.0 < self.ship_y - es[1] < 6.0 and abs(es[0] - self.ship_x) < 5.0]
            if danger:
                self.ship_vx = max_vx * 0.65 if danger[0][0] < self.ship_x else -max_vx * 0.65
            elif self.enemies:
                target = min(self.enemies, key=lambda e: abs(e[0] - self.ship_x))
                self.ship_vx = max(-max_vx * 0.6, min(max_vx * 0.6, (target[0] - self.ship_x) * 3.8))
            des_y = max(self.min_ship_y + 2.0, self.play_bot - 3.0)
            self.ship_vy = max(-max_vy * 0.5, min(max_vy * 0.5, (des_y - self.ship_y) * 2.5))
        else:
            # Silky dt-normalized Thruster-Hold flight (zero OS key-repeat lag!)
            if self.move_hold_x > 0:
                self.move_hold_x = max(0.0, self.move_hold_x - dt)
                self.ship_vx = self.move_dir_x * max_vx
            else:
                self.ship_vx *= math.exp(-10.5 * dt)
            if self.move_hold_y > 0:
                self.move_hold_y = max(0.0, self.move_hold_y - dt)
                self.ship_vy = self.move_dir_y * max_vy
            else:
                self.ship_vy *= math.exp(-10.5 * dt)

        self.ship_x = max(5.0, min(float(self.stage_w - 6), self.ship_x + self.ship_vx * dt))
        self.ship_y = max(self.min_ship_y, min(float(self.play_bot - 1.2), self.ship_y + self.ship_vy * dt))

        # Smooth Twin Wingmen spring follow toward selected formation!
        _, wdx, wdy = self.FORMATIONS[self.formation_idx]
        lerp_w = min(1.0, dt * 11.0)
        tlx = max(2.0, self.ship_x - wdx)
        trx = min(float(self.stage_w - 3), self.ship_x + wdx)
        ty = max(self.min_ship_y, min(float(self.play_bot - 0.8), self.ship_y + wdy))
        self.wing_l_x += (tlx - self.wing_l_x) * lerp_w
        self.wing_l_y += (ty - self.wing_l_y) * lerp_w
        self.wing_r_x += (trx - self.wing_r_x) * lerp_w
        self.wing_r_y += (ty - self.wing_r_y) * lerp_w

        # Auto-fire plasma cannons & auto homing missiles when [M] active
        self.fire_cd -= dt
        if self.fire_cd <= 0:
            self._fire_player(from_user=False)
            self.fire_cd = 0.20

        if self.missile_t > 0:
            self.missile_cd -= dt
            if self.missile_cd <= 0:
                self._fire_missiles()
                self.missile_cd = 0.45

        # Nova Beam damage (SINGLE-COUNTED: sets e[5]=0 ONLY; unified death pass handles kills & score!)
        if self.nova_beam_t > 0:
            for e in self.enemies:
                if e[5] > 0 and (abs(e[0] - self.ship_x) <= 5.5 or abs(e[1] - self.nova_sweep_y) <= 1.5):
                    e[5] = 0
                    e[10] = 0.08
            if self.boss is not None and self.nova_tick_cd <= 0.0 and abs(self.boss["x"] - self.ship_x) <= 9.5:
                self._damage_boss_part(self.ship_x, self.boss["y"] + 0.5, 1, from_nova=True)
                self.nova_tick_cd = 0.09
            self.e_shots = []

        # Advance player shots
        self.shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3], s[4]]
            for s in self.shots if 0 <= s[0] < self.stage_w and s[1] >= self.play_top
        ]

        # Advance Homing Missiles (scaled max speed & 4.2s TTL so they ALWAYS reach targets on 240x56!)
        m_max_spd = max(36.0, self.floor_r * 1.15)
        next_m = []
        for m in self.missiles:
            m[4] -= dt
            if m[4] <= 0:
                continue
            tx, ty = None, None
            best_d = 9999.0
            for e in self.enemies:
                if e[5] > 0:
                    d = math.hypot((e[0] - m[0]) * 0.65, e[1] - m[1])
                    if d < best_d:
                        best_d, tx, ty = d, e[0], e[1]
            if self.boss is not None:
                b = self.boss
                w_off = 9.0 if b["big"] else 4.8
                pts = [(b["x"], b["y"])]
                if b["l_hp"] > 0:
                    pts.append((b["x"] - w_off, b["y"] + 0.6))
                if b["r_hp"] > 0:
                    pts.append((b["x"] + w_off, b["y"] + 0.6))
                for px_t, py_t in pts:
                    d = math.hypot((px_t - m[0]) * 0.65, py_t - m[1])
                    if d < best_d:
                        best_d, tx, ty = d, px_t, py_t
            if tx is not None:
                dx, dy = tx - m[0], ty - m[1]
                dn = max(0.5, math.hypot(dx, dy))
                m[2] += (dx / dn) * (m_max_spd * 3.0) * dt
                m[3] += (dy / dn) * (m_max_spd * 2.2) * dt
                spd = math.hypot(m[2], m[3])
                if spd > m_max_spd:
                    m[2] = (m[2] / spd) * m_max_spd
                    m[3] = (m[3] / spd) * m_max_spd
            m[0] += m[2] * dt
            m[1] += m[3] * dt
            if not (0 <= m[0] < self.stage_w and self.play_top <= m[1] < self.floor_r):
                continue
            m_hit = False
            if self.boss is not None and self._damage_boss_part(m[0], m[1], 2):
                m_hit = True
            if not m_hit:
                for e in self.enemies:
                    if e[5] > 0 and abs(m[0] - e[0]) <= 2.8 and abs(m[1] - e[1]) <= 1.5:
                        e[5] -= 2
                        e[10] = 0.07
                        m_hit = True
                        self._sparks(m[0], m[1], 8, self.theme["accent2"], self.theme["accent"])
                        break
            if not m_hit:
                next_m.append(m)
        self.missiles = next_m

        # Advance enemy shots
        self.e_shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3]]
            for s in self.e_shots if 0 <= s[0] < self.stage_w and s[1] < self.floor_r
        ]

        # Powerups [W] / [S] / [M] (height-scaled fall speed!)
        pu_spd = max(6.8, self.floor_r * 0.24)
        kept_pu = []
        for pu in self.powerups:
            pu[1] += dt * pu_spd
            if pu[1] >= self.floor_r:
                continue
            if abs(pu[0] - self.ship_x) <= 4.2 and abs(pu[1] - self.ship_y) <= 1.8:
                if pu[2] == "W":
                    self.spread_t = self.spread_max_t
                    self._popup(self.ship_x, max(float(self.play_top + 2), self.ship_y - 1.5), "TRIPLE SPREAD!", self.theme["gold"])
                    self._log("POWERUP: TRIPLE SPREAD CANNONS (8.0s)", self.theme["gold"])
                elif pu[2] == "M":
                    self.missile_t = self.missile_max_t
                    self._popup(self.ship_x, max(float(self.play_top + 2), self.ship_y - 1.5), "HOMING MISSILES!", self.theme["accent2"])
                    self._log("POWERUP: AUTO HOMING MISSILES (8.5s)", self.theme["accent2"])
                else:
                    self.shield = True
                    self._popup(self.ship_x, max(float(self.play_top + 2), self.ship_y - 1.5), "SHIELD ONLINE!", self.theme["accent"])
                    self._log("POWERUP: ENERGY SHIELD RESTORED", self.theme["accent"])
                self._set_border_flash(0.18, self.theme["good"], 82)
                self._sparks(self.ship_x, self.ship_y, 10, self.theme["gold"], self.theme["accent"])
                if self.ever_played:
                    self.sfx.play("boost")
                continue
            kept_pu.append(pu)
        self.powerups = kept_pu

        # Update Enemies (height-scaled projectiles & cruiser laser SFX!)
        e_shot_vy = max(11.5, self.floor_r * 0.38)
        for e in self.enemies:
            e[10] = max(0.0, e[10] - dt)
            kind = e[4]
            if kind == "vwing":
                e[8] += dt * 3.0
                e[0] += e[2] * dt
                e[1] = max(float(self.play_top + 1), min(self.min_ship_y - 2.0, e[1] + math.sin(e[8]) * 1.6 * dt))
                if e[0] < 4 or e[0] > self.stage_w - 5:
                    e[2] = -e[2]
                    e[1] = min(self.min_ship_y - 1.5, e[1] + 0.8)
            elif kind == "diver":
                if e[9] == "patrol":
                    e[0] += e[2] * dt
                    if e[0] < 5 or e[0] > self.stage_w - 6:
                        e[2] = -e[2]
                    e[8] -= dt
                    if e[8] <= 0:
                        e[9] = "dive"
                        e[2] = max(-22.0, min(22.0, (self.ship_x - e[0]) * 1.0))
                        e[3] = max(9.5, self.floor_r * 0.34)
                elif e[9] == "dive":
                    e[0] = max(4.0, min(float(self.stage_w - 5), e[0] + e[2] * dt))
                    e[1] += e[3] * dt
                    if e[1] >= self.play_bot - 3.0:
                        e[9] = "pullup"
                        e[3] = -max(9.0, self.floor_r * 0.30)
                        self.e_shots.append([e[0] - 1.2, e[1] + 0.5, -4.5, e_shot_vy])
                        self.e_shots.append([e[0] + 1.2, e[1] + 0.5, 4.5, e_shot_vy])
                else:
                    e[0] = max(4.0, min(float(self.stage_w - 5), e[0] + e[2] * 0.5 * dt))
                    e[1] += e[3] * dt
                    if e[1] <= self.play_top + 3.0:
                        e[1] = float(self.play_top + 3.0)
                        e[3] = 0.0
                        e[2] = random.choice((-12.0, 12.0))
                        e[8] = random.uniform(1.8, 3.2)
                        e[9] = "patrol"
            elif kind == "cruiser":
                if e[9] == "patrol":
                    e[0] += e[2] * dt
                    if e[0] < 7 or e[0] > self.stage_w - 8:
                        e[2] = -e[2]
                    e[7] -= dt
                    if e[7] <= 0:
                        e[9] = "charge"
                        e[8] = 0.95
                        if self.ever_played:
                            self.sfx.play("select")
                elif e[9] == "charge":
                    e[8] -= dt
                    if e[8] <= 0:
                        e[9] = "beam"
                        e[8] = 0.58
                        if self.ever_played:
                            self.sfx.play("laser")
                else:
                    e[8] -= dt
                    if e[8] <= 0:
                        e[9] = "patrol"
                        e[7] = random.uniform(2.2, 3.4)
                continue
            else:
                e[0] += e[2] * dt
                if e[0] < 4 or e[0] > self.stage_w - 5:
                    e[2] = -e[2]
                    e[1] = min(self.min_ship_y - 1.5, e[1] + 0.7)

            e[7] -= dt
            if e[7] <= 0:
                self.e_shots.append([e[0], e[1] + 0.8, 0.0, e_shot_vy])
                e[7] = random.uniform(1.2, 2.3)

        # Update Dreadnought Boss
        if self.boss is not None:
            b = self.boss
            b["flash_t"] = max(0.0, b["flash_t"] - dt)
            margin = 14.0 if b["big"] else 8.0
            if b["beam_fire"] <= 0:
                b["x"] += b["vx"] * dt
                if b["x"] < margin or b["x"] > self.stage_w - margin:
                    b["vx"] = -b["vx"]
                    b["x"] = max(margin, min(float(self.stage_w - margin), b["x"]))
            b["shoot_cd"] -= dt
            w_off = 9.0 if b["big"] else 4.8
            if b["shoot_cd"] <= 0:
                if b["l_hp"] > 0:
                    self.e_shots.append([b["x"] - w_off, b["y"] + 2.0, -3.2, e_shot_vy])
                if b["r_hp"] > 0:
                    self.e_shots.append([b["x"] + w_off, b["y"] + 2.0, 3.2, e_shot_vy])
                if b["l_hp"] <= 0 and b["r_hp"] <= 0:
                    self.e_shots.append([b["x"] - 2.0, b["y"] + 2.2, -5.0, e_shot_vy * 1.05])
                    self.e_shots.append([b["x"], b["y"] + 2.2, 0.0, e_shot_vy * 1.12])
                    self.e_shots.append([b["x"] + 2.0, b["y"] + 2.2, 5.0, e_shot_vy * 1.05])
                b["shoot_cd"] = 0.90
            if b["beam_tele"] > 0:
                b["beam_tele"] = max(0.0, b["beam_tele"] - dt)
                if b["beam_tele"] == 0:
                    b["beam_fire"] = 0.60
                    if self.ever_played:
                        self.sfx.play("laser")
            elif b["beam_fire"] > 0:
                b["beam_fire"] = max(0.0, b["beam_fire"] - dt)
            else:
                b["beam_cd"] -= dt
                if b["beam_cd"] <= 0:
                    b["beam_tele"] = 0.95
                    b["beam_cd"] = 3.6
                    if self.ever_played:
                        self.sfx.play("select")

        # Bullet -> Enemy & Boss Collisions
        rem_shots = []
        for s in self.shots:
            hit_any = False
            if self.boss is not None and self._damage_boss_part(s[0], s[1], 1):
                hit_any = True
            if not hit_any:
                for e in self.enemies:
                    rad = 3.2 if e[4] == "cruiser" else 2.2
                    if e[5] > 0 and abs(s[0] - e[0]) <= rad and abs(s[1] - e[1]) <= 1.2:
                        e[5] -= 1
                        e[10] = 0.065
                        hit_any = True
                        self._sparks(s[0], s[1], 4, (200, 255, 255), self.theme["accent"])
                        break
            if not hit_any:
                rem_shots.append(s)
        self.shots = rem_shots

        # SINGLE Unified Enemy Death Pass (NO double counting from Nova Beam!)
        alive_e = []
        for e in self.enemies:
            if e[5] <= 0:
                self.kills += 1
                pts = 120 if e[4] == "cruiser" else (70 if e[4] == "diver" else 40)
                self.score += pts
                self._shake(0.08, 0.7)
                self._sparks(e[0], e[1], 10, (255, 240, 150), self.theme["bad"])
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("coin")
                    self._flash_score(f"+{pts}", self.theme["gold"])
                    if e[4] == "cruiser":
                        self._log(f"LASER CRUISER DOWN +{pts}", self.theme["gold"])
                self._maybe_drop_powerup(e[0], e[1], guaranteed=(e[4] == "cruiser"))
            else:
                alive_e.append(e)
        self.enemies = alive_e

        # Spawn Waves & Dreadnought Bosses
        self.spawn_t -= dt
        max_e = 13 if self.stage_w >= 90 else 8
        if self.spawn_t <= 0 and self.boss is None and len(self.enemies) < max_e:
            if self.kills >= self.next_boss_kills:
                self._spawn_boss()
            else:
                roll = random.random()
                y_sp = float(self.play_top + 2)
                if roll < 0.30 and len(self.enemies) <= max_e - 4:
                    self._spawn_vwing(random.uniform(16, self.stage_w - 17), y_sp + 1.5)
                elif roll < 0.56 and not any(e[4] == "cruiser" for e in self.enemies):
                    self.enemies.append([random.uniform(12, self.stage_w - 13), y_sp + 2.0, random.choice((-10.0, 10.0)), 0.0, "cruiser", 4, 4, 1.4, 0.0, "patrol", 0.0])
                elif roll < 0.80:
                    self.enemies.append([random.uniform(10, self.stage_w - 11), y_sp + 1.5, random.choice((-12.0, 12.0)), 0.0, "diver", 2, 2, 1.2, random.uniform(0.9, 1.8), "patrol", 0.0])
                else:
                    self.enemies.append([random.uniform(8, self.stage_w - 9), y_sp + 1.0, random.choice((-14.0, 14.0)), 0.0, "scout", 1, 1, random.uniform(0.9, 1.8), 0.0, "patrol", 0.0])
            self.spawn_t = random.uniform(0.75, 1.35)

        if self.ever_played and int(self.score) > self.best:
            self.best = int(self.score)

        # Player Hazard Check
        hit_reason = None
        for es in self.e_shots:
            if abs(es[0] - self.ship_x) <= 2.4 and abs(es[1] - self.ship_y) <= 1.2:
                hit_reason = "PLASMA FIRE"
                break
        if not hit_reason:
            for e in self.enemies:
                if abs(e[0] - self.ship_x) <= 2.6 and abs(e[1] - self.ship_y) <= 1.3:
                    hit_reason = f"{e[4].upper()} COLLISION"
                    break
                if e[4] == "cruiser" and e[9] == "beam" and abs(e[0] - self.ship_x) <= 2.5 and self.ship_y > e[1]:
                    hit_reason = "CRUISER LASER BEAM"
                    break
        if not hit_reason and self.boss is not None and self.boss["beam_fire"] > 0:
            if abs(self.boss["x"] - self.ship_x) <= 3.0 and self.ship_y > self.boss["y"]:
                hit_reason = "DREADNOUGHT CANNON"

        if hit_reason:
            if not self.ever_played:
                self.e_shots = []
            elif self.shield:
                self.shield = False
                self.e_shots = []
                self.hitstop_t = 0.040
                self._shake(0.18, 1.1)
                self._set_border_flash(0.24, self.theme["accent"], 51)
                self.sfx.play("deflect")
                self._sparks(self.ship_x, self.ship_y, 14, (200, 255, 255), self.theme["accent"])
                self._popup(self.ship_x, max(float(self.play_top + 2), self.ship_y - 2.0), "SHIELD ABSORB!", self.theme["accent"])
                self._flash_score("-1 SHIELD", self.theme["warn"])
                self._log(f"SHIELD ABSORBED {hit_reason}! FIND [S]", self.theme["warn"])
            else:
                self.best = max(self.best, int(self.score))
                self._log(f"HULL LOST ({hit_reason}) · WAVE {self.wave}", self.theme["bad"])
                self._flash_score("HULL LOST!", self.theme["bad"])
                self.score = 0.0
                self.hitstop_t = 0.055
                self._shake(0.28, 1.5)
                self._set_border_flash(0.34, self.theme["bad"], 196)
                self.sfx.play("crash")
                self._sparks(self.ship_x, self.ship_y, 20, (255, 245, 195), self.theme["bad"])
                # Clean reset of enemy waves so player never respawns under Wave 3 cruisers!
                self._reset_run()
                self.crash_timer = 0.44

    def _draw_text(self, chars, fgs, bgs, r, c, txt, fg, bg=None, max_c=None):
        if not (0 <= r < self.h):
            return
        lim = self.w if max_c is None else min(self.w, max_c)
        ch_row = chars[r]
        fg_row = fgs[r]
        bg_row = bgs[r]
        for i, ch in enumerate(txt):
            cc = c + i
            if cc < 0:
                continue
            if cc >= lim:
                break
            ch_row[cc] = ch
            fg_row[cc] = fg
            if bg is not None:
                bg_row[cc] = bg

    def _draw_help_overlay(self, chars, fgs, bgs):
        th = self.theme
        box_w = min(self.w - 4, 70)
        lines = [
            ("SPACE BLASTER · DEEP SECTOR 9 DREADNOUGHT ARMADA", th["accent"]),
            ("", th["text"]),
            ("  ЦЕЛЬ: Уничтожай эскадрильи, собирай апгрейды и разбей", th["gold"]),
            ("  оба Оружейных Отсека Дредноута, чтобы снять Щит Ядра (2x DMG)!", th["text"]),
            ("", th["text"]),
            ("  СИМВОЛЫ СЕКТОРА:", th["accent2"]),
            ("   [W] / [M] / [S]  Тройной залп / Самонав. ракеты / Щит", th["gold"]),
            ("   ╔═◈═╗            Лазерный Крейсер (уклоняйся от луча ┆!)", th["warn"]),
            ("   ◢══╬◉╬══◣        Дредноут-Босс: сбей фланги -> ядро 2x!", th["bad"]),
            ("   ▲ / ◢◈◣          Твои ведомые дроны (меняй строй по [1-3]!)", th["accent"]),
            ("", th["text"]),
            ("  УПРАВЛЕНИЕ:", th["accent"]),
            ("   [←→↑↓ / WASD / hjkl]    Плавный 2D-полёт по сектору", th["text"]),
            ("   [Space / Enter / Z]     NOVA BEAM (при 100%) или Форсаж-залп", th["text"]),
            ("   [1] / [2] / [3]         Строй ведомых: Focus / Spread / Flank", th["text"]),
            ("   [X / C]                 Тактический залп самонав. ракет", th["text"]),
            ("   [r] Рестарт             [?] / [Esc] / [Space] Закрыть", th["muted"]),
        ]
        box_h = min(self.h - 2, len(lines) + 2)
        r0 = max(1, (self.h - box_h) // 2)
        c0 = max(2, (self.w - box_w) // 2)
        modal_bg = _blend_bg(th["panel"], th["bg"], 0.22)
        b_col = th["accent"]
        for dr in range(box_h):
            rr = r0 + dr
            for dc in range(box_w):
                cc = c0 + dc
                bgs[rr][cc] = modal_bg
                if dr == 0:
                    chars[rr][cc] = "╔" if dc == 0 else ("╗" if dc == box_w - 1 else "═")
                    fgs[rr][cc] = b_col
                elif dr == box_h - 1:
                    chars[rr][cc] = "╚" if dc == 0 else ("╝" if dc == box_w - 1 else "═")
                    fgs[rr][cc] = b_col
                elif dc == 0 or dc == box_w - 1:
                    chars[rr][cc] = "║"
                    fgs[rr][cc] = b_col
                else:
                    chars[rr][cc] = " "
                    fgs[rr][cc] = None
        for idx, (txt, col) in enumerate(lines[: max(0, box_h - 2)]):
            self._draw_text(chars, fgs, bgs, r0 + 1 + idx, c0 + 2, txt, col, modal_bg, max_c=c0 + box_w - 1)

    def render(self, use_color):
        w, h = self.w, self.h
        sw = self.stage_w
        th = self.theme
        chars = [row[:] for row in self._bg_ch]
        fgs = [row[:] for row in self._bg_fg]
        bgs = [row[:] for row in self._bg_bg]

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.0)
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.55 * self.shake_mag, 0.55 * self.shake_mag))) if self.shake_t > 0 else 0

        def put_s(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if self.play_top <= r < self.floor_r and 0 <= c < sw:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = bg_override

        def glow_tiny(r0, c0, rgb, rad_r=1, rad_c=2, strength=0.25):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min = max(self.play_top, r0 - rad_r)
            r_max = min(self.floor_r - 1, r0 + rad_r)
            c_min = max(0, c0 - rad_c)
            c_max = min(sw - 1, c0 + rad_c)
            for rr in range(r_min, r_max + 1):
                dr = abs(rr - r0)
                bg_row = bgs[rr]
                for cc in range(c_min, c_max + 1):
                    dc = abs(cc - c0)
                    att = 1.0 - (dr * 0.45 + dc * (0.65 / max(1, rad_c)))
                    if att > 0.0:
                        bg_row[cc] = _add_rgb(bg_row[cc], rgb, att * strength)

        # 1. 3-Layer Parallax Starfield (static nebulae are already baked in bgs -> 0ms sqrt!)
        for sx, sy, _, ch, rgb, ph in self.stars:
            rr, cc = int(sy), int(sx)
            if self.play_top <= rr < self.floor_r and 0 <= cc < sw and chars[rr][cc] == " ":
                tw = 0.54 + 0.46 * math.sin(self.t * 4.2 + ph)
                chars[rr][cc] = ch
                fgs[rr][cc] = _rgb(rgb[0] * tw, rgb[1] * tw, rgb[2] * tw)

        # 2. Screen-Wide NOVA BEAM + Horizontal Shockwave Flare (clipped cleanly within 0..sw-1!)
        if self.nova_beam_t > 0:
            cx = int(round(self.ship_x))
            cy = int(round(self.ship_y))
            beam_bg = _blend_bg(th["bg"], th["gold"], 0.30)
            for rr in range(self.play_top, max(self.play_top + 1, cy - 1)):
                put_s(rr, cx - 3, "│", th["warn"])
                put_s(rr, cx - 2, "┃", th["gold"], bg_override=beam_bg)
                put_s(rr, cx - 1, "▓", (255, 245, 165), bg_override=beam_bg)
                put_s(rr, cx, "█", (255, 255, 245), bg_override=beam_bg)
                put_s(rr, cx + 1, "▓", (255, 245, 165), bg_override=beam_bg)
                put_s(rr, cx + 2, "┃", th["gold"], bg_override=beam_bg)
                put_s(rr, cx + 3, "│", th["warn"])
            sw_r = max(self.play_top, min(self.floor_r - 1, int(round(self.nova_sweep_y))))
            for cc in range(0, sw, 2):
                chars[sw_r][cc] = "═"
                fgs[sw_r][cc] = (255, 245, 155)
                if cc + 1 < sw:
                    chars[sw_r][cc + 1] = "━"
                    fgs[sw_r][cc + 1] = th["warn"]

        # Track danger beam columns for bottom tactical radar deck!
        beam_warn_cols = set()

        # 3. Cruiser & Dreadnought Laser Telegraphs & Active Plasma Beams
        beam_red_bg = _blend_bg(th["bg"], th["bad"], 0.32)
        for e in self.enemies:
            if e[4] == "cruiser" and e[9] in ("charge", "beam"):
                ec, er = int(round(e[0])), int(round(e[1]))
                beam_warn_cols.add(ec)
                if e[9] == "charge":
                    for rr in range(er + 1, self.floor_r):
                        put_s(rr, ec, "┆" if (rr + int(self.t * 18)) % 2 == 0 else "·", th["bad"])
                    put_s(er - 1, ec, "!", th["gold"])
                else:
                    for rr in range(er + 1, self.floor_r):
                        put_s(rr, ec - 1, "┃", th["bad"], bg_override=beam_red_bg)
                        put_s(rr, ec, "█", (255, 240, 230), bg_override=beam_red_bg)
                        put_s(rr, ec + 1, "┃", th["bad"], bg_override=beam_red_bg)

        if self.boss is not None:
            b = self.boss
            bc, br = int(round(b["x"])), int(round(b["y"]))
            b_start = br + (3 if b["big"] else 2)
            if b["beam_tele"] > 0:
                for dc in (-1, 0, 1):
                    beam_warn_cols.add(bc + dc)
                for rr in range(b_start, self.floor_r):
                    put_s(rr, bc, "│" if (rr + int(self.t * 22)) % 2 == 0 else "·", th["bad"])
            elif b["beam_fire"] > 0:
                for dc in (-2, -1, 0, 1, 2):
                    beam_warn_cols.add(bc + dc)
                for rr in range(b_start, self.floor_r):
                    put_s(rr, bc - 2, "│", th["bad"])
                    put_s(rr, bc - 1, "┃", (255, 130, 150), bg_override=beam_red_bg)
                    put_s(rr, bc, "█", (255, 250, 240), bg_override=beam_red_bg)
                    put_s(rr, bc + 1, "┃", (255, 130, 150), bg_override=beam_red_bg)
                    put_s(rr, bc + 2, "│", th["bad"])

        # 4. Collectible Powerups [W] / [S] / [M]
        for px, py, kind in self.powerups:
            r, c = int(round(py)), int(round(px))
            rgb = th["gold"] if kind == "W" else (th["accent2"] if kind == "M" else th["accent"])
            glow_tiny(r, c, rgb, 1, 2, 0.34)
            put_s(r, c - 1, "[", rgb)
            put_s(r, c, kind, (255, 255, 255))
            put_s(r, c + 1, "]", rgb)

        # 5. Player Plasma Bolts & Homing Missiles
        for sx, sy, _, _, is_wing in self.shots:
            sr, sc = int(round(sy)), int(round(sx))
            bolt_c = th["good"] if is_wing else (th["gold"] if self.spread_t > 0 else th["accent"])
            put_s(sr, sc, "┃" if (self.spread_t > 0 and not is_wing) else "│", bolt_c)

        for mx, my, _, _, _ in self.missiles:
            mr, mc = int(round(my)), int(round(mx))
            put_s(mr, mc, "▲", (255, 235, 255))
            put_s(mr + 1, mc, "·", th["accent2"])

        # 6. Enemy Crimson Plasma Shots
        for ex, ey, _, _ in self.e_shots:
            er, ec = int(round(ey)), int(round(ex))
            put_s(er, ec, "▾", (255, 105, 105))

        # 7. Multi-Wave Enemies (with HP Pips & White Hit-Flash!)
        for ex, ey, _, _, kind, hp, mhp, _, _, state, fl_t in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            is_fl = fl_t > 0
            if kind == "cruiser":
                cc_core = (255, 255, 255) if is_fl else (_lerp_rgb(th["bad"], th["gold"], pulse_f) if state != "patrol" else th["gold"])
                hull_c = (255, 255, 255) if is_fl else th["warn"]
                # Compact HP bar above cruiser
                hp_s = ("▪" * hp) + ("·" * max(0, mhp - hp))
                for i, ch in enumerate(hp_s):
                    put_s(r - 1, c - len(hp_s) // 2 + i, ch, th["bad"] if i < hp else th["muted"])
                for i, ch in enumerate("╔═◈═╗"):
                    put_s(r, c - 2 + i, ch, cc_core if i == 2 else hull_c)
                put_s(r + 1, c - 1, "◥", th["bad"])
                put_s(r + 1, c, "▼", cc_core)
                put_s(r + 1, c + 1, "◤", th["bad"])
            elif kind == "diver":
                dc = (255, 255, 255) if is_fl else (th["bad"] if state == "dive" else th["warn"])
                if mhp > 1 and hp < mhp:
                    put_s(r - 1, c, "▪", th["bad"])
                for i, ch in enumerate("◥▼◤" if state == "dive" else "╔╬╗"):
                    put_s(r, c - 1 + i, ch, (255, 250, 175) if i == 1 else dc)
            elif kind == "vwing":
                for i, ch in enumerate("╲◈╱"):
                    put_s(r, c - 1 + i, ch, (255, 255, 255) if is_fl else (th["accent"] if i == 1 else (195, 145, 255)))
            else:
                for i, ch in enumerate("▼◈▼"):
                    put_s(r, c - 1 + i, ch, (255, 255, 255) if is_fl else (th["accent2"] if i != 1 else (255, 225, 255)))

        # 8. COLOSSAL MULTI-PART DREADNOUGHT BOSS HULL (Shield Segments + Destructible Weapon Bays + Core!)
        if self.boss is not None:
            b = self.boss
            bc, br = int(round(b["x"])), int(round(b["y"]))
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            is_fl = b["flash_t"] > 0
            core_c = (255, 255, 255) if is_fl else _lerp_rgb(th["gold"] if exposed else th["bad"], (255, 255, 230), pulse_f)
            hull_c = (255, 255, 255) if is_fl else th["warn"]
            arm_c = (255, 255, 255) if is_fl else th["bad"]
            glow_tiny(br, bc, th["gold"] if exposed else th["bad"], 2, 6, 0.36)

            if b["big"]:
                # Massive 25x5 Dreadnought Warship Hull
                for i, ch in enumerate("◢═══╦═══╬═══╦═══◣"):
                    put_s(br - 2, bc - 8 + i, ch, arm_c if ch in ("◢", "◣") else hull_c)
                for i, ch in enumerate("╠═══╬══[◉]══╬═══╣"):
                    put_s(br - 1, bc - 8 + i, ch, core_c if ch in ("[", "◉", "]") else hull_c)
                for i, ch in enumerate("╚═╦═╩═══╬═══╩═╦═╝"):
                    put_s(br, bc - 8 + i, ch, arm_c if ch == "╬" else hull_c)
                put_s(br + 1, bc - 2, "◥", arm_c)
                put_s(br + 1, bc - 1, "═", hull_c)
                put_s(br + 1, bc, "▼", core_c)
                put_s(br + 1, bc + 1, "═", hull_c)
                put_s(br + 1, bc + 2, "◤", arm_c)

                # Visible Energy Shield Segments protecting core while weapon bays are intact!
                if not exposed:
                    sh_c = _lerp_rgb(th["accent"], (210, 255, 255), pulse_f)
                    for dc, ch in enumerate("╰═════╯"):
                        put_s(br + 2, bc - 3 + dc, ch, sh_c)
                else:
                    lbl = "2x CORE!"
                    for i, ch in enumerate(lbl):
                        put_s(br + 2, bc - len(lbl) // 2 + i, ch, core_c)

                # Destructible Port (Left) Weapon Bay + Live HP Bar
                lx = bc - 9
                if b["l_hp"] > 0:
                    lw_c = th["gold"] if b["l_hp"] > b["l_max"] // 2 else th["bad"]
                    l_pips = int(round((b["l_hp"] / max(1, b["l_max"])) * 4))
                    for i in range(4):
                        put_s(br - 2, lx - 3 + i, "▪" if i < l_pips else "·", lw_c if i < l_pips else th["muted"])
                    for i, ch in enumerate("◢══╬"):
                        put_s(br - 1, lx - 3 + i, ch, lw_c)
                    for i, ch in enumerate("║◈═╣"):
                        put_s(br, lx - 3 + i, ch, core_c if ch == "◈" else lw_c)
                    put_s(br + 1, lx - 1, "▼", th["gold"])
                else:
                    put_s(br, lx, "✕", th["muted"])

                # Destructible Starboard (Right) Weapon Bay + Live HP Bar
                rx = bc + 9
                if b["r_hp"] > 0:
                    rw_c = th["gold"] if b["r_hp"] > b["r_max"] // 2 else th["bad"]
                    r_pips = int(round((b["r_hp"] / max(1, b["r_max"])) * 4))
                    for i in range(4):
                        put_s(br - 2, rx + i, "▪" if i < r_pips else "·", rw_c if i < r_pips else th["muted"])
                    for i, ch in enumerate("╬══◣"):
                        put_s(br - 1, rx + i, ch, rw_c)
                    for i, ch in enumerate("╠═◈║"):
                        put_s(br, rx + i, ch, core_c if ch == "◈" else rw_c)
                    put_s(br + 1, rx + 1, "▼", th["gold"])
                else:
                    put_s(br, rx, "✕", th["muted"])
            else:
                for i, ch in enumerate("╠═╬◉╬═╣"):
                    put_s(br, bc - 3 + i, ch, core_c if ch == "◉" else hull_c)
                if b["l_hp"] > 0:
                    put_s(br, bc - 5, "◢", arm_c)
                    put_s(br, bc - 4, "═", hull_c)
                if b["r_hp"] > 0:
                    put_s(br, bc + 4, "═", hull_c)
                    put_s(br, bc + 5, "◣", arm_c)

        # 9. Explosion & Impact Particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put_s(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # 10. TWIN WINGMEN DRONES + DETAILED MULTI-ROW STARFIGHTER (7x3) + SHIELD DOME!
        cx = int(round(self.ship_x))
        cy = max(self.play_top + 1, min(self.play_bot - 1, int(round(self.ship_y))))
        if self.crash_timer > 0:
            glow_tiny(cy, cx, th["bad"], 2, 4, 0.50)
            put_s(cy, cx - 1, "✦", th["bad"])
            put_s(cy, cx, "✕", (255, 240, 190))
            put_s(cy, cx + 1, "✦", th["bad"])
        else:
            # Twin Wingman Drones
            w_col = th["accent2"] if self.missile_t > 0 else (th["gold"] if self.spread_t > 0 else th["good"])
            for wx, wy in ((self.wing_l_x, self.wing_l_y), (self.wing_r_x, self.wing_r_y)):
                wc, wr = int(round(wx)), int(round(wy))
                put_s(wr - 1, wc, "▲", (255, 255, 235))
                put_s(wr, wc - 1, "◢", w_col)
                put_s(wr, wc, "◈", th["accent"])
                put_s(wr, wc + 1, "◣", w_col)

            # Main Flagship Interceptor (7x3 on tall screens, crisp 5x2 on compact)
            ship_glow = th["accent"] if self.shield else th["border"]
            glow_tiny(cy, cx, ship_glow, 1, 3, 0.28)
            wing_c = th["accent2"] if self.missile_t > 0 else (th["accent"] if self.shield else (85, 210, 255))
            gun_c = th["gold"] if self.spread_t > 0 else wing_c
            thr_c = _lerp_rgb(th["warn"], (255, 250, 175), pulse_f)

            if self.hero_tall:
                # Shield Dome cleanly curving around nose without ugly clipping
                if self.shield:
                    sh_c = _lerp_rgb(th["accent"], (215, 255, 255), pulse_f)
                    put_s(cy - 2, cx - 3, "╭", sh_c)
                    put_s(cy - 2, cx - 2, "─", sh_c)
                    put_s(cy - 2, cx - 1, "─", sh_c)
                    put_s(cy - 2, cx, "─", sh_c)
                    put_s(cy - 2, cx + 1, "─", sh_c)
                    put_s(cy - 2, cx + 2, "─", sh_c)
                    put_s(cy - 2, cx + 3, "╮", sh_c)
                # Row cy-1: nose cone + forward cannons
                put_s(cy - 1, cx - 2, "│", gun_c)
                put_s(cy - 1, cx - 1, "◢", wing_c)
                put_s(cy - 1, cx, "▲", (255, 255, 255))
                put_s(cy - 1, cx + 1, "◣", wing_c)
                put_s(cy - 1, cx + 2, "│", gun_c)
                # Row cy: wide swept armored wings + glowing cockpit core
                put_s(cy, cx - 3, "◢", wing_c)
                put_s(cy, cx - 2, "█", gun_c)
                put_s(cy, cx - 1, "█", wing_c)
                put_s(cy, cx, "◈", (255, 255, 255), bg_override=_blend_bg(th["bg"], th["accent"], 0.45))
                put_s(cy, cx + 1, "█", wing_c)
                put_s(cy, cx + 2, "█", gun_c)
                put_s(cy, cx + 3, "◣", wing_c)
                # Row cy+1: twin engine nacelles + plasma thruster flames
                put_s(cy + 1, cx - 2, "◥", wing_c)
                put_s(cy + 1, cx - 1, "▼" if self.ship_vy < -1.0 else "▾", thr_c)
                put_s(cy + 1, cx, "▀", wing_c)
                put_s(cy + 1, cx + 1, "▼" if self.ship_vy < -1.0 else "▾", thr_c)
                put_s(cy + 1, cx + 2, "◤", wing_c)
            else:
                if self.shield:
                    sh_c = _lerp_rgb(th["accent"], (215, 255, 255), pulse_f)
                    put_s(cy - 1, cx - 2, "╭", sh_c)
                    put_s(cy - 1, cx, "─", sh_c)
                    put_s(cy - 1, cx + 2, "╮", sh_c)
                put_s(cy, cx - 2, "◢", wing_c)
                put_s(cy, cx - 1, "▲", gun_c)
                put_s(cy, cx, "◈", (255, 255, 255), bg_override=_blend_bg(th["bg"], th["accent"], 0.4))
                put_s(cy, cx + 1, "▲", gun_c)
                put_s(cy, cx + 2, "◣", wing_c)
                put_s(cy + 1, cx, "▾", thr_c)

        # 11. Floating Popups & Ready CTA
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(self.play_top, min(self.floor_r - 1, int(round(py))))
            self._draw_text(chars, fgs, bgs, ri, int(round(px)), txt, _lerp_rgb(th["bg2"], rgb, min(1.0, ttl * 2.2)), max_c=sw - 1)

        if not self.ever_played and not self.show_help:
            cta = " ▸ [←→↑↓/WASD] FLY · [SPACE] NOVA · [1-3] WINGMEN · [?] HELP ◂ "
            cx0 = max(2, (sw - len(cta)) // 2)
            self._draw_text(chars, fgs, bgs, max(self.play_top + 2, int(self.min_ship_y) - 3), cx0, cta, _lerp_rgb(th["accent"], th["gold"], pulse_f), _blend_bg(th["panel"], th["bg"], 0.25), max_c=sw - 1)

        # 12. Tactical Flight Deck Radar Rail (ALWAYS INSIDE THE h ROWS — NEVER CUT OFF!)
        thr_c = _lerp_rgb(th["warn"], (255, 250, 175), pulse_f)
        for c in range(sw):
            dist = abs(c - cx)
            if c in beam_warn_cols:
                chars[self.floor_r][c] = "!"
                fgs[self.floor_r][c] = th["bad"]
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], th["bad"], 0.30)
            elif self.crash_timer <= 0 and dist == 0:
                chars[self.floor_r][c] = "▲"
                fgs[self.floor_r][c] = thr_c
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], th["warn"], 0.28)
            elif self.crash_timer <= 0 and dist <= 3:
                chars[self.floor_r][c] = "▀" if use_color else "="
                fgs[self.floor_r][c] = th["gold"] if dist == 1 else th["accent"]
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], th["accent"], 0.16)
            else:
                chars[self.floor_r][c] = "─"
                fgs[self.floor_r][c] = th["border"]
                if use_color:
                    bgs[self.floor_r][c] = th["bg"]

        # 13. Live Border Flash
        if self.border_flash > 0 and use_color:
            bf = min(1.0, self.border_flash / 0.30)
            frgb = _lerp_rgb(th["border"], self.border_flash_rgb, bf)
            if self.wide:
                for cc in range(sw):
                    fgs[0][cc] = frgb
                    fgs[h - 1][cc] = frgb
                for rr in range(h):
                    fgs[rr][sw] = frgb

        # 14. Right Command HUD & Persistent Tactical Combat Log (Wide) OR Compact Bars
        nova_ready = self.nova_charge >= 0.99
        fname, _, _ = self.FORMATIONS[self.formation_idx]
        if self.wide:
            hx = self.hud_x + 2
            hw = self.hud_w - 3
            p_bg = th["panel"]
            hdr_bg = _blend_bg(p_bg, th["accent"], 0.16)
            self._draw_text(chars, fgs, bgs, 1, hx, "SPACE BLASTER · SECTOR 9", th["accent"], hdr_bg, w - 1)
            self._draw_text(chars, fgs, bgs, 2, hx, f"WAVE {self.wave} · ARMADA COMMAND", th["gold"] if self.boss else th["muted"], hdr_bg, w - 1)

            r_cur = 4
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SCORE  {int(self.score):06d}", th["gold"], p_bg, w - 1)
            if self.score_delta_t > 0 and self.score_delta_txt:
                self._draw_text(chars, fgs, bgs, r_cur, hx + 15, self.score_delta_txt[: max(0, hw - 15)], self.score_delta_rgb, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"BEST   {int(self.best):06d}  KILLS:{self.kills}", th["text"], p_bg, w - 1)
            r_cur += 2

            bw = max(10, min(20, hw - 10))
            # Nova Beam Gauge
            nf = int(round(self.nova_charge * bw))
            n_lbl = "NOVA BEAM ● READY [SPACE]" if nova_ready else f"NOVA BEAM {int(self.nova_charge * 100):2d}%"
            n_col = _lerp_rgb(th["gold"], (255, 255, 225), pulse_f) if nova_ready else th["gold"]
            self._draw_text(chars, fgs, bgs, r_cur, hx, n_lbl, n_col, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{'█' * nf}{'░' * (bw - nf)}]", th["gold"], p_bg, w - 1)
            r_cur += 2

            # Ship Systems: Shield, Formation, Active Weapon Timers!
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SHIELD  {'● ONLINE' if self.shield else '○ DOWN!'}", th["accent"] if self.shield else th["bad"], p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"WINGMEN [{self.formation_idx + 1}] {fname}", th["good"], p_bg, w - 1)
            r_cur += 1
            sp_w = int(round((self.spread_t / max(0.1, self.spread_max_t)) * 10))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SPREAD  [{'━' * sp_w}{'─' * (10 - sp_w)}] {self.spread_t:3.1f}s", th["gold"] if self.spread_t > 0 else th["muted"], p_bg, w - 1)
            r_cur += 1
            ms_w = int(round((self.missile_t / max(0.1, self.missile_max_t)) * 10))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"MISSILE [{'━' * ms_w}{'─' * (10 - ms_w)}] {self.missile_t:3.1f}s", th["accent2"] if self.missile_t > 0 else th["muted"], p_bg, w - 1)
            r_cur += 2

            # Dreadnought Boss Status OR Boss Countdown
            if self.boss is not None:
                b = self.boss
                exp = b["l_hp"] <= 0 and b["r_hp"] <= 0
                self._draw_text(chars, fgs, bgs, r_cur, hx, "⚠ DREADNOUGHT TELEMETRY", th["bad"], p_bg, w - 1)
                r_cur += 1
                cf = int(round((b["c_hp"] / max(1, b["c_max"])) * bw))
                self._draw_text(chars, fgs, bgs, r_cur, hx, f"CORE [{'█' * cf}{'░' * (bw - cf)}]", th["gold"] if exp else th["bad"], p_bg, w - 1)
                r_cur += 1
                self._draw_text(chars, fgs, bgs, r_cur, hx, f"PORT:{b['l_hp']}/{b['l_max']}  STBD:{b['r_hp']}/{b['r_max']}  {'2x!' if exp else 'SHD'}", th["gold"] if exp else th["warn"], p_bg, w - 1)
                r_cur += 2
            else:
                rem = max(0, self.next_boss_kills - self.kills)
                self._draw_text(chars, fgs, bgs, r_cur, hx, f"DREADNOUGHT IN {rem} KILLS", th["warn"], p_bg, w - 1)
                r_cur += 2

            # Persistent Tactical Combat Log
            log_space = (h - 4) - r_cur
            if log_space >= 3:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "── TACTICAL COMBAT LOG ──", th["accent"], p_bg, w - 1)
                r_cur += 1
                for msg, lcol in self.log_lines[-(log_space):]:
                    if r_cur >= h - 3:
                        break
                    self._draw_text(chars, fgs, bgs, r_cur, hx, f"▸ {msg[: max(1, hw - 2)]}", lcol, p_bg, w - 1)
                    r_cur += 1

            self._draw_text(chars, fgs, bgs, h - 2, hx, "[WASD] Fly [Space] Nova [1-3] Wing [?]", th["muted"], p_bg, w - 1)
        else:
            nf = int(round(self.nova_charge * 6))
            left_h = "NOVA READY!" if nova_ready else f"NOVA [{'━' * nf}{'─' * (6 - nf)}]"
            self._draw_text(chars, fgs, bgs, 0, 1, left_h, th["gold"], max_c=w - 1)
            if self.boss is not None:
                b = self.boss
                bf = int(round((b["c_hp"] / max(1, b["c_max"])) * 6))
                mid_h = f"BOSS [{'█' * bf}{'░' * (6 - bf)}]"
                mcol = th["bad"]
            else:
                tags = [f"[{self.formation_idx + 1}]"]
                if self.shield:
                    tags.append("[S]")
                if self.spread_t > 0:
                    tags.append(f"W:{self.spread_t:.0f}s")
                if self.missile_t > 0:
                    tags.append(f"M:{self.missile_t:.0f}s")
                mid_h = " ".join(tags)
                mcol = th["accent"]
            right_h = f"W{self.wave} K:{self.kills} · {int(self.score):05d}"
            rx = max(len(left_h) + 2, w - len(right_h) - 1)
            mx = len(left_h) + 3
            if mx + len(mid_h) + 2 < rx:
                self._draw_text(chars, fgs, bgs, 0, mx, mid_h, mcol, max_c=rx - 1)
            self._draw_text(chars, fgs, bgs, 0, rx, right_h, th["gold"], max_c=w - 1)

            last_msg, last_col = self.log_lines[-1] if self.log_lines else ("READY", th["text"])
            hint = "[1-3] Wing · [Space] Nova · [?] Help"
            hx_r = max(2, w - len(hint) - 1)
            self._draw_text(chars, fgs, bgs, h - 1, 1, f"▸ {last_msg}", last_col, max_c=hx_r - 2)
            self._draw_text(chars, fgs, bgs, h - 1, hx_r, hint, th["muted"], max_c=w - 1)

        if self.show_help:
            self._draw_help_overlay(chars, fgs, bgs)

        if not use_color:
            return ["".join(row) for row in chars]

        rows = []
        cache = self._ansi_cache
        for r in range(h):
            out = []
            append = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            for ch, fg, bg in zip(chars[r], fgs[r], bgs[r]):
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg or bg != cur_bg:
                        key = (fg, bg)
                        esc = cache.get(key)
                        if esc is None:
                            if fg is None:
                                esc = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            else:
                                esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            if len(cache) > 8192:
                                cache.clear()
                            cache[key] = esc
                        append(esc)
                        cur_fg = fg
                        cur_bg = bg
                append(ch)
            append("\x1b[0m")
            rows.append("".join(out))
        return rows
