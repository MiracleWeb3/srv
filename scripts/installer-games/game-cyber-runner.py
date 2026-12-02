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
    "key": "maglev2099",
    "name": "MAGLEV EXPRESS 2099",
    "bg": (7, 10, 22),
    "bg2": (13, 18, 38),
    "panel": (13, 17, 35),
    "border": (52, 92, 146),
    "text": (236, 246, 255),
    "muted": (122, 148, 186),
    "accent": (54, 238, 255),
    "accent2": (255, 68, 198),
    "good": (86, 248, 150),
    "warn": (255, 194, 68),
    "bad": (255, 58, 92),
    "gold": (255, 228, 88),
}


class Game:
    V2_KEYS = True
    TITLE = "CYBER RUNNER"
    CONTROLS = "[Space/↑/W] Прыжок×2 · [→/Enter/Z] Плазма-Рывок · [↓/S] Слайд/Слэм · [←/A] Тормоз · [r] Рестарт · [?] Легенда"

    BILLBOARDS = ("2099", "MAGLEV", "APEX", "CYBER", "TURBO", "NEON", "ORBIT", "HYPER")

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

        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.jumps_used = 0
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.dash_buf_t = 0.0
        self.duck_timer = 0.0
        self.drop_through_t = 0.0
        self.slam_active = False
        self.slide_on_land = False
        self.brake_t = 0.0
        self.boost_flash = 0.0

        self.dash_charge = 1.0
        self.dash_ready_notified = True
        self.dash_t = 0.0
        self.dash_invuln_t = 0.0

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.combo = 1
        self.combo_timer = 0.0
        self.combo_max_t = 4.2
        self.shards_collected = 0
        self.smashes = 0
        self.speed = 28.0
        self.stride_t = 0.0
        self.track_phase = 0.0
        self.sky_far_phase = 0.0
        self.sky_mid_phase = 0.0
        self.next_spawn = 16.0
        self.next_rail = 14.0
        self.score_delta_txt = ""
        self.score_delta_t = 0.0
        self.score_delta_rgb = self.theme["gold"]
        self.last_death_reason = "NONE"

        self.obstacles = []     # [x, kind, elev]
        self.rails = []         # [x, width, elev, tier]
        self.gems = []          # [x, row, high_bonus]
        self.particles = []     # [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.popups = []        # [x, row, txt, ttl, rgb]
        self.trail = []         # [x, row, ttl, max_ttl, rgb]
        self.speedlines = []    # [x, row, length, speed_mult, rgb]
        self.stars = []         # (x, row, ch, rgb, ph)
        self.sky_far = []       # (x, w, h, spire)
        self.sky_mid = []       # (x, w, h, billboard, col_i)

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self._compute_layout()
        self._build_scenery()
        self._rebuild_bg()
        self._log("ORBITAL MAGLEV EXPRESSWAY 2099 ONLINE", self.theme["accent"])
        self._log("[→] DASH SMASHES WALLS · [↓] SLAM/SLIDE", self.theme["gold"])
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
        self.player_x = max(13, min(30, int(self.stage_w * 0.16)))

    def _build_scenery(self):
        sw = self.stage_w
        sky_h = max(6, self.floor_r - 2)
        self.sky_len = max(180, sw * 2)
        rng = random.Random(2099 + sw * 3 + self.h)

        # Far layer: towering monolithic arcologies grounded at floor_r!
        self.sky_far = []
        x = 0
        while x < self.sky_len - 18:
            bw = rng.randint(10, 18) if sw >= 90 else rng.randint(6, 11)
            bh = rng.randint(max(4, int(sky_h * 0.42)), max(6, int(sky_h * 0.78)))
            spire = rng.random() < 0.55
            self.sky_far.append((x, bw, bh, spire))
            x += bw + rng.randint(4, 9)

        # Mid layer: cyberpunk skyline buildings with holographic billboards, grounded at floor_r!
        self.sky_mid = []
        x = 2
        bi = 0
        while x < self.sky_len - 14:
            bw = rng.randint(7, 13) if sw >= 90 else rng.randint(5, 9)
            bh = rng.randint(max(3, int(sky_h * 0.22)), max(5, int(sky_h * 0.50)))
            bboard = self.BILLBOARDS[bi % len(self.BILLBOARDS)] if (bw >= 8 and rng.random() < 0.58) else ""
            self.sky_mid.append((x, bw, bh, bboard, bi % 3))
            x += bw + rng.randint(4, 10)
            bi += 1

        # Stars across upper 60% of sky
        star_max_r = max(2, int(self.floor_r * 0.62))
        scnt = max(18, min(68, (sw * star_max_r) // 48))
        self.stars = [
            (
                rng.uniform(0, sw),
                rng.randint(1, star_max_r),
                rng.choice(("·", "·", "∙", "✦")),
                rng.choice(((110, 145, 210), (165, 130, 210), (125, 195, 225))),
                rng.uniform(0.0, 6.28),
            )
            for _ in range(scnt)
        ]

        # Fever / Dash 2-layer speedlines across full stage height
        sl_cnt = max(10, min(42, (sw * self.floor_r) // 110))
        self.speedlines = [
            [
                rng.uniform(0, sw),
                rng.randint(1, max(1, self.ground - 1)),
                rng.randint(5, 12),
                rng.uniform(2.0, 3.3),
                rng.choice((self.theme["gold"], self.theme["accent"], self.theme["accent2"])),
            ]
            for _ in range(sl_cnt)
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
        old_ground = self.ground
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        dg = self.ground - old_ground
        self.y = max(0.0, min(float(max(4, self.ground - self.hero_h)), self.y))
        for g in self.gems:
            g[1] = max(2, min(self.ground - 1, g[1] + dg))
        self.trail = [
            (tx, max(1, min(self.ground, tr + dg)), ttl, mttl, rgb)
            for tx, tr, ttl, mttl, rgb in self.trail
        ]
        self._build_scenery()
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

        horiz_bg = _blend_bg(bg2, acc, 0.14)
        hud_hdr_bg = _blend_bg(panel, acc, 0.16)

        for r in range(h):
            t_v = r / max(1, h - 1)
            if r == 0:
                row_bg = _blend_bg(panel, bg0, 0.35)
            elif r < self.floor_r:
                row_bg = _lerp_rgb(bg0, horiz_bg, t_v * t_v)
            else:
                row_bg = _blend_bg(bg0, acc, 0.12)

            ch_row = [" "] * w
            fg_row = [None] * w
            bg_row = [row_bg] * w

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

        # Static Orbital Ring Arc & Zenith Megastructure Moon (upper sky, 0ms per frame!)
        if self.floor_r >= 16:
            ring_col = _lerp_rgb(bg0, acc, 0.42)
            ring_dim = _lerp_rgb(bg0, border, 0.48)
            sw = self.stage_w
            for cc in range(2, sw - 2):
                nx = (cc - sw * 0.5) / max(1.0, sw * 0.52)
                rr = int(round(2.0 + (nx * nx) * min(6.0, self.floor_r * 0.22)))
                if 1 <= rr < self.floor_r // 2:
                    ch_grid[rr][cc] = "─" if cc % 3 != 0 else "·"
                    fg_grid[rr][cc] = ring_col if cc % 9 == 0 else ring_dim
            # Crescent Orbital Station core in upper right sky
            mc = int(sw * 0.78)
            mr = max(3, min(6, self.floor_r // 6))
            if 2 < mr < self.floor_r // 2 and 6 < mc < sw - 6:
                mcol = _lerp_rgb(acc, (255, 255, 235), 0.55)
                for dr, sline in enumerate((" ╭───╮ ", "╭┤ ◈ ├╮", " ╰───╯ ")):
                    rr = mr + dr - 1
                    if 1 <= rr < self.floor_r - 4:
                        for dc, ch in enumerate(sline):
                            if ch != " ":
                                cc = mc - 3 + dc
                                if 0 <= cc < sw:
                                    ch_grid[rr][cc] = ch
                                    fg_grid[rr][cc] = mcol if ch == "◈" else ring_col

        if self.wide:
            top_bar = " ◈ ORBITAL MAGLEV EXPRESSWAY 2099 · LINE 09 ◈ "
            for cc in range(self.stage_w):
                ch_grid[0][cc] = "━"
                fg_grid[0][cc] = border
                bg_grid[0][cc] = panel
                ch_grid[h - 1][cc] = "━"
                fg_grid[h - 1][cc] = border
                bg_grid[h - 1][cc] = panel
            sx = max(2, (self.stage_w - len(top_bar)) // 2)
            for i, ch in enumerate(top_bar):
                if sx + i < self.stage_w - 1:
                    ch_grid[0][sx + i] = ch
                    fg_grid[0][sx + i] = acc if ch == "◈" else th["text"]

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    def _reset_run(self):
        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.jumps_used = 0
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.dash_buf_t = 0.0
        self.duck_timer = 0.0
        self.drop_through_t = 0.0
        self.slam_active = False
        self.slide_on_land = False
        self.brake_t = 0.0
        self.boost_flash = 0.0
        self.dash_charge = 1.0
        self.dash_ready_notified = True
        self.dash_t = 0.0
        self.dash_invuln_t = 0.0
        self.crash_timer = 0.0
        self.combo = 1
        self.combo_timer = 0.0
        self.speed = 28.0
        self.particles = []
        self.popups = []
        self.trail = []
        self.obstacles = []
        self.rails = []
        self.gems = []

        # Pre-populate the ENTIRE expressway width (ZERO 180-col empty gap!)
        cursor = float(self.player_x + 30)
        self.obstacles.append([cursor, "spike", 0])
        self.gems.append([cursor + 1.0, max(2, self.ground - 4), False])
        cursor += 22.0
        self.obstacles.append([cursor, "pad", 0])
        for k_i in range(4):
            gh = 3 + (2 if k_i in (1, 2) else 0)
            self.gems.append([cursor + 5.0 + k_i * 3.2, max(2, self.ground - gh), gh >= 5])
        cursor += 24.0

        while cursor < self.stage_w + 18:
            kind = random.choices(["spike", "wall", "drone", "pad"], weights=[30, 28, 22, 20])[0]
            self.obstacles.append([cursor, kind, 0])
            if kind == "pad":
                for k_i in range(4):
                    gh = 3 + (2 if k_i in (1, 2) else 0)
                    self.gems.append([cursor + 5.0 + k_i * 3.2, max(2, self.ground - gh), gh >= 5])
                cursor += 26.0
            else:
                self.gems.append([cursor + 1.0, max(2, self.ground - (4 if kind == "drone" else 3)), False])
                cursor += random.uniform(20.0, 27.0)
        self.next_spawn = cursor - self.stage_w

        # Pre-populate elevated multi-tier Maglev Sky-Rails across stage!
        if self.ground >= 12:
            rc = float(self.player_x + 42)
            while rc < self.stage_w + 14:
                rw = random.randint(14, 20)
                t1 = 5 if self.ground >= 15 else 4
                self.rails.append([rc, rw, t1, 1])
                for k_i in range(4):
                    arc = 2 + (1 if k_i in (1, 2) else 0)
                    self.gems.append([rc + 2.0 + k_i * 3.5, max(2, self.ground - t1 - arc), True])
                if self.ground >= 22 and rc + rw + 14 < self.stage_w + 20:
                    t2 = 10
                    r2x = rc + rw + 6.0
                    self.rails.append([r2x, 16, t2, 2])
                    for k_i in range(4):
                        self.gems.append([r2x + 2.5 + k_i * 3.5, max(2, self.ground - t2 - 2), True])
                    rc = r2x + 28.0
                else:
                    rc += rw + 20.0
            self.next_rail = max(12.0, rc - self.stage_w)

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 22, 42)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.46)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.2, 0.8),
                random.uniform(-16.0, 10.0),
                random.uniform(0.5, 10.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.78, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _activate_player(self):
        if not self.ever_played:
            self.ever_played = True
            self.score = 0.0
            self.combo = 1
            self.combo_timer = 0.0
            self.shards_collected = 0
            self.smashes = 0
            self.dash_charge = 1.0
            self.dash_ready_notified = True
            # Clear immediate hazard within 8 cols for fair drop-in
            self.obstacles = [o for o in self.obstacles if o[1] == "pad" or abs(o[0] - self.player_x) > 9.0]
            self._log("MAGLEV DRIVE ENGAGED! GO!", self.theme["good"])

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
            self.shards_collected = 0
            self.smashes = 0
            self.last_death_reason = "NONE"
            self._reset_run()
            self._set_border_flash(0.18, self.theme["accent"], 51)
            self._log("MAGLEV RUN RESTARTED", self.theme["accent"])
            self.sfx.play("select")
            return

        # 0ms instant retry during crash
        if self.crash_timer > 0 and action in ("space", "up", "jump", "enter", "action"):
            self.ever_played = True
            self._reset_run()
            self.sfx.play("select")
            return

        if action in ("space", "up", "jump"):
            self._activate_player()
            self.jump_buf_t = 0.14
            self._try_jump(from_user=True)
        elif action in ("right", "enter", "action"):
            self._activate_player()
            self.dash_buf_t = 0.15
            self._try_dash(from_user=True)
        elif action in ("down", "slow"):
            self._activate_player()
            self._duck(from_user=True)
        elif action == "left":
            self._activate_player()
            self.brake_t = 0.30
            self._sparks(self.player_x + 2, self.y + 0.5, 4, self.theme["warn"], self.theme["border"])
            self._log("AIR-BRAKE · PRECISION LANDING", self.theme["warn"])
            self.sfx.play("select")

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return False
        self.duck_timer = 0.0
        self.slam_active = False
        self.slide_on_land = False
        self.drop_through_t = 0.0
        tall_bonus = 2.0 if self.ground >= 16 else 0.0
        if self.on_surface or self.y <= 0.12 or self.coyote_t > 0.0:
            self.vy = 18.0 + tall_bonus
            self.on_surface = False
            self.jumps_used = 1
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(self.player_x - 1, self.y + 0.2, 5, self.theme["accent"], self.theme["border"])
            if from_user:
                self.sfx.play("jump")
            return True
        if self.jumps_used < 2:
            self.vy = 16.0 + tall_bonus * 0.85
            self.jumps_used = 2
            self.jump_buf_t = 0.0
            self.boost_flash = 0.30
            self._sparks(self.player_x - 1, self.y, 8, self.theme["gold"], self.theme["warn"])
            if from_user:
                self.sfx.play("boost")
                self._popup(self.player_x + 3, max(2, self.ground - int(round(self.y)) - 2), "BOOST!", self.theme["gold"])
            return True
        return False

    def _try_dash(self, from_user=False):
        if self.crash_timer > 0 or self.dash_t > 0:
            return False
        if self.dash_charge < 0.90:
            return False
        self.dash_charge = 0.0
        self.dash_ready_notified = False
        self.dash_buf_t = 0.0
        self.dash_t = 0.32
        self.dash_invuln_t = 0.46
        self.duck_timer = 0.0
        self.slam_active = False
        self.slide_on_land = False
        self.vy = max(self.vy, 1.4)
        self.boost_flash = 0.34
        self._shake(0.14, 1.0)
        self._set_border_flash(0.22, self.theme["accent"], 51)
        self._sparks(self.player_x + 2.5, self.y + 0.8, 12, (200, 255, 255), self.theme["accent"])
        if from_user:
            self.sfx.play("boost")
            self._popup(self.player_x + 4, max(2, self.ground - int(round(self.y)) - 3), "PLASMA DASH!", self.theme["accent"])
            self._log("PLASMA DASH · WALL-SMASH ACTIVE!", self.theme["accent"])
        return True

    def _duck(self, from_user=False):
        if self.crash_timer > 0:
            return
        if self.y > 0.20:
            self.drop_through_t = 0.26
            self.on_surface = False
            self.vy = min(self.vy, -28.0)
            self.slam_active = True
            self.slide_on_land = True   # Seamlessly transitions into Slide on touchdown!
            self._sparks(self.player_x, self.y, 6, self.theme["accent"], self.theme["border"])
            if from_user:
                self.sfx.play("jump")
        else:
            self.duck_timer = 0.48
            self._sparks(self.player_x - 1.5, 0.2, 5, self.theme["gold"], self.theme["warn"])
            if from_user:
                self.sfx.play("jump")

    def _spawn_sky_rail(self):
        t1 = 5 if self.ground >= 15 else 4
        tiers = [1]
        if self.ground >= 20:
            tiers.append(2)
        if self.ground >= 30:
            tiers.append(3)
        tier = random.choices(tiers, weights=[50, 35, 15][: len(tiers)])[0]
        elev = t1 if tier == 1 else (10 if tier == 2 else 15)
        rw = random.randint(14, 22)
        sx = float(self.stage_w + 4)

        # Stepping-stone rail when spawning Tier 2/3 so high rails are always reachable!
        if tier >= 2:
            step_x = sx - 14.0
            has_lead = any(abs(r[0] + r[1] - step_x) < 14 for r in self.rails)
            if not has_lead:
                self.rails.append([sx, 12, t1, 1])
                for k_i in range(3):
                    self.gems.append([sx + 2.5 + k_i * 3.0, max(2, self.ground - t1 - 2), True])
                sx += 15.0

        self.rails.append([sx, rw, elev, tier])
        num_g = random.randint(4, 6)
        step = max(2.4, (rw - 2.0) / max(1, num_g))
        for k_i in range(num_g):
            frac = k_i / max(1, num_g - 1)
            arc = math.sin(frac * math.pi) * 2.4
            grow = max(2, self.ground - elev - 1 - int(round(arc)))
            self.gems.append([sx + 1.5 + k_i * step, grow, True])

        if rw >= 16 and random.random() < 0.45:
            h_kind = random.choice(("wall", "drone"))
            self.obstacles.append([sx + rw - 5.0, h_kind, elev])

        self.next_rail = float(rw) + random.uniform(14.0, 22.0)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.stride_t += dt
        if self.show_help:
            return

        self.boost_flash = max(0.0, self.boost_flash - dt)
        self.duck_timer = max(0.0, self.duck_timer - dt)
        self.drop_through_t = max(0.0, self.drop_through_t - dt)
        self.brake_t = max(0.0, self.brake_t - dt)
        self.dash_t = max(0.0, self.dash_t - dt)
        self.dash_invuln_t = max(0.0, self.dash_invuln_t - dt)
        self.score_delta_t = max(0.0, self.score_delta_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.dash_t <= 0:
            prev_dc = self.dash_charge
            self.dash_charge = min(1.0, self.dash_charge + dt * 0.45)
            if prev_dc < 0.90 <= self.dash_charge and not self.dash_ready_notified:
                self.dash_ready_notified = True
                if self.ever_played:
                    self.sfx.play("select")
                    self._log("PLASMA DASH READY! PRESS [→] TO SMASH", self.theme["accent"])

        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0 and self.combo > 1:
                was_fever = self.combo >= 4
                self.combo = 1
                if was_fever:
                    self._log("FEVER OVERDRIVE ENDED", self.theme["muted"])

        self.stars = [
            ((sx - dt * (2.2 if sr < self.floor_r // 3 else 4.8)) % self.stage_w, sr, ch, rgb, ph)
            for sx, sr, ch, rgb, ph in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] - 18.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.stage_w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.1, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]
        self.trail = [
            (tx - self.speed * dt * 0.62, tr, ttl - dt, mttl, rgb)
            for tx, tr, ttl, mttl, rgb in self.trail if ttl - dt > 0 and tx >= 0
        ]

        fever = self.combo >= 4
        if fever or self.dash_t > 0:
            spd_boost = 1.7 if self.dash_t > 0 else 1.0
            for sl in self.speedlines:
                sl[0] -= self.speed * sl[3] * spd_boost * dt
                if sl[0] + sl[2] < 0:
                    sl[0] = float(self.stage_w + random.uniform(1, 10))
                    sl[1] = random.randint(1, max(1, self.ground - 1))

        if self.crash_timer > 0:
            return

        # Pre-input cruise showcase
        if not self.ever_played:
            for ox, kind, elev in self.obstacles:
                dx = ox - self.player_x
                if kind == "pad" or abs(elev - self.y) > 1.5:
                    continue
                if 2.0 <= dx <= 9.0:
                    if kind == "wall" and self.dash_charge >= 0.90:
                        self._try_dash(False)
                    elif kind == "drone":
                        self._duck(False)
                    elif self.on_surface or self.y <= 0.15:
                        self._try_jump(False)
                    break

        # Buffers & Coyote Time
        if self.on_surface or self.y <= 0.10:
            self.coyote_t = 0.10
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            if self.on_surface or self.y <= 0.12:
                self._try_jump(from_user=self.ever_played)
        if self.dash_buf_t > 0:
            self.dash_buf_t = max(0.0, self.dash_buf_t - dt)
            if self.dash_charge >= 0.90 and self.dash_t <= 0:
                self._try_dash(from_user=self.ever_played)

        # Physics + one-way sky-rail landing
        prev_y = self.y
        was_air = not self.on_surface and self.y > 0.20
        if self.dash_t > 0:
            self.vy = max(0.0, self.vy * 0.72)
        else:
            self.vy -= 44.0 * dt
        self.y += self.vy * dt
        self.on_surface = False

        if self.drop_through_t <= 0 and not self.slam_active and self.vy <= 0:
            for rx, rw, relev, _tier in self.rails:
                if rx - 1.4 <= self.player_x <= rx + rw + 1.0:
                    if prev_y >= relev - 0.55 and self.y <= relev + 0.15:
                        self.y = float(relev)
                        self.vy = 0.0
                        self.jumps_used = 0
                        self.on_surface = True
                        break

        max_y = float(max(5, self.ground - self.hero_h))
        if self.y <= 0.0:
            self.y = 0.0
            if was_air and self.slam_active:
                self.slam_active = False
                self._shake(0.11, 0.85)
                self._sparks(self.player_x, 0.2, 10, self.theme["accent"], self.theme["gold"])
                if self.slide_on_land:
                    self.slide_on_land = False
                    self.duck_timer = 0.40
            self.vy = 0.0
            self.jumps_used = 0
            self.on_surface = True
        elif self.y > max_y:
            self.y = max_y
            self.vy = min(self.vy, 0.0)

        # Speed afterimage trail
        if self.y > 0.25 or self.speed > 30.0 or fever or self.dash_t > 0:
            cur_r = max(2, self.ground - int(round(self.y)))
            if len(self.trail) < 10 and (not self.trail or abs(self.trail[-1][0] - (self.player_x - 2.0)) > 0.9):
                tr_col = (180, 255, 255) if self.dash_t > 0 else (self.theme["gold"] if fever else self.theme["accent"])
                self.trail.append((float(self.player_x - 2.0), cur_r, 0.22, 0.22, tr_col))

        brake_mult = 0.72 if self.brake_t > 0 else 1.0
        eff_speed = self.speed * (1.52 if self.dash_t > 0 else (1.14 if fever else 1.0)) * brake_mult
        move = eff_speed * dt
        self.track_phase += move
        self.sky_far_phase = (self.sky_far_phase + move * 0.10) % max(1, self.sky_len)
        self.sky_mid_phase = (self.sky_mid_phase + move * 0.24) % max(1, self.sky_len)
        self.score += dt * (26.0 if self.dash_t <= 0 else 46.0) * (1.0 + 0.22 * (self.combo - 1))
        self.speed = min(44.0, 28.0 + self.score * 0.018)
        if self.ever_played and int(self.score) > self.best:
            self.best = int(self.score)

        self.obstacles = [[ox - move, k, ev] for ox, k, ev in self.obstacles if ox - move > -5]
        self.rails = [[rx - move, rw, ev, tr] for rx, rw, ev, tr in self.rails if rx + rw - move > -4]
        self.gems = [[gx - move, gr, hb] for gx, gr, hb in self.gems if gx - move > -2]

        # Spawn ground obstacles & boost pads
        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["spike", "wall", "drone", "pad"], weights=[32, 26, 22, 20])[0]
            sx = float(self.stage_w + 3)
            self.obstacles.append([sx, kind, 0])
            if kind == "pad":
                arc_peak = 7 if self.ground >= 16 else 4
                for k_i in range(4):
                    frac = k_i / 3.0
                    gh = int(round(3 + math.sin(frac * math.pi) * (arc_peak - 2)))
                    self.gems.append([sx + 5.0 + k_i * 3.2, max(2, self.ground - gh), gh >= 5])
                min_gap = max(24.0, self.speed * 0.80)
            else:
                if random.random() < 0.78:
                    grow = self.ground - 3 if kind != "drone" else self.ground - 4
                    self.gems.append([sx + 1.0, max(2, grow), False])
                min_gap = max(18.5, self.speed * 0.65)
            self.next_spawn = random.uniform(min_gap, min_gap + 9.5)

        if self.ground >= 12:
            self.next_rail -= move
            if self.next_rail <= 0:
                self._spawn_sky_rail()

        py_row = self.ground - int(round(self.y))
        ducking = self.duck_timer > 0 and self.on_surface
        p_rows = {py_row} if ducking else {max(1, py_row - 2), max(1, py_row - 1), min(self.ground, py_row)}
        p_cols = {self.player_x - 1, self.player_x, self.player_x + 1}

        # Collect glowing shards
        kept = []
        for gx, grow, high_bonus in self.gems:
            gc = int(round(gx))
            mag_x = 4 if self.dash_t > 0 else 2
            if (self.player_x - mag_x <= gc <= self.player_x + mag_x) and (
                grow in p_rows or (grow - 1) in p_rows or (grow + 1) in p_rows
            ):
                prev_c = self.combo
                pts = (45 if high_bonus else 25) * self.combo
                self.score += pts
                self.shards_collected += 1
                self.combo = min(6, self.combo + 1)
                self.combo_timer = self.combo_max_t
                self.dash_charge = min(1.0, self.dash_charge + 0.18)
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    self._set_border_flash(0.16, self.theme["accent"] if high_bonus else self.theme["gold"], 220)
                    self.sfx.play("coin")
                    if prev_c < 4 <= self.combo:
                        self._log("FEVER OVERDRIVE ACTIVATED! x4+", self.theme["gold"])
                        self._flash_score("FEVER x4!", self.theme["gold"])
                    else:
                        self._flash_score(f"+{pts}", self.theme["accent"] if high_bonus else self.theme["gold"])
                    tag = f"FEVER +{pts}" if self.combo >= 4 else (f"SKY +{pts}" if high_bonus else f"+{pts}")
                    self._popup(gx, max(2, grow - 1), tag, self.theme["accent"] if high_bonus else self.theme["gold"])
                self._sparks(gx, self.ground - grow, 7, self.theme["accent"] if high_bonus else self.theme["gold"], self.theme["warn"])
            else:
                kept.append([gx, grow, high_bonus])
        self.gems = kept

        # Obstacles, Boost Pads & Plasma Dash Wall-Smash!
        hit_reason = None
        kept_obs = []
        for obs in self.obstacles:
            ox, kind, elev = obs
            oc = int(round(ox))
            orow_base = self.ground - elev
            if kind == "pad":
                if abs(self.y - elev) <= 0.65 and (p_cols & {oc - 2, oc - 1, oc, oc + 1, oc + 2}):
                    self.vy = 26.5 if self.ground >= 16 else 23.0
                    self.on_surface = False
                    self.jumps_used = 1
                    self.boost_flash = 0.38
                    self.hitstop_t = 0.030
                    self._shake(0.12, 0.9)
                    self._set_border_flash(0.20, self.theme["good"], 82)
                    self._sparks(self.player_x, self.y + 0.3, 12, (180, 255, 200), self.theme["good"])
                    if self.ever_played:
                        self.sfx.play("boost")
                        self._popup(self.player_x + 3, max(2, orow_base - 3), "SKY LAUNCH!", self.theme["good"])
                        self._log("BOOST PAD SKY LAUNCH!", self.theme["good"])
                kept_obs.append(obs)
                continue

            if kind == "spike":
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {orow_base}
            elif kind == "wall":
                o_cols, o_rows = {oc, oc + 1}, {max(1, orow_base - 2), max(1, orow_base - 1), orow_base}
            else:
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {max(1, orow_base - 1), max(1, orow_base - 2)}

            dash_cols = {self.player_x - 1, self.player_x, self.player_x + 1, self.player_x + 2, self.player_x + 3, self.player_x + 4}
            if self.dash_t > 0 and (o_cols & dash_cols) and (o_rows & p_rows):
                pts = 135 * self.combo
                self.score += pts
                self.smashes += 1
                self.combo = min(6, self.combo + 1)
                self.combo_timer = self.combo_max_t
                self.hitstop_t = 0.042
                self._shake(0.18, 1.25)
                self._set_border_flash(0.24, self.theme["accent"], 51)
                self._sparks(ox, elev + 1.0, 16, (210, 255, 255), self.theme["warn"])
                if self.ever_played:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._flash_score(f"+{pts} SMASH!", self.theme["accent"])
                    self._popup(ox, max(2, orow_base - 3), f"SMASH +{pts}!", self.theme["accent"])
                    self._log(f"PLASMA SMASH ({kind.upper()}) +{pts}!", self.theme["accent"])
                continue

            kept_obs.append(obs)
            if self.dash_invuln_t <= 0 and (o_cols & p_cols) and (o_rows & p_rows):
                hit_reason = f"{kind.upper()} IMPACT"

        self.obstacles = kept_obs

        if hit_reason:
            if not self.ever_played:
                self._try_jump(False)
            else:
                self.best = max(self.best, int(self.score))
                self.last_death_reason = hit_reason
                self._log(f"CRASH: {hit_reason} (SPD {self.speed:.0f})", self.theme["bad"])
                self._flash_score("CRASHED!", self.theme["bad"])
                self.score = 0.0
                self.combo = 1
                self.combo_timer = 0.0
                self.speed = 28.0
                self.dash_charge = 1.0
                self.dash_ready_notified = True
                self.dash_t = 0.0
                self.crash_timer = 0.40
                self.hitstop_t = 0.045
                self._shake(0.24, 1.4)
                self._set_border_flash(0.32, self.theme["bad"], 196)
                self.sfx.play("crash")
                self.obstacles = [o for o in self.obstacles if o[0] > self.player_x + 16]
                self._sparks(self.player_x, self.y + 0.8, 18, (255, 245, 200), self.theme["bad"])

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
            ("CYBER RUNNER · ORBITAL MAGLEV EXPRESSWAY 2099", th["accent"]),
            ("", th["text"]),
            ("  ЦЕЛЬ: Разгоняйся по 3-ярусной эстакаде, собирай кристаллы", th["gold"]),
            ("  и держи комбо x4+ для FEVER OVERDRIVE!", th["text"]),
            ("", th["text"]),
            ("  СИМВОЛЫ ТРАССЫ:", th["accent2"]),
            ("   ◢█◣ / ▲    Алые шипы (жёлтый ▴ на полу — ранний маркер!)", th["bad"]),
            ("   ▐▓█        Плазма-стена — ПРОБИВАЙ РЫВКОМ [→] за +135×комбо!", th["warn"]),
            ("   ◄◉►        Охранный Дрон — ПРОСКОЛЬЗИ [↓] или ПРОБЕЙ [→]!", th["accent2"]),
            ("   ╔▲▲▲╗      Изумрудный Boost Pad — взлёт на верхние ярусы!", th["good"]),
            ("   ◆ / ❖      Золотые и высотные Небесные кристаллы (+заряд Dash)", th["gold"]),
            ("", th["text"]),
            ("  УПРАВЛЕНИЕ:", th["accent"]),
            ("   [Space / ↑ / W]         Двойной прыжок на ярусы маглева", th["text"]),
            ("   [→ / D / Enter / Z]     Плазма-Рывок (пробивает стены и дронов!)", th["text"]),
            ("   [↓ / S]                 Слайд на полу · Слэм/Дроп с рельса", th["text"]),
            ("   [← / A]                 Аэро-тормоз для точной посадки", th["text"]),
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

        pulse_f = 0.5 + 0.5 * math.sin(self.stride_t * 9.5)
        fever = self.combo >= 4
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

        # 1. Twinkling Stars in Upper Sky
        for sx, sr, sch, srgb, ph in self.stars:
            c = int(sx)
            if 1 <= sr < self.floor_r and 0 <= c < sw and chars[sr][c] == " ":
                tw = 0.55 + 0.45 * math.sin(self.stride_t * 4.2 + ph)
                chars[sr][c] = sch
                fgs[sr][c] = _rgb(srgb[0] * tw, srgb[1] * tw, srgb[2] * tw)

        # 2. LAYER 1 (FAR): Grounded Monolithic Arcology Towers (anchored at floor_r -> ZERO floating houses!)
        far_shift = int(self.sky_far_phase)
        far_bg = _blend_bg(th["bg"], th["panel"], 0.45)
        far_edge = _lerp_rgb(th["bg2"], th["border"], 0.45)
        for bx, bw, bh, spire in self.sky_far:
            for off in (0, -self.sky_len):
                sx0 = bx - far_shift + off
                if sx0 + bw < 0 or sx0 >= sw:
                    continue
                top_r = max(2, self.floor_r - bh)
                c0, c1 = max(0, sx0), min(sw, sx0 + bw)
                if spire and top_r > 1:
                    sc = sx0 + bw // 2
                    if 0 <= sc < sw:
                        chars[top_r - 1][sc] = "╵"
                        fgs[top_r - 1][sc] = far_edge
                for rr in range(top_r, self.floor_r):
                    for cc in range(c0, c1):
                        if use_color:
                            bgs[rr][cc] = far_bg
                        if rr == top_r:
                            chars[rr][cc] = "▀"
                            fgs[rr][cc] = far_edge
                        elif cc == sx0 or cc == sx0 + bw - 1:
                            chars[rr][cc] = "│"
                            fgs[rr][cc] = far_edge

        # 3. LAYER 2 (MID): Grounded Cyberpunk Skyline + Glowing Billboards (anchored at floor_r!)
        mid_shift = int(self.sky_mid_phase)
        mid_bg = _blend_bg(th["bg2"], th["panel"], 0.65)
        mid_edge = _lerp_rgb(th["border"], th["accent"], 0.28)
        win_col = _lerp_rgb(th["border"], th["gold"], 0.45)
        bb_cols = (th["accent"], th["accent2"], th["gold"])
        for bx, bw, bh, bboard, ci in self.sky_mid:
            for off in (0, -self.sky_len):
                sx0 = bx - mid_shift + off
                if sx0 + bw < 0 or sx0 >= sw:
                    continue
                top_r = max(3, self.floor_r - bh)
                c0, c1 = max(0, sx0), min(sw, sx0 + bw)
                for rr in range(top_r, self.floor_r):
                    for cc in range(c0, c1):
                        if use_color:
                            bgs[rr][cc] = mid_bg
                        if rr == top_r:
                            chars[rr][cc] = "═"
                            fgs[rr][cc] = mid_edge
                        elif cc == sx0 or cc == sx0 + bw - 1:
                            chars[rr][cc] = "│"
                            fgs[rr][cc] = _lerp_rgb(th["bg2"], th["border"], 0.62)
                        elif (cc - sx0) % 2 == 1 and (rr - top_r) % 2 == 1 and ((cc * 7 + rr * 13) % 4 == 0):
                            chars[rr][cc] = "·"
                            fgs[rr][cc] = win_col
                        else:
                            chars[rr][cc] = " "
                            fgs[rr][cc] = None
                if bboard and top_r + 2 < self.floor_r - 2 and len(bboard) <= bw - 2:
                    bc = sx0 + (bw - len(bboard)) // 2
                    bcol = bb_cols[ci]
                    bbg = _blend_bg(mid_bg, bcol, 0.24)
                    self._draw_text(chars, fgs, bgs, top_r + 1, bc, bboard, bcol, bbg if use_color else None, max_c=sw)

        # 4. LAYER 3 (NEAR): Fast-Scrolling Maglev Expressway Support Arches
        shift = int(self.track_phase)
        pylon_col = _lerp_rgb(th["bg2"], th["border"], 0.50)
        for cc in range(0, sw):
            if (cc + shift) % 24 == 0:
                for rr in range(max(1, self.floor_r - 3), self.floor_r):
                    if chars[rr][cc] == " ":
                        chars[rr][cc] = "║"
                        fgs[rr][cc] = pylon_col

        # 5. Fever Overdrive / Plasma Dash Kinetic Speedlines & Edge Aura!
        if fever or self.dash_t > 0:
            for slx, slr, sllen, _, srgb in self.speedlines:
                c0 = int(round(slx))
                lcol = th["accent"] if self.dash_t > 0 else srgb
                for k_i in range(sllen):
                    cc = c0 + k_i
                    if 0 <= cc < sw and 1 <= slr < self.floor_r and chars[slr][cc] == " ":
                        fade = 1.0 - (k_i / max(1, sllen))
                        chars[slr][cc] = "━" if k_i < 2 else ("─" if k_i < sllen - 2 else "·")
                        fgs[slr][cc] = _lerp_rgb(th["bg2"], lcol, fade * 0.72)
            # Glowing Fever side aura bars along stage left & right edges
            if fever and use_color:
                aura_c = _lerp_rgb(th["gold"], th["accent"], pulse_f)
                for rr in range(1, self.floor_r):
                    if (rr + int(self.stride_t * 16)) % 2 == 0:
                        chars[rr][0] = "▌"
                        fgs[rr][0] = aura_c
                        chars[rr][sw - 1] = "▐"
                        fgs[rr][sw - 1] = aura_c

        # 6. Multi-Tier Elevated Maglev Sky-Rails (Tier 1 cyan / Tier 2 magenta / Tier 3 gold!)
        for rx, rw, elev, tier in self.rails:
            x0, x1 = int(round(rx)), int(round(rx + rw))
            rr = self.ground - elev + 1
            if not (2 <= rr < self.floor_r):
                continue
            rail_rgb = th["gold"] if tier == 3 else (th["accent2"] if tier == 2 else th["accent"])
            rail_bg = _blend_bg(th["bg2"], rail_rgb, 0.22)
            for cc in range(max(0, x0), min(sw, x1)):
                ch = "╞" if cc == x0 else ("╡" if cc == x1 - 1 else ("╦" if (cc - x0) % 4 == 2 else "═"))
                put_s(rr, cc, ch, _lerp_rgb(rail_rgb, (240, 255, 255), 0.35 if ch == "╦" else 0.0), bg_override=rail_bg)
                if ch == "╦" and rr + 1 < self.floor_r and chars[rr + 1][cc] == " ":
                    put_s(rr + 1, cc, "╵", _lerp_rgb(th["bg2"], rail_rgb, 0.45))

        # 7. Afterimage Speed Trail
        for tx, tr, ttl, mttl, rgb in self.trail:
            frac = ttl / max(0.01, mttl)
            put_s(tr, int(round(tx)), "▓" if frac > 0.6 else ("▒" if frac > 0.3 else "░"), _lerp_rgb(th["bg2"], rgb, frac))

        # 8. Spinning Golden & High-Altitude Sky Shards
        g_ch = "◆" if int(self.stride_t * 6) % 2 == 0 else "◇"
        for gx, grow, high_bonus in self.gems:
            gc = int(round(gx))
            if gc < 0 or gc >= sw:
                continue
            if high_bonus:
                g_col = _lerp_rgb(th["accent"], (255, 255, 210), pulse_f)
                glow_tiny(grow, gc, th["accent"], 1, 2, 0.24)
                put_s(grow, gc, "❖" if int(self.stride_t * 7) % 2 == 0 else "◆", g_col)
            else:
                g_col = _lerp_rgb(th["gold"], (255, 255, 210), pulse_f)
                glow_tiny(grow, gc, th["gold"], 1, 2, 0.22)
                put_s(grow, gc, g_ch, g_col)

        # 9. Distinct Obstacles & Boost Pads + Wet Reflections + Early Jump Markers!
        reflect = {}
        dash_ready = self.dash_charge >= 0.90
        for ox, kind, elev in self.obstacles:
            c = int(round(ox))
            r_base = self.ground - elev
            if c < -3 or c >= sw + 3:
                continue
            if kind == "spike":
                glow_tiny(r_base, c, th["bad"], 1, 2, 0.28)
                tip_col = _lerp_rgb(th["bad"], (255, 190, 175), pulse_f)
                put_s(r_base, c - 1, "◢", th["bad"])
                put_s(r_base, c, "█", th["bad"])
                put_s(r_base, c + 1, "◣", th["bad"])
                put_s(r_base - 1, c, "▲", tip_col)
                if elev == 0:
                    for dc in (-1, 0, 1):
                        reflect[c + dc] = (th["bad"], "╩")
                    if c - 5 > self.player_x + 2:
                        reflect.setdefault(c - 5, (th["gold"], "▴"))
            elif kind == "wall":
                glow_tiny(r_base - 1, c, th["warn"], 1, 2, 0.26)
                top_c = _lerp_rgb(th["warn"], th["gold"], pulse_f)
                for dr in range(min(3, self.hero_h)):
                    rr = r_base - dr
                    put_s(rr, c, "▐", top_c if dr == 2 else th["bad"])
                    put_s(rr, c + 1, "▓" if dr > 0 else "█", th["bad"])
                if dash_ready and 4 < c - self.player_x < 28:
                    put_s(r_base - self.hero_h, c, "→", th["accent"])
                if elev == 0:
                    reflect[c] = (th["warn"], "╩")
                    reflect[c + 1] = (th["bad"], "╩")
            elif kind == "drone":
                dr = max(2, r_base - 1)
                glow_tiny(dr, c, th["accent2"], 1, 2, 0.26)
                core_c = _lerp_rgb(th["accent2"], (255, 230, 255), pulse_f)
                put_s(dr, c - 1, "◄", th["accent2"])
                put_s(dr, c, "◉" if pulse_f > 0.5 else "◈", core_c)
                put_s(dr, c + 1, "►", th["accent2"])
                for k_i in range(2, 7):
                    sc = c - k_i
                    if sc > self.player_x + 2 and 0 <= sc < sw and 1 <= dr < self.floor_r and chars[dr][sc] == " ":
                        put_s(dr, sc, "─" if k_i % 2 == 0 else "·", _lerp_rgb(th["bg2"], th["accent2"], 1.0 - k_i * 0.13))
            elif kind == "pad":
                glow_tiny(r_base, c, th["good"], 1, 3, 0.34 + 0.10 * pulse_f)
                pad_c = _lerp_rgb(th["good"], (215, 255, 225), pulse_f)
                put_s(r_base, c - 2, "╔", th["good"])
                put_s(r_base, c - 1, "▲", pad_c)
                put_s(r_base, c, "▲", (255, 255, 215))
                put_s(r_base, c + 1, "▲", pad_c)
                put_s(r_base, c + 2, "╗", th["good"])
                # Rising light beam above Boost Pad (impossible to mistake for red spike!)
                for br in (1, 2):
                    if 1 <= r_base - br < self.floor_r and 0 <= c < sw and chars[r_base - br][c] == " ":
                        put_s(r_base - br, c, "│" if br == 1 else "╵", _lerp_rgb(th["bg2"], th["good"], 0.72 - br * 0.2))
                if elev == 0:
                    for dc in (-2, -1, 0, 1, 2):
                        reflect[c + dc] = (th["good"], "╩")

        # 10. Particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put_s(self.ground - int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # 11. BOLD 3-ROW CYBER-RUNNER SPRITE + PLASMA DASH CONE + INVULN SHIELD RING!
        px = self.player_x
        r_bot = max(self.hero_h, min(self.ground, self.ground - int(round(self.y))))
        r_mid = r_bot - 1
        r_top = r_bot - 2 if self.hero_h == 3 else r_mid
        aura = (175, 255, 255) if self.dash_t > 0 else (th["gold"] if fever else th["accent"])
        body_c = (210, 255, 255) if self.dash_t > 0 else ((255, 248, 165) if fever else th["accent"])
        visor_c = (255, 255, 255)

        if self.crash_timer > 0:
            glow_tiny(r_mid, px, th["bad"], 2, 4, 0.50)
            put_s(r_mid, px - 1, "✦", th["bad"])
            put_s(r_mid, px, "✕", (255, 240, 190))
            put_s(r_mid, px + 1, "✦", th["bad"])
        elif self.dash_t > 0:
            glow_tiny(r_mid, px + 2, th["accent"], 2, 5, 0.45)
            put_s(r_top, px - 2, "═", th["border"])
            put_s(r_top, px - 1, "━", th["accent"])
            put_s(r_top, px, "▀", visor_c, bg_override=body_c)
            put_s(r_top, px + 1, "▶", visor_c)
            put_s(r_top, px + 2, "╲", th["accent"])
            put_s(r_top, px + 3, "▶", th["gold"])
            put_s(r_mid, px - 2, "═", th["accent"])
            put_s(r_mid, px - 1, "█", body_c)
            put_s(r_mid, px, "◈", visor_c, bg_override=th["accent"])
            put_s(r_mid, px + 1, "═", visor_c)
            put_s(r_mid, px + 2, "═", th["accent"])
            put_s(r_mid, px + 3, "▶", (255, 255, 220))
            put_s(r_mid, px + 4, "✦", th["gold"])
            put_s(r_bot, px - 1, "─", th["border"])
            put_s(r_bot, px, "▀", body_c)
            put_s(r_bot, px + 1, "╱", th["accent"])
            put_s(r_bot, px + 2, "▶", th["gold"])
            if self.y <= 0.2:
                for dc in (-1, 0, 1, 2, 3, 4):
                    reflect[px + dc] = (th["accent"], None)
        elif self.duck_timer > 0 and self.on_surface:
            # Low sleek 1-2 row power slide with sparks!
            glow_tiny(r_bot, px, th["gold"], 1, 3, 0.30)
            put_s(r_bot, px - 3, "✦", th["gold"])
            put_s(r_bot, px - 2, "━", th["warn"])
            put_s(r_bot, px - 1, "▄", body_c)
            put_s(r_bot, px, "█", body_c)
            put_s(r_bot, px + 1, "▀", visor_c, bg_override=body_c)
            put_s(r_bot, px + 2, "◣", th["accent2"])
            if self.y <= 0.15:
                reflect[px] = (th["gold"], None)
        else:
            glow_tiny(r_mid, px, aura, 1, 3, 0.26)
            if self.hero_h == 3:
                # 3-row Cyber-Runner silhouette
                put_s(r_top, px - 1, "◢", body_c)
                put_s(r_top, px, "▀", visor_c, bg_override=th["accent2"] if dash_ready else body_c)
                put_s(r_top, px + 1, "◣", body_c)
                put_s(r_mid, px - 1, "▛" if not self.on_surface else "╱", th["accent2"])
                put_s(r_mid, px, "█", body_c)
                put_s(r_mid, px + 1, "▜" if not self.on_surface else "▶", th["gold"] if fever else body_c)
                if not self.on_surface and self.y > 0.2:
                    put_s(r_bot, px - 1, "✦" if self.boost_flash > 0 else "◢", th["gold"] if self.boost_flash > 0 else body_c)
                    put_s(r_bot, px, "▼" if self.vy > 1.0 else "▀", th["warn"] if self.vy > 1.0 else body_c)
                    put_s(r_bot, px + 1, "✦" if self.boost_flash > 0 else "◣", th["gold"] if self.boost_flash > 0 else body_c)
                else:
                    stride = int(self.stride_t * 14) % 4
                    legs = ("╱ ╲", "▌ ▐", "╲ ╱", "▘ ▖")[stride]
                    put_s(r_bot, px - 1, legs[0], body_c)
                    put_s(r_bot, px, "▀", th["accent2"])
                    put_s(r_bot, px + 1, legs[2], body_c)
            else:
                put_s(r_top, px - 1, "▄", body_c)
                put_s(r_top, px, "▀", visor_c, bg_override=body_c)
                put_s(r_top, px + 1, "▄", body_c)
                stride = int(self.stride_t * 14) % 4
                for i, ch in enumerate(("▀▛▘", "▀▚▖", "▀▜▖", "▀▞▘")[stride]):
                    put_s(r_bot, px - 1 + i, ch, body_c)

            # Visible Post-Dash Invulnerability Shield Halo!
            if self.dash_invuln_t > 0:
                sh_c = (190, 255, 255)
                put_s(r_top - 1, px - 1, "╭", sh_c)
                put_s(r_top - 1, px, "─", sh_c)
                put_s(r_top - 1, px + 1, "╮", sh_c)
            if self.y <= 0.15:
                for dc in (-1, 0, 1):
                    reflect.setdefault(px + dc, (aura, None))

        # 12. Popups & Ready Prompt
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(1, min(self.floor_r - 1, int(round(pop_r))))
            self._draw_text(chars, fgs, bgs, ri, int(round(pop_x)), txt, _lerp_rgb(th["bg2"], rgb, min(1.0, ttl * 2.2)), max_c=sw - 1)

        if not self.ever_played and not self.show_help:
            cta = " ▸ [SPACE/↑] JUMP×2 · [→] PLASMA DASH · [↓] SLIDE · [?] HELP ◂ "
            cx0 = max(2, (sw - len(cta)) // 2)
            self._draw_text(chars, fgs, bgs, max(3, self.floor_r // 3), cx0, cta, _lerp_rgb(th["accent"], th["gold"], pulse_f), _blend_bg(th["panel"], th["bg"], 0.25), max_c=sw - 1)

        # 13. Neon Maglev Expressway Rail (ALWAYS INSIDE THE h ROWS — NEVER CUT OFF!)
        fl_bg = _blend_bg(th["bg"], th["gold"] if fever else th["accent"], 0.14)
        for c in range(sw):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                chars[self.floor_r][c] = ch_ov if ch_ov else ("▀" if use_color else "═")
                fgs[self.floor_r][c] = ref_rgb
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], ref_rgb, 0.26)
            elif (c + shift) % 10 == 0:
                chars[self.floor_r][c] = "▀" if use_color else "━"
                fgs[self.floor_r][c] = th["accent"] if self.dash_t > 0 else (th["gold"] if fever else th["accent"])
                if use_color:
                    bgs[self.floor_r][c] = fl_bg
            else:
                chars[self.floor_r][c] = "▀" if use_color else "═"
                fgs[self.floor_r][c] = _lerp_rgb(th["bg2"], th["border"], 0.68)
                if use_color:
                    bgs[self.floor_r][c] = th["bg"]

        # Maglev magnetic levitation under-track coils on wide tall screens
        if self.wide and self.floor_r + 1 < h - 1:
            ur = self.floor_r + 1
            for c in range(sw):
                if (c + shift) % 8 == 0:
                    chars[ur][c] = "═"
                    fgs[ur][c] = th["gold"] if fever else th["accent"]
                elif (c + shift) % 4 == 0:
                    chars[ur][c] = "─"
                    fgs[ur][c] = th["border"]

        # 14. Live Border Flash
        if self.border_flash > 0 and use_color:
            bf = min(1.0, self.border_flash / 0.28)
            frgb = _lerp_rgb(th["border"], self.border_flash_rgb, bf)
            if self.wide:
                for cc in range(sw):
                    fgs[0][cc] = frgb
                    fgs[h - 1][cc] = frgb
                for rr in range(h):
                    fgs[rr][sw] = frgb

        # 15. Command HUD & Persistent Event Log
        kmh = int(self.speed * 11.2 * (1.45 if self.dash_t > 0 else (1.15 if fever else 1.0)))
        if self.wide:
            hx = self.hud_x + 2
            hw = self.hud_w - 3
            p_bg = th["panel"]
            hdr_bg = _blend_bg(p_bg, th["gold"] if fever else th["accent"], 0.16)
            self._draw_text(chars, fgs, bgs, 1, hx, "CYBER RUNNER · 2099", th["gold"] if fever else th["accent"], hdr_bg, w - 1)
            self._draw_text(chars, fgs, bgs, 2, hx, f"MAGLEV VELOCITY  {kmh} KM/H", th["text"], hdr_bg, w - 1)

            r_cur = 4
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SCORE  {int(self.score):06d}", th["gold"], p_bg, w - 1)
            if self.score_delta_t > 0 and self.score_delta_txt:
                self._draw_text(chars, fgs, bgs, r_cur, hx + 15, self.score_delta_txt[: max(0, hw - 15)], self.score_delta_rgb, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"BEST   {int(self.best):06d}  SHARDS:{self.shards_collected}", th["text"], p_bg, w - 1)
            r_cur += 2

            bw = max(10, min(20, hw - 12))
            # Fever Combo + Live Decay Bar!
            fev_lbl = f"FEVER OVERDRIVE x{self.combo}!" if fever else f"COMBO MULT      x{self.combo}"
            fev_col = _lerp_rgb(th["gold"], (255, 255, 215), pulse_f) if fever else th["accent"]
            self._draw_text(chars, fgs, bgs, r_cur, hx, fev_lbl, fev_col, p_bg, w - 1)
            r_cur += 1
            cf = int(round((self.combo_timer / max(0.01, self.combo_max_t)) * bw)) if self.combo > 1 else 0
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{'━' * cf}{'─' * (bw - cf)}] {self.combo_timer:.1f}s", fev_col if cf > 0 else th["muted"], p_bg, w - 1)
            r_cur += 2

            # Plasma Dash Charge Gauge
            df = int(round(self.dash_charge * bw))
            d_lbl = "PLASMA DASH  ● READY [→]" if dash_ready else f"PLASMA DASH  {int(self.dash_charge * 100):2d}%"
            d_col = _lerp_rgb(th["accent"], (255, 255, 255), pulse_f) if dash_ready else th["text"]
            self._draw_text(chars, fgs, bgs, r_cur, hx, d_lbl, d_col, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{'█' * df}{'░' * (bw - df)}]", th["accent"], p_bg, w - 1)
            r_cur += 2

            tier_str = "TIER 3 ORBIT" if self.y >= 13 else ("TIER 2 SKY" if self.y >= 8 else ("TIER 1 RAIL" if self.y >= 3.5 else "EXPRESSWAY"))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"ALT    {tier_str}  SMASH:{self.smashes}", th["good"] if self.y >= 3.5 else th["muted"], p_bg, w - 1)
            r_cur += 2

            log_space = (h - 4) - r_cur
            if log_space >= 3:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "── EXPRESSWAY LOG ──", th["accent"], p_bg, w - 1)
                r_cur += 1
                for msg, lcol in self.log_lines[-(log_space):]:
                    if r_cur >= h - 3:
                        break
                    self._draw_text(chars, fgs, bgs, r_cur, hx, f"▸ {msg[: max(1, hw - 2)]}", lcol, p_bg, w - 1)
                    r_cur += 1

            self._draw_text(chars, fgs, bgs, h - 2, hx, "[Space] Jump [→] Dash [↓] Slide [?]", th["muted"], p_bg, w - 1)
        else:
            left_h = f"FEVER x{self.combo}" if fever else f"{kmh}KM/H"
            self._draw_text(chars, fgs, bgs, 0, 1, left_h, th["gold"] if fever else th["accent"], max_c=w - 1)
            df = int(round(self.dash_charge * 6))
            mid_h = "DASH READY!" if dash_ready else f"DASH [{'━' * df}{'─' * (6 - df)}]"
            right_h = f"SCORE {int(self.score):05d}"
            rx = max(len(left_h) + 2, w - len(right_h) - 1)
            mx = len(left_h) + 3
            if mx + len(mid_h) + 2 < rx:
                self._draw_text(chars, fgs, bgs, 0, mx, mid_h, th["accent"], max_c=rx - 1)
            self._draw_text(chars, fgs, bgs, 0, rx, right_h, th["gold"], max_c=w - 1)

            last_msg, last_col = self.log_lines[-1] if self.log_lines else ("READY", th["text"])
            hint = "[→] Smash · [↓] Slide · [?] Help"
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
