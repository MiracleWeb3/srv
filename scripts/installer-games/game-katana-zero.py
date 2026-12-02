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


def _bresenham(x0, y0, x1, y1, limit=320):
    pts = []
    dx = abs(x1 - x0)
    dy = -abs(y1 - y0)
    sx = 1 if x0 < x1 else -1
    sy = 1 if y0 < y1 else -1
    err = dx + dy
    x, y = x0, y0
    for _ in range(limit):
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


DEFAULT_THEME = {
    "key": "new_mecca",
    "name": "NEW MECCA NOIR",
    "bg": (9, 8, 20),
    "bg2": (18, 12, 34),
    "panel": (14, 12, 28),
    "border": (86, 54, 122),
    "text": (238, 244, 255),
    "muted": (132, 126, 168),
    "accent": (64, 240, 255),
    "accent2": (255, 62, 204),
    "good": (98, 248, 162),
    "warn": (255, 194, 72),
    "bad": (255, 56, 88),
    "gold": (255, 228, 92),
}


class Game:
    V2_KEYS = True
    TITLE = "KATANA ZERO"
    CONTROLS = "[Space/→/Enter] Слэш · [↑/W] Прыжок×2 · [←/A] Перекат · [↓/S] Дроп · [x/c] Chronos · [r] Рестарт · [?] Легенда"

    RANKS = (
        ("D", (145, 160, 200)),
        ("C", (85, 230, 255)),
        ("B", (105, 255, 165)),
        ("A", (255, 225, 85)),
        ("S", (255, 85, 235)),
        ("S+", (255, 250, 200)),
    )

    NEON_SIGNS = ("ZERO", "MECCA", "NOIR", "CHRONO", "NEO-9", "RAMEN", "VHS", "BLADE")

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
        self.border_flash_col = 201
        self.border_flash_rgb = self.theme["accent2"]
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.slash_buf_t = 0.0
        self.drop_through_t = 0.0
        self.jumps_used = 0
        self.air_dash_used = 0
        self.slash_timer = 0.0
        self.slash_cd = 0.0
        self.slash_dir = "fwd"
        self.roll_t = 0.0
        self.roll_cd = 0.0

        self.chronos = 1.0
        self.slow_active = False
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.rewind_t = 0.0

        self.kills = 0
        self.deflects = 0
        self.combo = 1
        self.combo_timer = 0.0
        self.combo_max_t = 4.4
        self.speed = 23.0
        self.t = 0.0
        self.track_phase = 0.0
        self.sky_phase = 0.0
        self.next_spawn = 16.0
        self.next_balcony = 12.0
        self.score_delta_txt = ""
        self.score_delta_t = 0.0
        self.score_delta_rgb = self.theme["gold"]
        self.last_death_reason = "NONE"

        self.balconies = []     # [x, width, elev]
        self.enemies = []       # [x, kind, tele_t, fired, alive, elev, aim_x, aim_y]
        self.bullets = []       # [x, y_elev, vx, vy, reflected]
        self.deflect_trails = [] # [x0, y0, x1, y1, ttl, max_ttl]
        self.scars = []         # [x, row, ttl, max_ttl, rgb, is_air]
        self.particles = []     # [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.popups = []        # [x, row, txt, ttl, rgb]
        self.rain = []          # [x, y, spd, layer]
        self.pagodas = []       # (x, w, h, tiers, sign_txt, sign_col_idx)

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._bg_bg_chronos = []

        self._compute_layout()
        self._build_pagodas()
        self._build_rain()
        self._rebuild_bg()
        self._log("NEW MECCA RAIN DISTRICT · TAPE READY", self.theme["accent2"])
        self._log("SPACE SLASH · [←] ROLL · [X] CHRONOS", self.theme["accent"])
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
        self.ground = self.floor_r - 1
        self.hero_h = 3 if self.h >= 22 else 2
        self.px = max(13, min(28, int(self.stage_w * 0.16)))
        # Engagement horizon keeps tempo razor-sharp even on 240-wide ultrawide!
        self.combat_edge = min(float(self.stage_w + 2), float(self.px + 96))

    def _build_pagodas(self):
        self.sky_len = max(180, self.stage_w * 2)
        rng = random.Random(1989 + self.stage_w + self.h)
        self.pagodas = []
        x = 2
        max_h = max(5, int((self.floor_r - 3) * 0.62))
        idx = 0
        while x < self.sky_len - 24:
            pw = rng.randint(10, 17) if self.stage_w >= 90 else rng.randint(8, 12)
            ph = rng.randint(max(5, max_h // 2), max_h)
            tiers = 3 if ph >= 14 else (2 if ph >= 8 else 1)
            sign = self.NEON_SIGNS[idx % len(self.NEON_SIGNS)] if rng.random() < 0.72 else ""
            col_i = idx % 3
            self.pagodas.append((x, pw, ph, tiers, sign, col_i))
            x += pw + rng.randint(5, 9)
            idx += 1

    def _build_rain(self):
        cnt = max(18, min(96, (self.stage_w * self.h) // 58))
        self.rain = [
            [
                random.uniform(0, self.stage_w),
                random.uniform(1, max(2, self.floor_r)),
                random.uniform(14.0, 24.0) if (i % 3 != 0) else random.uniform(7.0, 12.0),
                1 if (i % 3 != 0) else 0,
            ]
            for i in range(cnt)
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

    def _set_border_flash(self, dur, rgb, col256=201):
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
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        self.y = max(0.0, min(float(max(4, self.ground - 3)), self.y))
        self._build_pagodas()
        self._build_rain()
        self._ansi_cache.clear()
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg0 = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        acc = th["accent"]
        acc2 = th["accent2"]

        ch_grid = []
        fg_grid = []
        bg_grid = []
        ch_chronos_bg = []

        noir_bot = _blend_bg(bg2, acc2, 0.14)
        hud_hdr_bg = _blend_bg(panel, acc2, 0.16)
        chr_top = _rgb(6, 18, 36)
        chr_bot = _rgb(14, 42, 72)

        for r in range(h):
            t_v = r / max(1, h - 1)
            if r == 0:
                row_bg = _blend_bg(panel, bg0, 0.35)
                row_bg_c = _rgb(8, 22, 42)
            elif r < self.floor_r:
                row_bg = _lerp_rgb(bg0, noir_bot, t_v * t_v)
                scan_shift = -5 if (r % 2 == 1) else 5
                cb = _lerp_rgb(chr_top, chr_bot, t_v)
                row_bg_c = _rgb(cb[0], cb[1] + scan_shift, cb[2] + scan_shift)
            else:
                row_bg = _blend_bg(bg0, acc2, 0.10)
                row_bg_c = _rgb(10, 30, 52)

            ch_row = [" "] * w
            fg_row = [None] * w
            bg_row = [row_bg] * w
            bg_row_c = [row_bg_c] * w

            if self.wide:
                div_c = self.stage_w
                ch_row[div_c] = "┃"
                fg_row[div_c] = border
                bg_row[div_c] = panel
                bg_row_c[div_c] = panel
                p_bg = hud_hdr_bg if r in (1, 2) else panel
                for cc in range(self.hud_x, w):
                    bg_row[cc] = p_bg
                    bg_row_c[cc] = p_bg
                if r == 0:
                    ch_row[div_c] = "┳"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "━"
                        fg_row[cc] = border
                        bg_row[cc] = panel
                        bg_row_c[cc] = panel
                elif r == h - 1:
                    ch_row[div_c] = "┻"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "━"
                        fg_row[cc] = border
                        bg_row[cc] = panel
                        bg_row_c[cc] = panel
                elif r in (3, h - 3):
                    ch_row[div_c] = "┣"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "─"
                        fg_row[cc] = border

            ch_grid.append(ch_row)
            fg_grid.append(fg_row)
            bg_grid.append(bg_row)
            ch_chronos_bg.append(bg_row_c)

        if self.wide:
            top_bar = " ◈ NEW MECCA · NEO-NOIR RAIN DISTRICT · TAPE 04 ◈ "
            for cc in range(self.stage_w):
                ch_grid[0][cc] = "━"
                fg_grid[0][cc] = border
                bg_grid[0][cc] = panel
                ch_chronos_bg[0][cc] = panel
                ch_grid[h - 1][cc] = "━"
                fg_grid[h - 1][cc] = border
                bg_grid[h - 1][cc] = panel
                ch_chronos_bg[h - 1][cc] = panel
            sx = max(2, (self.stage_w - len(top_bar)) // 2)
            for i, ch in enumerate(top_bar):
                if sx + i < self.stage_w - 1:
                    ch_grid[0][sx + i] = ch
                    fg_grid[0][sx + i] = acc2 if ch == "◈" else th["text"]

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid
        self._bg_bg_chronos = ch_chronos_bg

    def _reset_run(self):
        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.slash_buf_t = 0.0
        self.drop_through_t = 0.0
        self.jumps_used = 0
        self.air_dash_used = 0
        self.slash_timer = 0.0
        self.slash_cd = 0.0
        self.roll_t = 0.0
        self.roll_cd = 0.0
        self.chronos = 1.0
        self.slow_active = False
        self.crash_timer = 0.0
        self.rewind_t = 0.0
        self.speed = 23.0
        self.combo = 1
        self.combo_timer = 0.0
        self.bullets = []
        self.deflect_trails = []
        self.scars = []
        self.particles = []
        self.popups = []
        self.balconies = []
        self.enemies = []

        # Populated opening wave right inside combat zone (zero 10-second walk!)
        ex1 = float(min(self.stage_w - 10, self.px + 32))
        ex2 = float(min(self.stage_w - 6, self.px + 54))
        self.enemies.append([ex1, "gunner", 0.72, False, True, 0.0, float(self.px), 1.5])
        self.enemies.append([ex2, "guard", 0.0, False, True, 0.0, float(self.px), 1.5])
        if self.ground >= 10:
            belev = 5.0 if self.ground >= 13 else 4.0
            bx0 = float(min(self.stage_w - 16, self.px + 38))
            self.balconies.append([bx0, 16, belev])
            self.enemies.append([bx0 + 10.0, "sniper", 0.88, False, True, belev, float(self.px), 1.5])
            if self.stage_w >= 100 and self.ground >= 18:
                bx1 = float(min(self.stage_w - 14, self.px + 72))
                self.balconies.append([bx1, 15, 9.0])
                self.enemies.append([bx1 + 9.0, "sniper", 1.05, False, True, 9.0, float(self.px), 1.5])
        self.next_spawn = 16.0
        self.next_balcony = 20.0

    def _rank_info(self):
        idx = min(len(self.RANKS) - 1, max(0, self.combo - 1))
        return self.RANKS[idx]

    def _sparks(self, x, y, count, rgb0, rgb1=(125, 18, 72)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.46)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.4),
                random.uniform(-17.0, 15.0),
                random.uniform(-2.0, 11.0),
                random.choice(("✦", "✧", "╱", "╲", "*", "·")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.80, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _activate_player(self):
        if not self.ever_played:
            self.ever_played = True
            self.score = 0.0
            self.kills = 0
            self.deflects = 0
            self.combo = 1
            self.combo_timer = 0.0
            # Ensure fair drop-in: clear any point-blank incoming bullet
            self.bullets = [b for b in self.bullets if b[4] or abs(b[0] - self.px) > 12.0]
            self._log("TAPE LIVE! SLASH & DEFLECT!", self.theme["good"])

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
            self.kills = 0
            self.deflects = 0
            self.last_death_reason = "NONE"
            self._reset_run()
            self._set_border_flash(0.18, self.theme["accent"], 51)
            self._log("TAPE REWOUND · FRESH RUN", self.theme["accent"])
            self.sfx.play("select")
            return

        if self.crash_timer > 0:
            if action in ("space", "enter", "action"):
                self.crash_timer = 0.0
                self.rewind_t = 0.0
                self._reset_run()
                self.sfx.play("select")
            return

        if action in ("space", "enter", "right", "action"):
            self._activate_player()
            self.slash_buf_t = 0.13
            self._slash(from_user=True)
        elif action in ("up", "jump"):
            self._activate_player()
            self.jump_buf_t = 0.13
            self._jump(from_user=True)
        elif action == "left":
            self._activate_player()
            self._roll(from_user=True)
        elif action == "down":
            self._activate_player()
            if self.y > 0.35:
                # Drop through elevated balcony catwalk!
                self.drop_through_t = 0.28
                self.on_surface = False
                self.vy = min(self.vy, -20.0)
                self._sparks(self.px, self.y, 4, self.theme["accent"], self.theme["border"])
                self.sfx.play("jump")
            else:
                self._toggle_chronos(from_user=True)
        elif action == "slow":
            self._activate_player()
            self._toggle_chronos(from_user=True)

    def _toggle_chronos(self, from_user=False):
        if self.slow_active:
            self.slow_active = False
            self._log("CHRONOS DISENGAGED · 1.0x REALTIME", self.theme["muted"])
            if from_user:
                self.sfx.play("select")
        elif self.chronos > 0.12:
            self.slow_active = True
            self._set_border_flash(0.22, self.theme["accent"], 51)
            self._log("CHRONOS ENGAGED · 0.25x BULLET-TIME", self.theme["accent"])
            if from_user:
                self.sfx.play("slowmo")
        else:
            self._log("CHRONOS EMPTY · RECHARGING...", self.theme["warn"])

    def _roll(self, from_user=False):
        if self.roll_cd > 0 or self.roll_t > 0:
            return False
        self.roll_t = 0.30
        self.roll_cd = 0.56
        self._set_border_flash(0.14, self.theme["accent"], 51)
        self._sparks(self.px - 1.5, self.y + 0.4, 7, self.theme["accent"], self.theme["accent2"])
        if from_user:
            self.sfx.play("jump")
            self._popup(self.px + 2, max(2, self.ground - int(round(self.y)) - 3), "ROLL!", self.theme["accent"])
            self._log("DODGE ROLL · I-FRAMES ACTIVE", self.theme["accent"])
        return True

    def _jump(self, from_user=False):
        max_jumps = 2
        tall_vy = 19.8 if self.ground >= 16 else 17.6
        if self.on_surface or self.y <= 0.12 or self.coyote_t > 0.0:
            self.vy = tall_vy
            self.on_surface = False
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self.jumps_used = 1
            self._sparks(self.px - 1.0, self.y + 0.2, 5, self.theme["accent2"], self.theme["border"])
            if from_user:
                self.sfx.play("jump")
            return True
        if self.jumps_used < max_jumps:
            self.vy = tall_vy * 0.90
            self.jumps_used = 2
            self.jump_buf_t = 0.0
            self._sparks(self.px - 1.0, self.y, 7, self.theme["accent"], self.theme["accent2"])
            if from_user:
                self.sfx.play("boost")
            return True
        return False

    def _slash(self, from_user=False):
        if self.slash_cd > 0:
            return False
        is_air = (not self.on_surface) and self.y > 0.30
        self.slash_buf_t = 0.0
        self.slash_timer = 0.24
        self.slash_cd = 0.23
        self.slash_dir = "air" if is_air else "fwd"

        if is_air and self.air_dash_used == 0:
            self.air_dash_used = 1
            self.vy = max(self.vy, 13.0 if self.ground >= 16 else 10.0)
            self._sparks(self.px + 2.5, self.y + 1.5, 9, self.theme["accent"], self.theme["accent2"])
        else:
            self._sparks(self.px + 3.5, self.y + 1.0, 6, (220, 255, 255), self.theme["accent"])

        if from_user:
            self.sfx.play("slash")

        reach_x = 11.4 if is_air else 10.6
        y_lo = self.y - (1.4 if is_air else 0.9)
        y_hi = self.y + (4.6 if is_air else 3.2)

        # 1. Deflect bullets with smart target-lock redirect & blazing cyan laser trail!
        deflected_any = False
        for b in self.bullets:
            if not b[4] and (self.px - 2.0 <= b[0] <= self.px + reach_x) and (y_lo <= b[1] <= y_hi):
                b[4] = True
                # Smart target-lock redirect toward nearest live shooter in front!
                target_e = None
                best_dist = 999.0
                for e in self.enemies:
                    if e[4] and e[1] in ("sniper", "gunner") and e[0] > b[0] - 2.0:
                        d = math.hypot(e[0] - b[0], (e[5] + 1.2 - b[1]) * 1.8)
                        if d < best_dist:
                            best_dist = d
                            target_e = e
                spd = max(46.0, math.hypot(b[2], b[3]) * 1.55)
                if target_e is not None:
                    # Lead moving target slightly so deflected sniper shots reliably connect!
                    lead_t = best_dist / max(10.0, spd)
                    tx = max(b[0] + 4.0, target_e[0] - self.speed * lead_t * 0.65)
                    ty = target_e[5] + 1.2
                    dx, dy = tx - b[0], ty - b[1]
                    dn = max(1.0, math.hypot(dx, dy))
                    b[2] = (dx / dn) * spd
                    b[3] = (dy / dn) * spd
                    self.deflect_trails.append([b[0], b[1], tx, ty, 0.34, 0.34])
                else:
                    b[2] = abs(b[2]) * 1.55
                    b[3] = -b[3] * 1.55
                    self.deflect_trails.append([b[0], b[1], min(float(self.stage_w - 2), b[0] + 24.0), max(0.5, b[1] + b[3] * 0.4), 0.30, 0.30])

                deflected_any = True
                self.deflects += 1
                self.air_dash_used = 0
                pts = 85 * self.combo
                self.score += pts
                self.combo = min(6, self.combo + 1)
                self.combo_timer = self.combo_max_t
                self.hitstop_t = 0.050
                self._shake(0.15, 1.15)
                self._set_border_flash(0.22, self.theme["accent"], 51)
                self._flash_score(f"+{pts} DEFLECT", self.theme["accent"])
                brow = max(2, min(self.ground, self.ground - int(round(b[1]))))
                self.scars.append([b[0], brow, 0.42, 0.42, self.theme["accent"], is_air])
                self._sparks(b[0], b[1], 14, (240, 255, 255), self.theme["accent"])
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._popup(b[0], max(2, brow - 1), "AIR DEFLECT!" if is_air else "DEFLECT!", self.theme["accent"])
                    self._log(f"{'AIR ' if is_air else ''}BULLET DEFLECT +{pts} (RANK {self._rank_info()[0]})", self.theme["accent"])

        # 2. Slice Enemies (and warn clearly if hitting an armored Mine!)
        sliced_count = 0
        for e in self.enemies:
            if not e[4]:
                continue
            eelev = e[5]
            if e[1] == "mine":
                if (self.px - 1.0 <= e[0] <= self.px + reach_x - 1.5) and abs(self.y - eelev) <= 1.6:
                    self._sparks(e[0], eelev + 0.5, 6, self.theme["warn"], self.theme["bad"])
                    if from_user:
                        self.sfx.play("deflect")
                        self._popup(e[0], max(2, self.ground - 2), "JUMP / ROLL!", self.theme["warn"])
                        self._log("ARMORED MINE! JUMP [↑] OR ROLL [←]", self.theme["warn"])
                continue
            if (self.px - 1.8 <= e[0] <= self.px + reach_x) and (y_lo <= eelev + 1.0 <= y_hi + 0.8):
                e[4] = False
                sliced_count += 1
                self.kills += 1
                self.air_dash_used = 0
                is_sniper = e[1] == "sniper"
                pts = (100 if is_sniper else 60) * self.combo
                self.score += pts
                prev_rank = self._rank_info()[0]
                self.combo = min(6, self.combo + 1)
                self.combo_timer = self.combo_max_t
                new_rank, rcol = self._rank_info()
                self.hitstop_t = max(self.hitstop_t, 0.048)
                self._shake(0.15, 1.15)
                self._set_border_flash(0.20, self.theme["gold"] if new_rank == "S+" else self.theme["accent2"], 201)
                erow = max(2, min(self.ground, self.ground - int(round(eelev)) - 1))
                self.scars.append([e[0], erow, 0.48, 0.48, self.theme["accent2"], is_air])
                self._sparks(e[0], eelev + 1.0, 12, self.theme["accent2"], self.theme["bad"])
                self._sparks(e[0], eelev + 1.0, 8, (215, 255, 255), self.theme["accent"])
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    if not deflected_any and sliced_count == 1:
                        self.sfx.play("coin")
                    if new_rank != prev_rank and new_rank in ("A", "S", "S+"):
                        tag = f"RANK {new_rank}! +{pts}"
                        pcol = rcol
                        self._log(f"STYLE UP -> RANK {new_rank}! (+{pts})", rcol)
                    elif is_sniper and is_air:
                        tag = f"AIR CLEAVE +{pts}"
                        pcol = self.theme["accent"]
                        self._log(f"AIR CLEAVE SNIPER +{pts} · DASH RESET!", pcol)
                    elif sliced_count >= 2:
                        tag = f"MULTI SLASH +{pts}"
                        pcol = self.theme["gold"]
                        self._log(f"MULTI SLASH x{sliced_count} (+{pts})", pcol)
                    else:
                        tag = f"SLASH +{pts}"
                        pcol = self.theme["accent2"]
                        self._log(f"{e[1].upper()} ELIMINATED +{pts}", pcol)
                    self._flash_score(f"+{pts}", pcol)
                    self._popup(e[0], max(2, erow - 1), tag, pcol)
        return True

    def _spawn_balcony(self):
        tiers = [5.0]
        if self.ground >= 20:
            tiers.append(10.0)
        if self.ground >= 30:
            tiers.append(14.0)
        belev = random.choice(tiers) if self.ground >= 13 else 4.0
        bw = random.randint(14, 20)
        bx = self.combat_edge + 4.0
        self.balconies.append([bx, bw, belev])
        if random.random() < 0.88:
            sx = bx + random.uniform(4.5, max(5.5, bw - 3.5))
            self.enemies.append([sx, "sniper", 0.82, False, True, belev, float(self.px), 1.5])
        self.next_balcony = float(bw) + random.uniform(16.0, 25.0)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        if self.show_help:
            return

        self.border_flash = max(0.0, self.border_flash - dt)
        self.slash_timer = max(0.0, self.slash_timer - dt)
        self.slash_cd = max(0.0, self.slash_cd - dt)
        self.roll_t = max(0.0, self.roll_t - dt)
        self.roll_cd = max(0.0, self.roll_cd - dt)
        self.drop_through_t = max(0.0, self.drop_through_t - dt)
        self.score_delta_t = max(0.0, self.score_delta_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.rewind_t = max(0.0, self.rewind_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0 and self.combo > 1:
                self.combo = 1
                self._log("COMBO EXPIRED -> RANK D", self.theme["muted"])

        # Chronos bullet-time toggle energy management
        if self.slow_active:
            self.chronos = max(0.0, self.chronos - dt * 0.40)
            w_dt = dt * 0.25
            if self.chronos <= 0.01:
                self.slow_active = False
                self._log("CHRONOS DEPLETED · BACK TO 1.0x", self.theme["warn"])
                if self.ever_played:
                    self.sfx.play("select")
        else:
            self.chronos = min(1.0, self.chronos + dt * 0.22)
            w_dt = dt

        # Rain physics (slows dramatically in Chronos!)
        for drop in self.rain:
            drop[0] = (drop[0] - drop[2] * 0.36 * w_dt) % self.stage_w
            drop[1] += drop[2] * w_dt
            if drop[1] >= self.floor_r:
                drop[1] = 1.0
                drop[0] = random.uniform(0, self.stage_w)

        self.particles = [
            [p[0] + p[2] * w_dt, p[1] + p[3] * w_dt, p[2], p[3] - 12.0 * w_dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * w_dt < self.stage_w
        ]
        self.scars = [
            [s[0] - self.speed * w_dt * 0.45, s[1], s[2] - dt, s[3], s[4], s[5]]
            for s in self.scars if s[2] - dt > 0 and s[0] > -4
        ]
        self.deflect_trails = [
            [tr[0] - self.speed * w_dt * 0.25, tr[1], tr[2] - self.speed * w_dt * 0.25, tr[3], tr[4] - dt, tr[5]]
            for tr in self.deflect_trails if tr[4] - dt > 0
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.9, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Pre-input showcase warm-up so player sees samurai combat before dropping in
        if not self.ever_played:
            for b in self.bullets:
                if not b[4] and 1.0 <= b[0] - self.px <= 9.0 and abs(b[1] - (self.y + 1.2)) <= 2.6:
                    self._slash(False)
                    break
            for e in self.enemies:
                if not e[4]:
                    continue
                dx = e[0] - self.px
                if e[1] == "mine" and 2.0 <= dx <= 6.8 and self.y <= 0.15:
                    self._jump(False)
                    break
                if e[1] in ("gunner", "guard") and 1.2 <= dx <= 8.5 and abs(e[5] - self.y) <= 2.0:
                    self._slash(False)
                    break

        # Coyote time & input buffers (zero dropped slashes or jumps!)
        if self.on_surface:
            self.coyote_t = 0.10
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            self._jump(from_user=self.ever_played)
        if self.slash_buf_t > 0:
            self.slash_buf_t = max(0.0, self.slash_buf_t - dt)
            if self.slash_cd <= 0:
                self._slash(from_user=self.ever_played)

        # Physics + balcony catwalk landing
        prev_y = self.y
        self.vy -= 44.0 * dt
        self.y += self.vy * dt
        self.on_surface = False

        if self.drop_through_t <= 0 and self.vy <= 0:
            for bx, bw, belev in self.balconies:
                if bx - 1.4 <= self.px <= bx + bw + 0.8:
                    if prev_y >= belev - 0.55 and self.y <= belev + 0.15:
                        self.y = float(belev)
                        self.vy = 0.0
                        self.on_surface = True
                        self.jumps_used = 0
                        self.air_dash_used = 0
                        break

        max_y = float(max(5, self.ground - self.hero_h))
        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.on_surface = True
            self.jumps_used = 0
            self.air_dash_used = 0
        elif self.y > max_y:
            self.y = max_y
            self.vy = min(self.vy, 0.0)

        move = self.speed * w_dt
        self.track_phase += move
        self.sky_phase = (self.sky_phase + move * 0.22) % max(1, self.sky_len)
        self.score += w_dt * 18.0 * (1.0 + 0.18 * (self.combo - 1))
        self.speed = min(34.0, 23.0 + self.kills * 0.40)
        if self.ever_played and int(self.score) > self.best:
            self.best = int(self.score)

        self.balconies = [[b[0] - move, b[1], b[2]] for b in self.balconies if b[0] + b[1] - move > -4]

        for e in self.enemies:
            if not e[4]:
                continue
            spd_mult = 1.38 if e[1] == "guard" else 1.0
            e[0] -= move * spd_mult
            # Engage within active combat range (fixes 6-second empty cross-screen shot!)
            if e[1] == "gunner" and not e[3] and self.px + 6 < e[0] < self.combat_edge - 8:
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    self.bullets.append([e[0] - 2.2, e[5] + 1.4, -38.0, 0.0, False])
            elif e[1] == "sniper" and not e[3] and self.px + 8 < e[0] < self.combat_edge - 4:
                if e[2] > 0.22:
                    e[6] = float(self.px)
                    e[7] = float(self.y + 1.2)
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    dx = e[6] - (e[0] - 2.0)
                    dy = e[7] - (e[5] + 1.4)
                    dist = max(1.0, math.hypot(dx, dy * 1.7))
                    spd = 39.0
                    bvx = (dx / dist) * spd
                    bvy = (dy / dist) * (spd * 0.72)
                    self.bullets.append([e[0] - 2.0, e[5] + 1.4, bvx, bvy, False])

        self.enemies = [e for e in self.enemies if e[4] and e[0] > -4]

        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * w_dt
            b[1] += b[3] * w_dt
            if not (0 <= b[0] < self.stage_w and -0.5 <= b[1] <= self.ground + 1.0):
                continue
            if b[4]:
                hit_enemy = False
                for e in self.enemies:
                    if e[4] and e[1] != "mine" and abs(e[0] - b[0]) <= 3.2 and abs((e[5] + 1.2) - b[1]) <= 2.2:
                        e[4] = False
                        hit_enemy = True
                        self.kills += 1
                        is_sniper = e[1] == "sniper"
                        pts = (175 if is_sniper else 120) * self.combo
                        self.score += pts
                        self.combo = min(6, self.combo + 1)
                        self.combo_timer = self.combo_max_t
                        self.hitstop_t = 0.048
                        self._shake(0.15, 1.15)
                        erow = max(2, min(self.ground, self.ground - int(round(e[5])) - 1))
                        self.scars.append([e[0], erow, 0.45, 0.45, self.theme["accent"], is_sniper])
                        self._sparks(e[0], e[5] + 1.0, 16, (220, 255, 255), self.theme["accent"])
                        if self.ever_played:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("coin")
                            lbl = f"SNIPER COUNTER +{pts}" if is_sniper else f"COUNTER +{pts}"
                            self._popup(e[0], max(2, erow - 1), lbl, self.theme["good"])
                            self._flash_score(f"+{pts} COUNTER", self.theme["good"])
                            self._log(f"{'SNIPER ' if is_sniper else ''}DEFLECT KILL +{pts}!", self.theme["good"])
                        break
                if hit_enemy:
                    continue
            kept_b.append(b)
        self.bullets = kept_b

        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["gunner", "guard", "mine"], weights=[44, 36, 20])[0]
            self.enemies.append([self.combat_edge + 2.0, kind, 0.56, False, True, 0.0, float(self.px), 1.4])
            self.next_spawn = random.uniform(20.0, 29.0)

        if self.ground >= 10:
            self.next_balcony -= move
            if self.next_balcony <= 0:
                self._spawn_balcony()

        # Player hazard collisions (Roll i-frames pass safely through mines, bullets, enemies!)
        hit_reason = None
        if self.roll_t <= 0:
            if self.slash_timer <= 0:
                for b in self.bullets:
                    if not b[4] and abs(b[0] - self.px) <= 1.65 and abs(b[1] - (self.y + 1.2)) <= 1.55:
                        hit_reason = "ENEMY BULLET"
                        break
            if not hit_reason:
                for e in self.enemies:
                    if not e[4]:
                        continue
                    if e[1] == "mine":
                        if abs(e[0] - self.px) <= 1.65 and abs(self.y - e[5]) < 0.85:
                            hit_reason = "PROXIMITY MINE"
                            break
                    elif self.slash_timer <= 0 and abs(e[0] - self.px) <= 1.65 and abs(self.y - e[5]) < 1.65:
                        hit_reason = f"{e[1].upper()} STRIKE"
                        break

        if hit_reason:
            if not self.ever_played:
                self._slash(False)
            else:
                self.best = max(self.best, int(self.score))
                self.last_death_reason = hit_reason
                self._log(f"HIT BY {hit_reason} · ◄◄ VHS REWIND", self.theme["bad"])
                self._flash_score("REWIND!", self.theme["bad"])
                self.score = 0.0
                self.kills = 0
                self.combo = 1
                self.combo_timer = 0.0
                self.slow_active = False
                self.crash_timer = 0.42
                self.rewind_t = 0.42
                self.hitstop_t = 0.045
                self._shake(0.28, 1.5)
                self._set_border_flash(0.36, self.theme["bad"], 196)
                self.sfx.play("crash")
                self.bullets = []
                self.enemies = [e for e in self.enemies if e[0] > self.px + 20]
                self._sparks(self.px, self.y + 1.0, 18, (255, 235, 190), self.theme["bad"])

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
            ("KATANA ZERO · NEW MECCA NEO-NOIR RAIN DISTRICT", th["accent2"]),
            ("", th["text"]),
            ("  ЦЕЛЬ: Рассекай врагов, отражай пули катаной и держи RANK S+!", th["gold"]),
            ("  Воздушное убийство или дефлект МГНОВЕННО сбрасывает Air-Dash!", th["accent"]),
            ("", th["text"]),
            ("  СИМВОЛЫ СЦЕНЫ:", th["accent2"]),
            ("   ◈ / ◉      Снайпер на балконе / Стрелок (отражай пули!)", th["bad"]),
            ("   ◢▲◣        Бронированная Мина — ТОЛЬКО Прыжок или Перекат!", th["warn"]),
            ("   ╱ ━ ▶      Отражённая пуля — автонаводится обратно в стрелка!", th["accent"]),
            ("   ◎          Точка идеального парирования в Chronos Bullet-Time", th["gold"]),
            ("", th["text"]),
            ("  УПРАВЛЕНИЕ:", th["accent"]),
            ("   [Space / → / Enter / Z]  Катана Слэш · Air-Dash в воздухе", th["text"]),
            ("   [↑ / W]                  Двойной прыжок на балконы", th["text"]),
            ("   [← / A]                  Перекат (Roll) с неуязвимостью!", th["text"]),
            ("   [↓ / S]                  Спрыгнуть с балкона (или Chronos)", th["text"]),
            ("   [X / C]                  Вкл/Выкл Chronos 0.25x (Bullet-Time)", th["text"]),
            ("   [r] Мгновенный рестарт   [?] / [Esc] / [Space] Закрыть", th["muted"]),
        ]
        box_h = min(self.h - 2, len(lines) + 2)
        r0 = max(1, (self.h - box_h) // 2)
        c0 = max(2, (self.w - box_w) // 2)
        modal_bg = _blend_bg(th["panel"], th["bg"], 0.22)
        b_col = th["accent2"]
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
        # Zero-cost instant Chronos VHS blue-shift swap!
        bgs = [row[:] for row in (self._bg_bg_chronos if self.slow_active else self._bg_bg)]

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 11.0)
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.55 * self.shake_mag, 0.55 * self.shake_mag))) if self.shake_t > 0 else 0

        def put_s(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 1 <= r < self.floor_r and 0 <= c < sw:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = bg_override

        def glow_tiny(r0, c0, rgb, rad_r=1, rad_c=2, strength=0.25):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min = max(1, r0 - rad_r)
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

        # 1. Rolling Chronos VHS ice scanbar
        if self.slow_active and use_color:
            scan_r = 1 + int((self.t * 15.0) % max(1, self.floor_r - 1))
            bg_row = bgs[scan_r]
            for cc in range(sw):
                bg_row[cc] = _add_rgb(bg_row[cc], (24, 96, 132), 0.35)

        # 2. Grounded New Mecca Neon Pagoda Rooftops Parallax (anchored at floor_r!)
        if self.floor_r >= 10:
            shift_s = int(self.sky_phase)
            sil_bg = _rgb(10, 26, 46) if self.slow_active else _blend_bg(th["bg"], th["panel"], 0.65)
            eave_col = _rgb(52, 138, 178) if self.slow_active else _lerp_rgb(th["border"], th["accent2"], 0.32)
            wall_col = _rgb(28, 72, 102) if self.slow_active else _lerp_rgb(th["bg2"], th["border"], 0.45)
            win_col = _rgb(84, 195, 225) if self.slow_active else _lerp_rgb(th["gold"], th["accent2"], 0.4)
            sign_cols = (th["accent2"], th["accent"], th["gold"])

            for px0, pw, ph, tiers, sign_txt, ci in self.pagodas:
                for off in (0, -self.sky_len):
                    sx0 = px0 - shift_s + off
                    if sx0 + pw + 2 < 0 or sx0 - 2 >= sw:
                        continue
                    top_r = max(2, self.floor_r - ph)
                    # Pagoda spire finial
                    mid_c = sx0 + pw // 2
                    if 1 <= top_r - 1 < self.floor_r and 0 <= mid_c < sw:
                        chars[top_r - 1][mid_c] = "▲"
                        fgs[top_r - 1][mid_c] = eave_col
                    # Draw body & curved pagoda roof eaves
                    eave_rows = {top_r}
                    if tiers >= 2 and ph >= 8:
                        eave_rows.add(top_r + ph // 3)
                    if tiers >= 3 and ph >= 14:
                        eave_rows.add(top_r + (2 * ph) // 3)
                    for rr in range(top_r, self.floor_r):
                        is_eave = rr in eave_rows
                        x_l = sx0 - (1 if is_eave else 0)
                        x_r = sx0 + pw + (1 if is_eave else 0)
                        c_start = max(0, x_l)
                        c_end = min(sw, x_r)
                        for cc in range(c_start, c_end):
                            if use_color:
                                bgs[rr][cc] = sil_bg
                            if is_eave:
                                if cc == x_l:
                                    chars[rr][cc] = "◢"
                                elif cc == x_r - 1:
                                    chars[rr][cc] = "◣"
                                else:
                                    chars[rr][cc] = "▀"
                                fgs[rr][cc] = eave_col
                            elif cc == sx0 or cc == sx0 + pw - 1:
                                chars[rr][cc] = "│"
                                fgs[rr][cc] = wall_col
                            elif (cc - sx0) % 3 == 1 and (rr - top_r) % 2 == 1 and ((cc * 5 + rr * 11) % 3 == 0):
                                chars[rr][cc] = "▪"
                                fgs[rr][cc] = win_col
                    # Vertical single-width ASCII Neon Sign hanging off pagoda side
                    if sign_txt and top_r + len(sign_txt) + 2 < self.floor_r - 3:
                        sc = sx0 + pw + 1
                        if 1 <= sc < sw - 1:
                            s_rgb = th["accent"] if self.slow_active else sign_cols[ci]
                            s_bg = _blend_bg(sil_bg, s_rgb, 0.24)
                            for si, sch in enumerate(sign_txt):
                                sr = top_r + 2 + si
                                if sr < self.floor_r - 2:
                                    chars[sr][sc] = sch
                                    fgs[sr][sc] = s_rgb
                                    if use_color:
                                        bgs[sr][sc] = s_bg

        # 3. 2-Layer Slanted Neo-Noir Falling Rain
        r_far = _rgb(54, 130, 170) if self.slow_active else _lerp_rgb(th["bg2"], th["muted"], 0.42)
        r_near = _rgb(112, 232, 255) if self.slow_active else _lerp_rgb(th["border"], th["accent"], 0.48)
        for rx, ry, _, layer in self.rain:
            rr, cc = int(ry), int(rx)
            if 1 <= rr < self.floor_r and 0 <= cc < sw and chars[rr][cc] == " ":
                chars[rr][cc] = "╱" if layer == 1 else "·"
                fgs[rr][cc] = r_near if layer == 1 else r_far

        # 4. Multi-Floor New Mecca Balcony Catwalks
        for bx, bw, belev in self.balconies:
            x0, x1 = int(round(bx)), int(round(bx + bw))
            br = self.ground - int(round(belev)) + 1
            if not (2 <= br < self.floor_r):
                continue
            cat_col = th["accent"] if self.slow_active else th["accent2"]
            cat_bg = _blend_bg(th["bg2"], cat_col, 0.22)
            strut_col = _lerp_rgb(th["bg2"], cat_col, 0.35)
            for sc in (x0 + 1, x1 - 2):
                if 0 <= sc < sw:
                    for sr in range(br + 1, self.floor_r):
                        if chars[sr][sc] == " ":
                            put_s(sr, sc, "│", strut_col)
            for cc in range(max(0, x0), min(sw, x1)):
                ch = "╠" if cc == x0 else ("╣" if cc == x1 - 1 else ("╦" if cc in (x0 + 1, x1 - 2) else "═"))
                put_s(br, cc, ch, cat_col, bg_override=cat_bg)

        # 5. Blazing Cyan Bullet-Deflect Laser Trails!
        for x0, y0, x1, y1, ttl, mttl in self.deflect_trails:
            frac = ttl / max(0.01, mttl)
            r0 = max(1, min(self.ground, self.ground - int(round(y0))))
            r1 = max(1, min(self.ground, self.ground - int(round(y1))))
            c0 = max(0, min(sw - 1, int(round(x0))))
            c1 = max(0, min(sw - 1, int(round(x1))))
            pts = _bresenham(c0, r0, c1, r1, limit=sw + h)
            tcol = _lerp_rgb(th["bg2"], (170, 255, 255), frac)
            for idx, (lx, ly) in enumerate(pts):
                if 1 <= ly < self.floor_r and 0 <= lx < sw:
                    ch_t = "═" if abs(r1 - r0) <= 1 else ("╱" if r1 < r0 else "╲")
                    if idx % 2 == 0 or frac > 0.5:
                        put_s(ly, lx, ch_t, tcol)

        # 6. Lingering Diagonal Katana Slash Scars
        for sx, sr, ttl, mttl, rgb, is_air in self.scars:
            frac = ttl / max(0.01, mttl)
            sc = int(round(sx))
            col = _lerp_rgb(th["bg2"], rgb, frac)
            ch_s = "╲" if is_air else "╱"
            glow_tiny(sr, sc, rgb, 1, 2, 0.34 * frac)
            put_s(sr - 1, sc + (-1 if is_air else 1), ch_s, col)
            put_s(sr, sc, ch_s, _lerp_rgb(rgb, (255, 255, 255), frac * 0.6))
            put_s(sr + 1, sc + (1 if is_air else -1), ch_s, col)

        reflect = {}

        # 7. Enemies + Full-Length Sniper Laser Sightlines (NO 64-char truncation!)
        for ex, kind, tele, fired, alive, eelev, aim_x, aim_y in self.enemies:
            if not alive or ex < -3 or ex >= sw + 3:
                continue
            c = int(round(ex))
            r_base = max(2, min(self.ground, self.ground - int(round(eelev))))
            r_mid = max(1, r_base - 1)
            r_head = max(1, r_base - 2) if self.hero_h == 3 else r_mid

            if kind == "sniper":
                if not fired and tele < 0.78 and self.px < ex < sw:
                    put_s(max(1, r_head - 1), c, "!", th["gold"])
                    tr = max(1, min(self.ground, self.ground - int(round(aim_y))))
                    tc = int(round(aim_x))
                    pts = _bresenham(c - 2, r_mid, tc, tr, limit=sw + h)
                    laser_rgb = (255, 95, 120) if tele < 0.26 else (195, 42, 72)
                    for idx, (lx, ly) in enumerate(pts[1:-1]):
                        if 1 <= ly < self.floor_r and 0 <= lx < sw and chars[ly][lx] in (" ", "·", "╱"):
                            put_s(ly, lx, "╱" if (idx % 2 == 0) else "·", laser_rgb)
                put_s(r_head, c, "◈", th["bad"])
                put_s(r_head, c + 1, "◣", (215, 42, 76))
                put_s(r_mid, c - 2, "═", th["warn"])
                put_s(r_mid, c - 1, "═", th["bad"])
                put_s(r_mid, c, "█", (225, 48, 82))
                put_s(r_mid, c + 1, "▌", (185, 36, 68))
                put_s(r_base, c, "▛", (210, 42, 74))
                put_s(r_base, c + 1, "▜", (175, 34, 62))
            elif kind == "gunner":
                if not fired and tele < 0.54 and self.px < ex < sw:
                    put_s(max(1, r_head - 1), c, "!", th["gold"])
                    for sc in range(max(self.px + 2, c - 16), max(0, c - 2)):
                        if sc < sw and chars[r_mid][sc] == " ":
                            put_s(r_mid, sc, "─" if sc % 2 == 0 else "·", (185, 38, 62))
                put_s(r_head, c, "◉", (255, 110, 105))
                put_s(r_mid, c - 2, "═", th["warn"])
                put_s(r_mid, c - 1, "═", th["bad"])
                put_s(r_mid, c, "█", (235, 52, 78))
                put_s(r_mid, c + 1, "]", (195, 40, 68))
                put_s(r_base, c, "▛", (215, 44, 72))
                put_s(r_base, c + 1, "▜", (180, 36, 60))
                if eelev <= 0.1:
                    reflect[c] = (th["bad"], None)
            elif kind == "guard":
                glow_tiny(r_mid, c, th["warn"], 1, 2, 0.22)
                put_s(r_head, c - 1, "◢", th["warn"])
                put_s(r_head, c, "▄", (255, 225, 155), bg_override=th["bad"])
                put_s(r_head, c + 1, "◣", th["warn"])
                put_s(r_mid, c - 2, "╱", (255, 220, 110))
                put_s(r_mid, c - 1, "█", th["bad"])
                put_s(r_mid, c, "█", (235, 55, 72))
                put_s(r_mid, c + 1, "▌", th["warn"])
                put_s(r_base, c - 1, "▛", (225, 48, 65))
                put_s(r_base, c + 1, "▜", (205, 42, 60))
                if eelev <= 0.1:
                    reflect[c] = (th["warn"], None)
            elif kind == "mine":
                glow_tiny(r_base, c, th["bad"], 1, 2, 0.30 + 0.10 * pulse_f)
                put_s(r_base - 1, c, "!", th["gold"] if pulse_f > 0.5 else th["bad"])
                put_s(r_base, c - 1, "◢", th["bad"])
                put_s(r_base, c, "▲", _lerp_rgb(th["bad"], th["gold"], pulse_f))
                put_s(r_base, c + 1, "◣", th["bad"])
                if eelev <= 0.1:
                    for dc in (-1, 0, 1):
                        reflect[c + dc] = (th["bad"], "╩")

        # 8. Chronos Bullet-Time Trajectory Previews + Golden Parry Window `◎`!
        if self.slow_active:
            for bx, by, bvx, bvy, reflected in self.bullets:
                if reflected:
                    continue
                for step_i in range(1, 16):
                    t_proj = step_i * 0.032
                    px_p = int(round(bx + bvx * t_proj))
                    py_p = self.ground - int(round(by + bvy * t_proj))
                    if 1 <= py_p < self.floor_r and 0 <= px_p < sw and chars[py_p][px_p] in (" ", "·", "╱"):
                        near_zero = abs(px_p - self.px) <= 3
                        put_s(py_p, px_p, "◎" if near_zero else ("·" if step_i % 2 else "∙"),
                              th["gold"] if near_zero else th["accent"])

        # 9. Bullets (blazing crimson incoming vs electric cyan reflected)
        for bx, by, bvx, bvy, reflected in self.bullets:
            c = int(round(bx))
            brow = max(1, min(self.ground, self.ground - int(round(by))))
            angled = abs(bvy) > 3.5
            if reflected:
                glow_tiny(brow, c, th["accent"], 1, 3, 0.36)
                if angled:
                    put_s(brow, c, "╱", (255, 255, 255))
                    put_s(brow + 1, c - 1, "╱", th["accent"])
                else:
                    put_s(brow, c - 2, "─", th["border"])
                    put_s(brow, c - 1, "━", th["accent"])
                    put_s(brow, c, "━", (200, 255, 255))
                    put_s(brow, c + 1, "▶", (255, 255, 255))
            else:
                glow_tiny(brow, c, th["bad"], 1, 2, 0.30)
                if angled:
                    put_s(brow, c, "◈", th["gold"])
                    put_s(brow - 1, c + 1, "╱", th["bad"])
                else:
                    put_s(brow, c - 1, "◀", th["gold"])
                    put_s(brow, c, "━", th["bad"])
                    put_s(brow, c + 1, "─", (210, 40, 65))

        # 10. Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put_s(self.ground - int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # 11. BOLD 3-ROW KATANA SAMURAI ZERO SILHOUETTE + 5-ROW TRAILING SLASH ARC!
        r_bot = max(self.hero_h, min(self.ground, self.ground - int(round(self.y))))
        r_mid = r_bot - 1
        r_top = r_bot - 2 if self.hero_h == 3 else r_mid
        c = self.px

        if self.crash_timer > 0:
            glow_tiny(r_mid, c, th["bad"], 2, 4, 0.50)
            put_s(r_mid, c - 1, "✦", th["bad"])
            put_s(r_mid, c, "✕", (255, 240, 190))
            put_s(r_mid, c + 1, "✦", th["bad"])
        elif self.roll_t > 0:
            # Cyber Dodge-Roll (low invulnerable silhouette with cyan afterimage!)
            glow_tiny(r_bot, c, th["accent"], 1, 4, 0.42)
            put_s(r_bot, c - 3, "░", th["border"])
            put_s(r_bot, c - 2, "▒", th["accent"])
            put_s(r_bot, c - 1, "◢", th["accent2"])
            put_s(r_bot, c, "◎", (255, 255, 255), bg_override=_blend_bg(th["bg"], th["accent"], 0.35))
            put_s(r_bot, c + 1, "◣", th["accent"])
            put_s(r_mid, c, "▀", th["accent2"])
            if self.y <= 0.15:
                for dc in (-2, -1, 0, 1):
                    reflect[c + dc] = (th["accent"], None)
        else:
            glow_tiny(r_mid, c, th["accent2"], 1, 3, 0.25)
            # 5-segment flowing hot-magenta scarf!
            scarf_cols = (
                th["accent2"],
                _lerp_rgb(th["accent2"], th["border"], 0.25),
                _lerp_rgb(th["accent2"], th["border"], 0.50),
                _lerp_rgb(th["accent2"], th["bg2"], 0.65),
                _lerp_rgb(th["accent2"], th["bg2"], 0.80),
            )
            for si, scol in enumerate(scarf_cols):
                wave = 1 if math.sin(self.t * 14.0 - si * 1.05) > 0.2 else 0
                sr = max(1, r_top + (1 if self.hero_h == 3 and si == 0 else 0) - (wave if si >= 2 else 0))
                sch = "▀" if si == 0 else ("═" if si == 1 else ("━" if si == 2 else "─"))
                put_s(sr, c - 1 - si, sch, scol)

            katana_ready = self.slash_cd <= 0.01
            blade_c = (255, 255, 255) if (katana_ready and self.air_dash_used == 0) else th["accent"]
            robe_c = (242, 248, 255)
            if self.hero_h == 3:
                # 3-row bold samurai robe, headband, glowing visor, stride legs!
                put_s(r_top, c - 1, "◢", th["accent2"])
                put_s(r_top, c, "▀", (255, 255, 255), bg_override=th["accent2"])
                put_s(r_top, c + 1, "◣", th["accent"])
                put_s(r_mid, c - 1, "▛", th["accent"])
                put_s(r_mid, c, "█", robe_c)
                put_s(r_mid, c + 1, "▜", th["accent2"])
                stride = int(self.t * 12) % 2
                put_s(r_bot, c - 1, "╱" if stride == 0 else "▌", robe_c)
                put_s(r_bot, c, "▀", th["accent"])
                put_s(r_bot, c + 1, "╲" if stride == 0 else "▐", robe_c)
            else:
                put_s(r_top, c, "▀", (255, 255, 255), bg_override=th["accent2"])
                put_s(r_top, c + 1, "▄", th["accent"])
                put_s(r_bot, c - 1, "▀", th["accent"])
                put_s(r_bot, c, "▛" if pulse_f > 0.5 else "▜", robe_c)
                put_s(r_bot, c + 1, "▘" if pulse_f > 0.5 else "▖", th["accent"])

            if self.y <= 0.15:
                for dc in (-1, 0, 1):
                    reflect.setdefault(c + dc, (th["accent2"], None))

            # Wide 5-Row Trailing Katana Slash Crescent Arc!
            if self.slash_timer > 0:
                s_frac = self.slash_timer / 0.24
                glow_tiny(r_mid, c + 5, th["accent"], 2, 5, 0.45 * s_frac)
                if self.slash_dir == "air":
                    arc = [
                        (-2, 3, "╱", th["accent"]), (-2, 4, "═", (255, 255, 255)), (-2, 5, "✦", th["gold"]), (-2, 6, "╲", th["accent2"]),
                        (-1, 2, "╱", th["accent"]), (-1, 3, "━", (255, 255, 255)), (-1, 4, "╱", th["accent"]), (-1, 5, "▶", (255, 255, 255)), (-1, 6, "╲", th["accent2"]), (-1, 7, "▶", th["gold"]),
                        (0, 2, "═", th["accent2"]), (0, 3, "╱", th["accent"]), (0, 4, "✦", th["gold"]), (0, 5, "━", (255, 255, 255)), (0, 6, "▶", th["accent"]),
                        (1, 2, "─", th["accent2"]), (1, 3, "╲", th["accent"]), (1, 4, "╱", th["accent2"]),
                    ]
                else:
                    arc = [
                        (-2, 3, "╲", th["accent"]), (-2, 4, "━", th["accent"]), (-2, 5, "╲", th["accent2"]),
                        (-1, 2, "═", th["accent"]), (-1, 3, "╲", (255, 255, 255)), (-1, 4, "│", (255, 255, 255)), (-1, 5, "╱", th["accent"]), (-1, 6, "▶", (255, 255, 255)), (-1, 7, "✦", th["gold"]),
                        (0, 2, "═", th["accent2"]), (0, 3, "━", (255, 255, 255)), (0, 4, "✦", th["gold"]), (0, 5, "━", (255, 255, 255)), (0, 6, "▶", th["accent"]), (0, 7, "▶", (255, 255, 255)),
                        (1, 2, "─", th["accent2"]), (1, 3, "╱", th["accent"]), (1, 4, "│", (255, 255, 255)), (1, 5, "╲", th["accent2"]), (1, 6, "╱", th["accent"]),
                    ]
                for dr, dc, ach, acol in arc:
                    put_s(r_mid + dr, c + dc, ach, acol)
                if self.y <= 0.15:
                    for dc in (2, 3, 4, 5, 6):
                        reflect[c + dc] = (th["accent"], None)
            else:
                put_s(r_mid, c + 2, "─", blade_c)
                put_s(r_mid, c + 3, "━", blade_c)
                put_s(r_mid, c + 4, "▶", (255, 255, 255) if katana_ready else th["muted"])

        # 12. Floating Popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(1, min(self.floor_r - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            self._draw_text(chars, fgs, bgs, ri, ci, txt, _lerp_rgb(th["bg2"], rgb, min(1.0, ttl * 2.2)), max_c=sw - 1)

        # 13. VHS Chronos Live Timecode Overlay in Stage Top-Left
        mins = int(self.t) // 60
        secs = int(self.t) % 60
        frms = int((self.t - int(self.t)) * 50)
        rec_tag = f" ● CHRONOS 0.25x · {mins:02d}:{secs:02d}:{frms:02d} " if self.slow_active else f" ● REC · {mins:02d}:{secs:02d}:{frms:02d} "
        rec_bg = _rgb(14, 42, 68) if self.slow_active else _blend_bg(th["bg"], th["panel"], 0.6)
        self._draw_text(chars, fgs, bgs, 1, 2, rec_tag, th["accent"] if self.slow_active else th["bad"], rec_bg, max_c=sw - 2)

        # Non-intrusive ready prompt before first key
        if not self.ever_played and not self.show_help:
            cta = " ▸ [SPACE] SLASH · [↑] JUMP · [←] ROLL · [X] CHRONOS · [?] HELP ◂ "
            cx0 = max(2, (sw - len(cta)) // 2)
            self._draw_text(chars, fgs, bgs, max(3, self.floor_r // 3), cx0, cta, _lerp_rgb(th["accent2"], th["gold"], pulse_f), _blend_bg(th["panel"], th["bg"], 0.25), max_c=sw - 1)

        # 14. Fast Deterministic VHS Time-Rewind Glitch Overlay ("NO, THAT WON'T WORK.")
        if self.rewind_t > 0:
            phase = int(self.t * 36)
            for rr in range(1, self.floor_r):
                tear = int(round(math.sin(rr * 2.1 + self.t * 50.0) * 2.0))
                if tear != 0:
                    # Tear only stage portion 0..sw-1 so right HUD stays rock-solid!
                    st_c = chars[rr][:sw]
                    st_f = fgs[rr][:sw]
                    chars[rr][:sw] = st_c[tear:] + st_c[:tear]
                    fgs[rr][:sw] = st_f[tear:] + st_f[:tear]
                if (rr + phase) % 4 == 0 and use_color:
                    band = (32, 82, 118) if rr % 2 == 0 else (92, 22, 74)
                    bg_row = bgs[rr]
                    for cc in range(sw):
                        bg_row[cc] = _add_rgb(bg_row[cc], band, 0.45)
            mid_r = max(2, self.floor_r // 2)
            banner = " ◄◄ NO, THAT WON'T WORK. "
            bx0 = max(2, (sw - len(banner)) // 2)
            self._draw_text(chars, fgs, bgs, mid_r, bx0, banner, (255, 255, 255), _rgb(68, 16, 46), max_c=sw - 1)
            if mid_r - 1 >= 1:
                self._draw_text(chars, fgs, bgs, mid_r - 1, bx0 + 3, " ◄◄ VHS REWIND ", th["accent"], _rgb(16, 44, 68), max_c=sw - 1)

        # 15. Wet Neon Rain Pavement Rail (ALWAYS INSIDE THE h ROWS!)
        shift = int(self.track_phase)
        fl_bg = _rgb(10, 28, 48) if self.slow_active else _blend_bg(th["bg"], th["accent2"], 0.10)
        for c in range(sw):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                chars[self.floor_r][c] = ch_ov if ch_ov else ("▀" if use_color else "═")
                fgs[self.floor_r][c] = ref_rgb
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], ref_rgb, 0.25)
            elif self.slow_active:
                chars[self.floor_r][c] = "▀" if use_color else "═"
                fgs[self.floor_r][c] = th["accent"] if (c + shift) % 6 == 0 else _rgb(48, 128, 168)
                if use_color:
                    bgs[self.floor_r][c] = fl_bg
            elif (c + shift) % 9 == 0:
                chars[self.floor_r][c] = "▀" if use_color else "━"
                fgs[self.floor_r][c] = th["accent2"]
                if use_color:
                    bgs[self.floor_r][c] = fl_bg
            else:
                chars[self.floor_r][c] = "▀" if use_color else "═"
                fgs[self.floor_r][c] = _lerp_rgb(th["bg2"], th["border"], 0.65)
                if use_color:
                    bgs[self.floor_r][c] = th["bg"]

        # Rain puddle shimmer underdeck on wide tall screens
        if self.wide and self.floor_r + 1 < h - 1:
            ur = self.floor_r + 1
            for c in range(0, sw, 3):
                if (c + shift) % 9 == 0:
                    chars[ur][c] = "─"
                    fgs[ur][c] = th["accent"] if self.slow_active else _lerp_rgb(th["border"], th["accent2"], 0.45)

        # 16. Live Border Flash
        if self.border_flash > 0 and use_color:
            bf = min(1.0, self.border_flash / 0.30)
            frgb = _lerp_rgb(th["border"], self.border_flash_rgb, bf)
            if self.wide:
                for cc in range(sw):
                    fgs[0][cc] = frgb
                    fgs[h - 1][cc] = frgb
                for rr in range(h):
                    fgs[rr][sw] = frgb

        # 17. Right Command HUD & Persistent Combat Log (Wide) OR Compact Bars
        rank_lbl, rank_col = self._rank_info()
        if rank_lbl == "S+":
            rank_col = _lerp_rgb(th["gold"], (255, 255, 255), pulse_f)

        if self.wide:
            hx = self.hud_x + 2
            hw = self.hud_w - 3
            p_bg = th["panel"]
            hdr_bg = _blend_bg(p_bg, th["accent2"], 0.16)
            self._draw_text(chars, fgs, bgs, 1, hx, "KATANA ZERO", th["accent2"], hdr_bg, w - 1)
            self._draw_text(chars, fgs, bgs, 2, hx, "NEW MECCA · SECTOR 0", th["accent"] if self.slow_active else th["muted"], hdr_bg, w - 1)

            r_cur = 4
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SCORE  {int(self.score):06d}", th["gold"], p_bg, w - 1)
            if self.score_delta_t > 0 and self.score_delta_txt:
                self._draw_text(chars, fgs, bgs, r_cur, hx + 15, self.score_delta_txt[: max(0, hw - 15)], self.score_delta_rgb, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"BEST   {int(self.best):06d}  KILLS:{self.kills}  DEF:{self.deflects}", th["text"], p_bg, w - 1)
            r_cur += 2

            # Chronos Energy Gauge
            bw = max(10, min(20, hw - 12))
            cf = int(round(self.chronos * bw))
            c_state = "ACTIVE 0.25x" if self.slow_active else ("READY" if self.chronos > 0.15 else "EMPTY")
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"CHRONOS  {c_state}", th["accent"] if self.slow_active else th["text"], p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{'█' * cf}{'░' * (bw - cf)}]", th["accent"], p_bg, w - 1)
            r_cur += 2

            # Style Rank + LIVE VISIBLE COMBO DECAY BAR!
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"STYLE RANK  {rank_lbl}  (x{self.combo})", rank_col, p_bg, w - 1)
            r_cur += 1
            c_frac = self.combo_timer / max(0.01, self.combo_max_t) if self.combo > 1 else 0.0
            cmf = int(round(c_frac * bw))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{'━' * cmf}{'─' * (bw - cmf)}] {self.combo_timer:.1f}s", rank_col if cmf > 0 else th["muted"], p_bg, w - 1)
            r_cur += 2

            # Tactical Readiness Indicators (Slash / Air-Dash / Roll!)
            s_ok = self.slash_cd <= 0.01
            a_ok = self.air_dash_used == 0
            r_ok = self.roll_cd <= 0.01
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"KATANA   {'● READY' if s_ok else '○ CD'}", th["good"] if s_ok else th["muted"], p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"AIR-DASH {'● CHARGED' if a_ok else '○ SPENT'}", th["accent"] if a_ok else th["muted"], p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"ROLL [←] {'● READY' if r_ok else '○ CD'}", th["gold"] if r_ok else th["muted"], p_bg, w - 1)
            r_cur += 2

            # Persistent Combat Log
            log_space = (h - 4) - r_cur
            if log_space >= 3:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "── COMBAT TAPE LOG ──", th["accent2"], p_bg, w - 1)
                r_cur += 1
                for msg, lcol in self.log_lines[-(log_space):]:
                    if r_cur >= h - 3:
                        break
                    self._draw_text(chars, fgs, bgs, r_cur, hx, f"▸ {msg[: max(1, hw - 2)]}", lcol, p_bg, w - 1)
                    r_cur += 1

            self._draw_text(chars, fgs, bgs, h - 2, hx, "[Space] Slash [←] Roll [X] Slow [?]", th["muted"], p_bg, w - 1)
        else:
            # Compact Top HUD
            cf = int(round(self.chronos * 6))
            left_h = f"CHR [{'━' * cf}{'─' * (6 - cf)}]" + (" 0.25x" if self.slow_active else "")
            self._draw_text(chars, fgs, bgs, 0, 1, left_h, th["accent"] if self.slow_active else th["text"], max_c=w - 1)
            mid_h = f"RANK {rank_lbl} · ROLL {'●' if self.roll_cd <= 0 else '○'}"
            right_h = f"K:{self.kills} · {int(self.score):05d}"
            rx = max(len(left_h) + 2, w - len(right_h) - 1)
            mx = len(left_h) + 3
            if mx + len(mid_h) + 2 < rx:
                self._draw_text(chars, fgs, bgs, 0, mx, mid_h, rank_col, max_c=rx - 1)
            self._draw_text(chars, fgs, bgs, 0, rx, right_h, th["accent2"], max_c=w - 1)

            last_msg, last_col = self.log_lines[-1] if self.log_lines else ("READY", th["text"])
            hint = "[←] Roll · [X] Slow · [?] Help"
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
