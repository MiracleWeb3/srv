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
    "key": "megastructure",
    "name": "NEON MEGASTRUCTURE",
    "bg": (9, 8, 22),
    "bg2": (16, 13, 36),
    "panel": (14, 15, 34),
    "border": (66, 78, 148),
    "text": (236, 245, 255),
    "muted": (122, 138, 182),
    "accent": (58, 240, 255),
    "accent2": (255, 68, 212),
    "good": (86, 248, 156),
    "warn": (255, 206, 70),
    "bad": (255, 58, 96),
    "gold": (255, 232, 92),
}


class Game:
    V2_KEYS = True
    TITLE = "GEOMETRY DASH"
    CONTROLS = "[Space/↑/W] Прыжок·Орб·Полёт · [↓/S] Пике · [1-3] Скорость · [r] Рестарт · [?] Легенда"

    SPEED_PRESETS = (
        ("1.0x NORM", 1.00),
        ("1.25x HYPER", 1.25),
        ("1.50x TURBO", 1.50),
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

        self.speed_preset_idx = 0
        self.attempt = 1
        self.level = 1
        self.progress = 0.0
        self.rhythm_chain = 0
        self.best_chain = 0
        self.orbs_hit = 0
        self.last_death_reason = "NONE"
        self.score_delta_txt = ""
        self.score_delta_t = 0.0
        self.score_delta_rgb = self.theme["gold"]

        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.thrust_hold_t = 0.0
        self.rot_phase = 0.0

        self.mode = "cube"     # "cube" | "wave"
        self.grav_dir = 1      # 1 (floor) | -1 (ceiling)
        self.spawn_mode = "cube"
        self.spawn_grav = 1
        self.pat_idx = 0
        self._last_wave_gap_bot = 4

        self.base_speed = 29.0
        self.speed = 29.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.orb_ring_t = 0.0
        self.orb_ring_pos = (0.0, 0.0)
        self.orb_ring_rgb = (255, 235, 95)
        self.portal_flash_t = 0.0
        self.portal_flash_rgb = (255, 70, 230)
        self.track_phase = 0.0
        self.t = 0.0

        # Entities
        self.blocks = []    # [x, w, y_bot, y_top]
        self.spikes = []    # [x, y, dir]
        self.orbs = []      # [x, y, used, kind] kind: "gold" | "cyan"
        self.pads = []      # [x, y, dir]
        self.portals = []   # [x, y_mid, kind, triggered]
        self.particles = [] # [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.popups = []    # [x, row, txt, ttl, rgb]
        self.trail = []     # [x, y, ttl, max_ttl, rgb]
        self.next_pattern = 0.0

        self._eq_towers = []
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self._compute_layout()
        self._rebuild_bg()
        self._log("MEGASTRUCTURE ONLINE · 128 BPM", self.theme["accent"])
        self._log("SPACE/↑ JUMP · ORBS & PORTALS AHEAD", self.theme["gold"])
        self._reset_course(initial=True)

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

        # Exact h rows:
        # Wide: row 0 = top neon header rail, rows 1..ceil_r-1 = EQ megastructure skyline,
        #       row ceil_r = ceiling rail, rows ceil_r+1..floor_r-1 = play corridor,
        #       row floor_r = pulse floor (surface), row floor_r+1 (if h>=24) = underdeck glow,
        #       row h-1 = bottom perimeter rail.
        # Compact: row 0 = compact HUD, rows 1..floor_r-1 = sky+corridor,
        #          row floor_r = pulse floor, row h-1 = persistent event ticker.
        if self.wide and self.h >= 24:
            self.floor_r = self.h - 3
            self.corridor_h = max(13, min(20, int(self.h * 0.44)))
            self.ceil_r = max(4, self.floor_r - self.corridor_h)
        else:
            self.floor_r = self.h - 2
            if self.h >= 24:
                self.corridor_h = max(12, min(18, int(self.h * 0.48)))
                self.ceil_r = max(3, self.floor_r - self.corridor_h)
            else:
                self.ceil_r = 2
                self.corridor_h = max(8, self.floor_r - self.ceil_r)

        # Ground entity y=0 sits directly on row (floor_r - 1) so the 3-row hero stands ON floor_r
        self.ground = self.floor_r - 1
        self.hero_h = 3 if self.corridor_h >= 12 else 2
        self.ceil_y = float(max(5, self.ground - self.ceil_r - self.hero_h))
        self.px = max(12, min(30, int(self.stage_w * 0.16)))

    def _log(self, msg, rgb=None):
        col = rgb if rgb is not None else self.theme["text"]
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_score(self, txt, rgb):
        self.score_delta_txt = txt
        self.score_delta_t = 1.25
        self.score_delta_rgb = rgb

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
        old_ceil = max(1.0, self.ceil_y)
        self._compute_layout()
        # Preserve run progress & clamp entity vertical coordinates gracefully
        scale_y = self.ceil_y / old_ceil
        self.y = max(0.0, min(self.ceil_y, self.y * scale_y))
        self._last_wave_gap_bot = max(1, min(int(self.ceil_y) - 5, self._last_wave_gap_bot))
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
        muted = th["muted"]

        # Build static EQ tower layout for upper megastructure zone (rows 1 .. ceil_r - 1)
        self._eq_towers = []
        sky_top = 1
        sky_bot = self.ceil_r - 1
        sky_h = max(0, sky_bot - sky_top + 1)
        if sky_h >= 3:
            rng = random.Random(2099 + self.stage_w * 7 + self.h)
            c = 2
            idx = 0
            while c < self.stage_w - 4:
                tw = rng.randint(4, 7) if self.stage_w >= 90 else rng.randint(3, 5)
                if c + tw >= self.stage_w - 1:
                    break
                base_h = max(2, int(sky_h * rng.uniform(0.35, 0.78)))
                phase = idx * 0.63
                hue_mix = (idx % 3) / 2.0
                self._eq_towers.append((c, tw, base_h, phase, hue_mix))
                c += tw + rng.randint(2, 4)
                idx += 1

        ch_grid = []
        fg_grid = []
        bg_grid = []

        horizon_bg = _blend_bg(bg2, acc2, 0.14)
        corr_top_bg = _blend_bg(bg0, acc, 0.05)
        corr_bot_bg = _blend_bg(bg2, acc2, 0.09)
        under_bg = _blend_bg(bg0, acc2, 0.12)
        hud_hdr_bg = _blend_bg(panel, acc, 0.14)

        for r in range(h):
            if r == 0:
                row_bg = _blend_bg(panel, bg0, 0.35)
            elif r < self.ceil_r:
                t_sky = r / max(1, self.ceil_r)
                row_bg = _lerp_rgb(bg0, horizon_bg, t_sky * t_sky)
            elif r == self.ceil_r:
                row_bg = _blend_bg(bg2, acc, 0.12)
            elif r < self.floor_r:
                t_c = (r - self.ceil_r) / max(1, self.floor_r - self.ceil_r)
                row_bg = _lerp_rgb(corr_top_bg, corr_bot_bg, t_c)
            elif r == self.floor_r:
                row_bg = _blend_bg(bg2, acc2, 0.16)
            else:
                row_bg = under_bg

            ch_row = [" "] * w
            fg_row = [None] * w
            bg_row = [row_bg] * w

            # Subtle horizon megastructure girder lines in upper sky
            if 2 <= r < self.ceil_r - 1 and (self.ceil_r - r) % 4 == 0:
                girder_col = _lerp_rgb(row_bg, border, 0.42)
                for cc in range(1, self.stage_w - 1):
                    if cc % 6 == 0:
                        ch_row[cc] = "┼"
                        fg_row[cc] = girder_col
                    elif cc % 2 == 0:
                        ch_row[cc] = "─"
                        fg_row[cc] = _lerp_rgb(row_bg, border, 0.25)

            # Subtle architectural corridor depth bands (zero noisy dense dot-grid!)
            if self.ceil_r < r < self.floor_r:
                if (r - self.ceil_r) == (self.floor_r - self.ceil_r) // 2:
                    mid_col = _lerp_rgb(row_bg, border, 0.32)
                    for cc in range(0, self.stage_w, 4):
                        ch_row[cc] = "·"
                        fg_row[cc] = mid_col

            # Wide-screen Right Command HUD Panel background & chrome
            if self.wide:
                div_c = self.stage_w
                ch_row[div_c] = "┃"
                fg_row[div_c] = border
                bg_row[div_c] = panel
                p_bg = hud_hdr_bg if r in (1, 2) else panel
                for cc in range(self.hud_x, w):
                    bg_row[cc] = p_bg
                # Top/Bottom panel borders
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
                elif r == 3:
                    ch_row[div_c] = "┣"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "─"
                        fg_row[cc] = border
                elif r == h - 3:
                    ch_row[div_c] = "┣"
                    for cc in range(self.hud_x, w):
                        ch_row[cc] = "─"
                        fg_row[cc] = border

            ch_grid.append(ch_row)
            fg_grid.append(fg_row)
            bg_grid.append(bg_row)

        # Static megastructure skyline arch beams above EQ towers (wide/tall screens)
        if sky_h >= 6:
            arch_r = 2
            arch_fg = _lerp_rgb(bg0, acc, 0.35)
            for cc in range(2, self.stage_w - 2):
                if cc % 18 == 0:
                    ch_grid[arch_r][cc] = "╦"
                    fg_grid[arch_r][cc] = acc
                    if arch_r + 1 < self.ceil_r:
                        ch_grid[arch_r + 1][cc] = "║"
                        fg_grid[arch_r + 1][cc] = arch_fg
                else:
                    ch_grid[arch_r][cc] = "═"
                    fg_grid[arch_r][cc] = arch_fg

        # Static faint base pedestals of EQ towers (1 row above ceiling rail)
        if sky_h >= 3:
            tower_edge = _lerp_rgb(bg0, border, 0.55)
            for tc, tw, _base_h, _ph, _hm in self._eq_towers:
                rr = self.ceil_r - 1
                for cc in range(tc, min(self.stage_w - 1, tc + tw)):
                    ch_grid[rr][cc] = "┴" if (cc == tc or cc == tc + tw - 1) else "─"
                    fg_grid[rr][cc] = tower_edge

        # Wide-screen stage top title bar line
        if self.wide:
            top_bar = " ◈ NEON HYPER-RHYTHM MEGASTRUCTURE · SECTOR 01 ◈ "
            for cc in range(self.stage_w):
                ch_grid[0][cc] = "━"
                fg_grid[0][cc] = border
                bg_grid[0][cc] = panel
            sx = max(2, (self.stage_w - len(top_bar)) // 2)
            for i, ch in enumerate(top_bar):
                if sx + i < self.stage_w - 1:
                    ch_grid[0][sx + i] = ch
                    fg_grid[0][sx + i] = acc if ch == "◈" else th["text"]
            for cc in range(self.stage_w):
                ch_grid[h - 1][cc] = "━"
                fg_grid[h - 1][cc] = border
                bg_grid[h - 1][cc] = panel

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    def _reset_course(self, initial=False):
        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.thrust_hold_t = 0.0
        self.rot_phase = 0.0
        self.mode = "cube"
        self.grav_dir = 1
        self.spawn_mode = "cube"
        self.spawn_grav = 1
        self.pat_idx = 0
        self._last_wave_gap_bot = max(2, int(self.ceil_y * 0.35))
        self.progress = 0.0
        self.rhythm_chain = 0
        self.trail = []
        self.portals = []
        self.blocks = []
        self.spikes = []
        self.orbs = []
        self.pads = []
        self.particles = []
        self.popups = []
        self.crash_timer = 0.0

        # Guaranteed safe opening runway, then pre-fill the ENTIRE stage width with crisp patterns!
        start_x = float(self.px + 28)
        self.spikes.append([start_x, 0, 1])
        self.pads.append([start_x + 12.0, 0, 1])
        tower_h = min(4, max(2, int(self.ceil_y) - 4))
        self.blocks.append([start_x + 16.0, 9, 0, 2])
        self.blocks.append([start_x + 29.0, 10, 0, tower_h])
        self.spikes.append([start_x + 26.5, 0, 1])
        self.orbs.append([start_x + 27.0, float(tower_h) + 1.2, False, "gold"])
        cursor = start_x + 44.0

        # Fill all the way across wide screens (no 100-column empty desert!)
        while cursor < self.stage_w + 18:
            adv = self._spawn_pattern(cursor)
            cursor += adv
        self.next_pattern = cursor

    def _sparks(self, x, y, count, rgb0, rgb1=(90, 20, 45), chs=("✦", "✧", "*", "▪", "▫")):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.50)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.5),
                random.uniform(-16.0, 12.0),
                random.uniform(-4.0, 13.0),
                random.choice(chs),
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

    def _set_border_flash(self, dur, rgb, col256=51):
        self.border_flash = max(self.border_flash, dur)
        self.border_flash_rgb = rgb
        self.border_flash_col = col256

    def _full_restart(self):
        self.score = 0.0
        self.level = 1
        self.attempt = 1
        self.orbs_hit = 0
        self.last_death_reason = "NONE"
        self.crashed_after_done = False
        self._reset_course()
        self._set_border_flash(0.18, self.theme["accent"], 51)
        self._log("RUN RESTARTED · ATTEMPT #1", self.theme["accent"])
        self.sfx.play("select")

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
            self._full_restart()
            return

        if action in ("1", "2", "3"):
            self.ever_played = True
            self.speed_preset_idx = int(action) - 1
            lbl, _ = self.SPEED_PRESETS[self.speed_preset_idx]
            self._log(f"TEMPO SET -> {lbl}", self.theme["gold"])
            self._set_border_flash(0.14, self.theme["gold"], 226)
            self.sfx.play("select")
            return

        # Instant retry on Space/Up/Enter during crash_timer (0ms friction!)
        if self.crash_timer > 0 and action in ("space", "up", "jump", "enter", "action"):
            self.ever_played = True
            self._reset_course()
            self.sfx.play("select")
            return

        if action in ("space", "up", "jump", "enter", "action"):
            if not self.ever_played:
                self.ever_played = True
                self.score = 0.0
                self.attempt = 1
                self._log("DROP-IN LIVE! SYNC TO 128 BPM", self.theme["good"])
            self.jump_buf_t = 0.14
            if self.mode == "wave":
                self.thrust_hold_t = 0.24
            self._try_jump(from_user=True)
        elif action in ("down", "slow"):
            if not self.ever_played:
                self.ever_played = True
            if self.mode == "wave":
                self.thrust_hold_t = 0.0
                self.vy = min(self.vy, -13.5)
                self._sparks(self.px - 1.5, self.y + 1.0, 3, self.theme["accent2"], self.theme["bad"])
            elif not self.on_ground:
                # Fast-drop toward active gravity surface
                self.vy = -22.0 * self.grav_dir
                self._sparks(self.px, self.y + 0.5, 4, self.theme["accent"], self.theme["border"])
                self.sfx.play("jump")

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return False

        # Ship / Wave flight tap + hold thrust
        if self.mode == "wave":
            self.vy = max(self.vy, 11.5)
            self.thrust_hold_t = 0.24
            self.on_ground = False
            self.jump_buf_t = 0.0
            self._sparks(self.px - 2.2, self.y + 0.8, 4, self.theme["gold"], self.theme["warn"])
            if from_user:
                self.sfx.play("jump")
            return True

        # 1. Check glowing Rhythm Orbs (3x3 generous activation window!)
        hero_cy = self.y + (self.hero_h * 0.5)
        for orb in self.orbs:
            if not orb[2] and abs(orb[0] - self.px) <= 5.2 and abs(orb[1] - hero_cy) <= 3.1:
                orb[2] = True
                self.orbs_hit += 1
                self.rhythm_chain += 1
                self.best_chain = max(self.best_chain, self.rhythm_chain)
                bonus = 60 + 20 * min(6, self.rhythm_chain)
                self.score += bonus
                if orb[3] == "cyan":
                    self.grav_dir *= -1
                    self.vy = 14.5 * self.grav_dir
                    ocol = self.theme["accent"]
                    lbl = f"FLIP ORB +{bonus}!"
                    self._log(f"CYAN FLIP ORB! GRAV {'CEIL' if self.grav_dir < 0 else 'FLOOR'} +{bonus}", ocol)
                else:
                    self.vy = 19.6 * self.grav_dir
                    ocol = self.theme["gold"]
                    lbl = f"ORB x{self.rhythm_chain} +{bonus}"
                    self._log(f"GOLD ORB CHAIN x{self.rhythm_chain} (+{bonus})", ocol)
                self._flash_score(f"+{bonus} ORB", ocol)
                self.on_ground = False
                self.coyote_t = 0.0
                self.jump_buf_t = 0.0
                self.hitstop_t = 0.032
                self._shake(0.11, 0.9)
                self.orb_ring_t = 0.28
                self.orb_ring_pos = (orb[0], orb[1])
                self.orb_ring_rgb = ocol
                self._set_border_flash(0.18, ocol, 51 if orb[3] == "cyan" else 226)
                self._sparks(orb[0], orb[1], 10, (255, 255, 200), ocol)
                if from_user:
                    self.sfx.play("boost")
                    self._popup(self.px + 3, max(self.ceil_r + 1, self.ground - int(round(self.y)) - 3), lbl, ocol)
                return True

        # 2. Floor / Ceiling or Coyote-Time jump
        if self.on_ground or self.coyote_t > 0.0:
            self.vy = 19.4 * self.grav_dir
            self.on_ground = False
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(
                self.px - 1.5,
                self.y + (0.0 if self.grav_dir > 0 else float(self.hero_h - 1)),
                5,
                self.theme["accent"],
                self.theme["border"],
            )
            if from_user:
                self.sfx.play("jump")
            return True
        return False

    def _spawn_pattern(self, start_x):
        self.pat_idx += 1
        cy_int = max(6, int(self.ceil_y))
        max_h = max(3, min(6, cy_int - 4))

        # --- SHIP / WAVE FLIGHT CORRIDOR (Guaranteed-passable bounded vertical delta!) ---
        if self.spawn_mode == "wave":
            if self.pat_idx % 3 == 0:
                mid_y = self.ceil_y * 0.5
                self.portals.append([start_x + 5.0, mid_y, "cube", False])
                self.spawn_mode = "cube"
                self.spawn_grav = 1
                return 26.0
            gap_h = max(6, min(8, int(self.corridor_h * 0.44)))
            max_bot = max(1, cy_int - gap_h + 1)
            # Reachable delta ±4 from previous gap!
            lo1 = max(1, self._last_wave_gap_bot - 4)
            hi1 = min(max_bot, self._last_wave_gap_bot + 4)
            gap_bot = random.randint(lo1, max(lo1, hi1))
            gap_top = gap_bot + gap_h
            if gap_bot >= 1:
                self.blocks.append([start_x + 5.0, 6, 0, gap_bot])
            if gap_top < cy_int + self.hero_h:
                self.blocks.append([start_x + 5.0, 6, gap_top, cy_int + self.hero_h + 1])

            lo2 = max(1, gap_bot - 4)
            hi2 = min(max_bot, gap_bot + 4)
            gap_bot2 = random.randint(lo2, max(lo2, hi2))
            gap_top2 = gap_bot2 + gap_h
            if gap_bot2 >= 1:
                self.blocks.append([start_x + 25.0, 6, 0, gap_bot2])
            if gap_top2 < cy_int + self.hero_h:
                self.blocks.append([start_x + 25.0, 6, gap_top2, cy_int + self.hero_h + 1])
            self._last_wave_gap_bot = gap_bot2
            return 44.0

        # --- INVERTED CEILING GRAVITY PATTERNS ---
        if self.spawn_grav == -1:
            ceil_sp_y = cy_int + self.hero_h - 1
            if self.pat_idx % 3 == 0:
                self.portals.append([start_x + 5.0, self.ceil_y * 0.52, "grav_norm", False])
                self.spawn_grav = 1
                return 26.0
            pat = random.choice(["ceil_spikes", "ceil_orb_vault", "ceil_step"])
            if pat == "ceil_spikes":
                self.spikes.append([start_x + 3.0, ceil_sp_y, -1])
                self.spikes.append([start_x + 6.0, ceil_sp_y, -1])
                self.spikes.append([start_x + 20.0, ceil_sp_y, -1])
                return 32.0
            if pat == "ceil_orb_vault":
                for i in range(3):
                    self.spikes.append([start_x + 3.0 + i * 3.0, ceil_sp_y, -1])
                self.orbs.append([start_x + 7.5, max(2.5, self.ceil_y - 2.0), False, "gold"])
                return 30.0
            slab_bot = max(3, cy_int - 1)
            self.blocks.append([start_x + 4.0, 11, slab_bot, ceil_sp_y + 1])
            self.spikes.append([start_x + 20.0, ceil_sp_y, -1])
            return 34.0

        # --- NORMAL GRAVITY CUBE PATTERNS ---
        if self.corridor_h >= 12 and self.pat_idx % 4 == 2:
            portal_kind = "grav_inv" if (self.pat_idx // 4) % 2 == 0 else "wave"
            py = min(self.ceil_y - 1.5, 4.0)
            self.portals.append([start_x + 5.0, py, portal_kind, False])
            if portal_kind == "grav_inv":
                self.spawn_grav = -1
            else:
                self.spawn_mode = "wave"
                self._last_wave_gap_bot = max(1, min(max(1, cy_int - 7), int(py)))
            return 26.0

        choices = ["spike_pair", "staircase", "orb_pit", "pad_vault", "sky_towers", "orb_chain", "flip_orb_vault"]
        pat = random.choice(choices)

        if pat == "spike_pair":
            self.spikes.append([start_x + 2.0, 0, 1])
            self.spikes.append([start_x + 5.0, 0, 1])
            self.spikes.append([start_x + 19.0, 0, 1])
            return 30.0
        if pat == "staircase":
            h1, h2, h3 = 2, min(4, max_h), min(5, max_h)
            self.blocks.append([start_x, 8, 0, h1])
            self.spikes.append([start_x + 9.5, 0, 1])
            self.blocks.append([start_x + 12.5, 9, 0, h2])
            self.spikes.append([start_x + 23.0, 0, 1])
            self.blocks.append([start_x + 26.0, 9, 0, h3])
            return 44.0
        if pat == "sky_towers":
            t1, t2, t3 = 2, min(4, max_h), min(6, max_h)
            self.pads.append([start_x, 0, 1])
            self.blocks.append([start_x + 5.0, 9, 0, t1])
            self.spikes.append([start_x + 15.5, 0, 1])
            self.blocks.append([start_x + 18.0, 9, 0, t2])
            self.orbs.append([start_x + 29.5, float(t2) + 2.0, False, "gold"])
            self.blocks.append([start_x + 33.5, 11, max(0, t3 - 2), t3])
            self.spikes.append([start_x + 29.0, 0, 1])
            self.spikes.append([start_x + 31.5, 0, 1])
            return 52.0
        if pat == "orb_chain":
            for i in range(6):
                self.spikes.append([start_x + i * 3.0, 0, 1])
            o1 = 3.2
            o2 = min(self.ceil_y - 1.5, 5.8)
            self.orbs.append([start_x + 4.0, o1, False, "gold"])
            self.orbs.append([start_x + 11.5, o2, False, "gold"])
            self.blocks.append([start_x + 19.0, 10, 0, min(4, max_h)])
            return 38.0
        if pat == "flip_orb_vault" and self.corridor_h >= 13:
            # Active Cyan Flip-Orb + matching return Cyan Flip-Orb!
            for i in range(5):
                self.spikes.append([start_x + 4.0 + i * 3.0, 0, 1])
            self.orbs.append([start_x + 5.0, 3.6, False, "cyan"])
            self.orbs.append([start_x + 18.5, max(4.0, self.ceil_y - 2.2), False, "cyan"])
            return 34.0
        if pat == "orb_pit":
            for i in range(4):
                self.spikes.append([start_x + i * 2.8, 0, 1])
            self.orbs.append([start_x + 5.0, 3.2, False, "gold"])
            self.blocks.append([start_x + 14.0, 8, 0, 2])
            return 32.0
        # pad_vault
        self.pads.append([start_x, 0, 1])
        for i in range(3):
            self.spikes.append([start_x + 5.5 + i * 2.8, 0, 1])
        self.blocks.append([start_x + 16.0, 10, 0, min(4, max_h)])
        return 36.0

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        if self.show_help:
            return

        self.border_flash = max(0.0, self.border_flash - dt)
        self.orb_ring_t = max(0.0, self.orb_ring_t - dt)
        self.portal_flash_t = max(0.0, self.portal_flash_t - dt)
        self.score_delta_t = max(0.0, self.score_delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] - 24.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.stage_w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.2, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]
        self.trail = [
            (tx - self.speed * dt * 0.65, ty, ttl - dt, mttl, rgb)
            for tx, ty, ttl, mttl, rgb in self.trail if ttl - dt > 0 and tx >= 0
        ]

        if self.crash_timer > 0:
            self.crash_timer = max(0.0, self.crash_timer - dt)
            if self.crash_timer == 0:
                self._reset_course()
            return

        # Pre-input warm-up cruise: gently clears hazards right ahead until player drops in
        # (Zero crash spam when user hasn't touched the keyboard yet, zero fighting the player!)
        if not self.ever_played:
            if self.mode == "wave":
                ahead_low = [b[3] for b in self.blocks if -2.0 <= b[0] - self.px <= 16.0 and b[2] == 0]
                ahead_high = [b[2] for b in self.blocks if -2.0 <= b[0] - self.px <= 16.0 and b[2] > 0]
                lo = max(ahead_low) if ahead_low else 1.5
                hi = min(ahead_high) - self.hero_h if ahead_high else (self.ceil_y - 1.5)
                if self.y < (lo + hi) * 0.5 - 0.3:
                    self._try_jump(False)
            else:
                for orb in self.orbs:
                    if not orb[2] and abs(orb[0] - self.px) <= 3.4 and abs(orb[1] - (self.y + self.hero_h * 0.5)) <= 2.6:
                        self._try_jump(False)
                        break
                if self.on_ground:
                    for sx, sy, sdir in self.spikes:
                        if 1.8 <= sx - self.px <= 6.8:
                            if sdir == 1 and self.grav_dir == 1 and abs(sy - self.y) <= 1.0:
                                self._try_jump(False)
                                break
                            if sdir == -1 and self.grav_dir == -1 and abs(sy - (self.y + self.hero_h - 1)) <= 1.5:
                                self._try_jump(False)
                                break
                    for bx, bw, bbot, btop in self.blocks:
                        if 1.8 <= bx - self.px <= 6.8:
                            if self.grav_dir == 1 and self.y < btop - 0.1 and self.y + self.hero_h > bbot:
                                self._try_jump(False)
                                break

        # Coyote time & buffered jump
        if self.on_ground:
            self.coyote_t = 0.10
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            self._try_jump(from_user=self.ever_played)

        # Physics
        prev_y = self.y
        if self.mode == "wave":
            if self.thrust_hold_t > 0:
                self.thrust_hold_t = max(0.0, self.thrust_hold_t - dt)
                self.vy = min(14.0, self.vy + 42.0 * dt)
            else:
                self.vy = max(-14.0, self.vy - 30.0 * dt)
            self.y += self.vy * dt
            self.on_ground = False
            if self.y <= 0.0:
                self.y = 0.0
                self.vy = max(0.0, self.vy)
            elif self.y >= self.ceil_y:
                self.y = self.ceil_y
                self.vy = min(0.0, self.vy)
        else:
            self.vy -= 54.0 * self.grav_dir * dt
            self.y += self.vy * dt
            self.on_ground = False
            if self.grav_dir == 1:
                if self.y <= 0.0:
                    self.y = 0.0
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y > self.ceil_y:
                    self.y = self.ceil_y
                    self.vy = min(0.0, self.vy)
            else:
                if self.y >= self.ceil_y:
                    self.y = self.ceil_y
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y < 0.0:
                    self.y = 0.0
                    self.vy = max(0.0, self.vy)

        if not self.on_ground and self.mode == "cube":
            self.rot_phase += dt * 14.0 * self.grav_dir
        else:
            self.rot_phase = 0.0

        _, spd_mult = self.SPEED_PRESETS[self.speed_preset_idx]
        self.speed = min(44.0, (self.base_speed + self.score * 0.012) * spd_mult)
        move = self.speed * dt
        self.track_phase += move
        self.score += dt * 28.0 * spd_mult
        self.progress += dt * 7.2 * spd_mult

        if self.progress >= 100.0:
            self.progress = 0.0
            self.level += 1
            self.score += 500
            self._set_border_flash(0.32, self.theme["good"], 82)
            self._flash_score("+500 STG", self.theme["good"])
            self._log(f"STAGE {self.level} CLEARED! +500 BONUS", self.theme["good"])
            if self.ever_played:
                self.sfx.play("win")
                self._popup(self.px + 5, max(self.ceil_r + 2, self.ground - 6), f"STAGE {self.level}! +500", self.theme["good"])

        if self.ever_played and int(self.score) > self.best:
            self.best = int(self.score)

        # Motion ribbon trail
        tr_rgb = self.theme["gold"] if self.mode == "wave" else (self.theme["accent2"] if self.grav_dir < 0 else self.theme["accent"])
        if len(self.trail) < 12 and (not self.trail or abs(self.trail[-1][0] - (self.px - 2.2)) > 0.9):
            self.trail.append((float(self.px - 2.2), self.y + (self.hero_h * 0.5), 0.28, 0.28, tr_rgb))

        self.blocks = [[b[0] - move, b[1], b[2], b[3]] for b in self.blocks if b[0] + b[1] - move > -4]
        self.spikes = [[s[0] - move, s[1], s[2]] for s in self.spikes if s[0] - move > -4]
        self.orbs = [[o[0] - move, o[1], o[2], o[3]] for o in self.orbs if o[0] - move > -4]
        self.pads = [[p[0] - move, p[1], p[2]] for p in self.pads if p[0] - move > -4]
        self.portals = [[pt[0] - move, pt[1], pt[2], pt[3]] for pt in self.portals if pt[0] - move > -4]

        self.next_pattern -= move
        if self.next_pattern <= self.stage_w + 10:
            sx = max(float(self.stage_w + 4), self.next_pattern)
            adv = self._spawn_pattern(sx)
            self.next_pattern = sx + adv

        # Check Beat Portals
        for pt in self.portals:
            if not pt[3] and abs(pt[0] - self.px) <= 2.6:
                pt[3] = True
                kind = pt[2]
                self.hitstop_t = 0.032
                self._shake(0.15, 1.0)
                self.portal_flash_t = 0.34
                self.score += 100
                if kind == "grav_inv":
                    self.mode = "cube"
                    self.grav_dir = -1
                    self.vy = max(self.vy, 11.5)
                    self.on_ground = False
                    pcol = self.theme["accent2"]
                    tag = "GRAVITY FLIP!"
                    self._log("PORTAL: INVERTED CEILING GRAVITY (+100)", pcol)
                elif kind == "grav_norm":
                    self.mode = "cube"
                    self.grav_dir = 1
                    self.vy = min(self.vy, -10.5)
                    self.on_ground = False
                    pcol = self.theme["accent"]
                    tag = "FLOOR GRAVITY!"
                    self._log("PORTAL: NORMAL FLOOR GRAVITY (+100)", pcol)
                elif kind == "wave":
                    self.mode = "wave"
                    self.grav_dir = 1
                    self.vy = 4.0
                    self.thrust_hold_t = 0.12
                    pcol = self.theme["gold"]
                    tag = "WAVE SHIP MODE!"
                    self._log("PORTAL: WAVE FLIGHT CORRIDOR (+100)", pcol)
                else:
                    self.mode = "cube"
                    self.grav_dir = 1
                    pcol = self.theme["good"]
                    tag = "CUBE MODE!"
                    self._log("PORTAL: CUBE RUNNER RESTORED (+100)", pcol)
                self.portal_flash_rgb = pcol
                self._set_border_flash(0.24, pcol, 201)
                self._flash_score("+100 PORTAL", pcol)
                self._sparks(pt[0], self.y + 1.0, 12, (255, 255, 220), pcol)
                if self.ever_played:
                    self.sfx.play("boost")
                    self._popup(self.px + 4, max(self.ceil_r + 2, self.ground - int(round(self.y)) - 2), tag, pcol)

        # Platform landing vs wall impact
        hit_reason = None
        cube_l, cube_r = self.px - 1.4, self.px + 1.4
        hit_h = 1.6 if self.mode == "wave" else float(self.hero_h - 0.35)
        for bx, bw, bbot, btop in self.blocks:
            if cube_r >= bx and cube_l <= bx + bw:
                if self.mode == "cube" and self.grav_dir == 1:
                    if prev_y >= btop - 0.55 and self.y <= btop + 0.15 and self.vy <= 0:
                        self.y = float(btop)
                        self.vy = 0.0
                        self.on_ground = True
                    elif self.y < btop - 0.45 and self.y + hit_h > bbot + 0.35:
                        hit_reason = "BLOCK WALL"
                        break
                elif self.mode == "cube" and self.grav_dir == -1:
                    if prev_y + self.hero_h <= bbot + 0.55 and self.y + self.hero_h >= bbot - 0.15 and self.vy >= 0:
                        self.y = max(0.0, float(bbot) - self.hero_h)
                        self.vy = 0.0
                        self.on_ground = True
                    elif self.y < btop - 0.35 and self.y + hit_h > bbot + 0.45:
                        hit_reason = "CEILING SLAB"
                        break
                else:
                    if self.y < btop - 0.35 and self.y + hit_h > bbot + 0.35:
                        hit_reason = "WAVE GATE PILLAR"
                        break

        # Launch pads
        for px_pad, py_pad, pdir in self.pads:
            if abs(px_pad - self.px) <= 2.5 and abs(self.y - py_pad) <= 0.85:
                self.vy = 24.5 * pdir
                self.on_ground = False
                self.rhythm_chain += 1
                self.best_chain = max(self.best_chain, self.rhythm_chain)
                self.hitstop_t = 0.028
                self._shake(0.10, 0.8)
                self._set_border_flash(0.16, self.theme["good"], 82)
                self._sparks(self.px, self.y + 0.3, 9, (180, 255, 200), self.theme["good"])
                if self.ever_played:
                    self.sfx.play("boost")
                    self._popup(self.px + 3, max(self.ceil_r + 2, self.ground - int(round(self.y)) - 3), "BOOST PAD!", self.theme["good"])
                    self._log(f"LAUNCH PAD VAULT! CHAIN x{self.rhythm_chain}", self.theme["good"])

        # Spikes
        if not hit_reason:
            for sx, sy, sdir in self.spikes:
                if abs(sx - self.px) <= 1.55:
                    if sdir == 1:
                        if self.y < sy + 0.90 and self.y + hit_h > sy:
                            hit_reason = "FLOOR SPIKE"
                            break
                    else:
                        if self.y < sy + 0.55 and self.y + hit_h > sy - 0.55:
                            hit_reason = "CEILING SPIKE"
                            break

        if hit_reason:
            if not self.ever_played:
                # Safe cruise glide before player drops in
                if self.mode == "wave":
                    self.y = self.ceil_y * 0.5
                    self.vy = 0.0
                elif self.grav_dir == 1:
                    self.y = min(self.ceil_y, max(self.y, 3.5))
                    self.vy = 14.0
                else:
                    self.y = max(1.0, min(self.y, self.ceil_y - 3.0))
                    self.vy = -14.0
            else:
                self.best = max(self.best, int(self.score))
                self.last_death_reason = hit_reason
                self._log(f"CRASH: {hit_reason} AT {int(self.progress)}% (ATT #{self.attempt})", self.theme["bad"])
                self._flash_score("SHATTERED!", self.theme["bad"])
                self.score = 0.0
                self.attempt += 1
                self.crash_timer = 0.42
                self.hitstop_t = 0.048
                self._shake(0.24, 1.4)
                self._set_border_flash(0.32, self.theme["bad"], 196)
                self.sfx.play("crash")
                self._sparks(self.px, self.y + 1.0, 18, self.theme["accent"], self.theme["border"], ("▪", "▫", "◢", "◣", "◤", "◥"))
                self._sparks(self.px, self.y + 1.0, 14, self.theme["gold"], self.theme["bad"], ("◆", "✦", "*", "·"))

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
        box_w = min(self.w - 4, 68)
        lines = [
            ("GEOMETRY DASH · NEON HYPER-RHYTHM MEGASTRUCTURE", th["accent"]),
            ("", th["text"]),
            ("  ЦЕЛЬ: Прорывайся сквозь ритм-секторы 128 BPM к 100%!", th["gold"]),
            ("  Лови орбы в воздухе, пролетай порталы и строй комбо.", th["text"]),
            ("", th["text"]),
            ("  СИМВОЛЫ СЦЕНЫ:", th["accent2"]),
            ("   ◢▲◣ / ◥▼◤  Алые шипы пола/потолка — ПЕРЕПРЫГИВАЙ!", th["bad"]),
            ("   ╔▲▲▲╗      Изумрудный батут — авто-запуск ввысь", th["good"]),
            ("   ╭◎╮        Золотой Орб — жми [Space] в воздухе!", th["gold"]),
            ("   ╭◎╮        Циановый Орб — переворот гравитации!", th["accent"]),
            ("   ║◈║        Порталы [WAVE] полёт / [FLIP] потолок / [CUBE]", th["accent2"]),
            ("", th["text"]),
            ("  УПРАВЛЕНИЕ:", th["accent"]),
            ("   [Space / ↑ / W / Enter]  Прыжок · Орб · Тяга в Wave", th["text"]),
            ("   [↓ / S]                  Быстрый спад · Пике в Wave", th["text"]),
            ("   [1] / [2] / [3]          Скорость: 1.0x / 1.25x / 1.5x", th["text"]),
            ("   [r] Мгновенный рестарт   [?] / [Esc] / [Space] Закрыть", th["muted"]),
        ]
        box_h = min(self.h - 2, len(lines) + 2)
        r0 = max(1, (self.h - box_h) // 2)
        c0 = max(2, (self.w - box_w) // 2)
        modal_bg = _blend_bg(th["panel"], th["bg"], 0.25)
        b_col = th["accent"]

        for dr in range(box_h):
            rr = r0 + dr
            if not (0 <= rr < self.h):
                continue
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

        # 128 BPM beat pulse (2.133 Hz -> angular ~ 13.4 rad/s)
        beat = max(0.0, math.sin(self.t * 6.7)) ** 4
        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.5)
        inv = self.grav_dir < 0
        wave = self.mode == "wave"

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.55 * self.shake_mag, 0.55 * self.shake_mag))) if self.shake_t > 0 else 0

        def put_s(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 1 <= r < h - 1 and 0 <= c < sw:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = bg_override

        def glow_tiny(r0, c0, rgb, rad_r=1, rad_c=2, strength=0.25):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min = max(self.ceil_r + 1, r0 - rad_r)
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

        # 1. LIVE SYNTH EQUALIZER TOWERS (Upper Megastructure 35-48% of tall screens!)
        if self._eq_towers and self.ceil_r >= 5:
            sky_h = self.ceil_r - 2
            eq_c1 = th["accent2"] if inv else th["accent"]
            eq_c2 = th["gold"] if wave else th["accent2"]
            eq_bg = _blend_bg(th["bg2"], eq_c1, 0.14)
            edge_col = _lerp_rgb(th["bg2"], th["border"], 0.65)
            for tc, tw, base_h, ph, hm in self._eq_towers:
                amp = 0.5 + 0.5 * math.sin(self.t * 5.2 + ph)
                bar_h = max(2, min(sky_h, int(base_h * (0.55 + 0.45 * amp + 0.35 * beat))))
                top_r = max(1, self.ceil_r - bar_h)
                col_base = _lerp_rgb(eq_c1, eq_c2, hm)
                cap_col = _lerp_rgb(col_base, (255, 255, 240), 0.55 + 0.4 * beat)
                rc_edge = min(sw - 1, tc + tw - 1)
                for rr in range(top_r, self.ceil_r):
                    frac = 1.0 - (rr - top_r) / max(1, bar_h)
                    seg_col = cap_col if rr == top_r else _lerp_rgb(_lerp_rgb(th["bg2"], col_base, 0.40), col_base, frac)
                    seg_ch = "▀" if rr == top_r else ("━" if (rr + int(self.t * 6)) % 2 == 0 else "▬")
                    chars[rr][tc] = "╭" if rr == top_r else "│"
                    fgs[rr][tc] = cap_col if rr == top_r else edge_col
                    chars[rr][rc_edge] = "╮" if rr == top_r else "│"
                    fgs[rr][rc_edge] = cap_col if rr == top_r else edge_col
                    if use_color:
                        bgs[rr][tc] = eq_bg
                        bgs[rr][rc_edge] = eq_bg
                    for cc in range(tc + 1, rc_edge):
                        chars[rr][cc] = seg_ch
                        fgs[rr][cc] = seg_col
                        if use_color:
                            bgs[rr][cc] = eq_bg

        # 2. Portal Flash Ambient Corridor Tint (now genuinely visible!)
        p_alpha = (self.portal_flash_t / 0.34) * 0.28 if self.portal_flash_t > 0 else 0.0
        if use_color and p_alpha > 0.01:
            prgb = self.portal_flash_rgb
            for rr in (self.ceil_r, self.ceil_r + 1, self.floor_r - 1, self.floor_r):
                if 1 <= rr < h - 1:
                    bg_row = bgs[rr]
                    for cc in range(sw):
                        bg_row[cc] = _blend_bg(bg_row[cc], prgb, p_alpha)

        # 3. Megastructure Ceiling Rail (always frames top of playable corridor!)
        shift = int(self.track_phase)
        ceil_col = th["accent2"] if inv else (th["gold"] if wave else _lerp_rgb(th["border"], th["accent"], 0.45 + 0.35 * beat))
        ceil_dim = _lerp_rgb(th["bg2"], ceil_col, 0.45)
        ceil_bg = _blend_bg(th["bg2"], ceil_col, 0.16)
        for cc in range(sw):
            tick = (cc + shift) % 8 == 0
            chars[self.ceil_r][cc] = "▄" if use_color else ("━" if tick else "═")
            fgs[self.ceil_r][cc] = ceil_col if tick else ceil_dim
            if use_color:
                bgs[self.ceil_r][cc] = ceil_bg

        # 4. Ribbon Motion Trail
        for tx, ty, ttl, mttl, trgb in self.trail:
            frac = ttl / max(0.01, mttl)
            tr = max(self.ceil_r + 1, min(self.ground, self.ground - int(round(ty))))
            tc = int(round(tx))
            col = _lerp_rgb(th["bg2"], trgb, frac)
            ch = "━" if (wave and frac > 0.4) else ("═" if frac > 0.55 else ("─" if frac > 0.25 else "·"))
            put_s(tr, tc, ch, col)
            if frac > 0.5 and tr - 1 > self.ceil_r:
                put_s(tr - 1, tc, "·", _lerp_rgb(th["bg2"], trgb, frac * 0.5))

        # 5. 3D Beveled Glowing Megastructure Blocks & Wave Gates
        for bx, bw, bbot, btop in self.blocks:
            x0, x1 = max(0, int(round(bx))), min(sw, int(round(bx + bw)))
            if x0 >= x1:
                continue
            top_r = max(self.ceil_r + 1, self.ground - btop + 1)
            bot_r = min(self.ground, self.ground - bbot)
            if top_r > bot_r:
                continue
            is_hi = bbot > 0
            edge_top = th["accent2"] if is_hi else th["accent"]
            edge_side = _lerp_rgb(edge_top, th["border"], 0.35)
            blk_bg = _blend_bg(th["bg2"], edge_top, 0.22)
            blk_in = _blend_bg(th["bg"], edge_top, 0.12)
            grid_fg = _lerp_rgb(th["bg2"], edge_top, 0.48)
            rx0, rx1 = int(round(bx)), int(round(bx + bw))
            for r in range(top_r, bot_r + 1):
                for c in range(x0, x1):
                    if r == top_r:
                        ch = "╔" if c == rx0 else ("╗" if c == rx1 - 1 else "═")
                        put_s(r, c, ch, edge_top, bg_override=blk_bg)
                    elif r == bot_r and is_hi:
                        ch = "╚" if c == rx0 else ("╝" if c == rx1 - 1 else "═")
                        put_s(r, c, ch, edge_top, bg_override=blk_bg)
                    elif c == rx0 or c == rx1 - 1:
                        put_s(r, c, "║", edge_side, bg_override=blk_in)
                    else:
                        gch = "┼" if (c - rx0) % 3 == 1 else "─"
                        put_s(r, c, gch, grid_fg, bg_override=blk_in)

        # 6. Tall Labeled Beat Portals (7-9 rows tall energy gate + [WAVE]/[FLIP]/[CUBE] tag!)
        for ptx, pty, kind, _trig in self.portals:
            pc = int(round(ptx))
            if pc < -3 or pc >= sw + 3:
                continue
            pr_mid = max(self.ceil_r + 3, min(self.ground - 2, self.ground - int(round(pty))))
            if kind == "grav_inv":
                p_rgb, core_ch, tag = th["accent2"], "◎", "[FLIP]"
            elif kind == "grav_norm":
                p_rgb, core_ch, tag = th["accent"], "◎", "[NORM]"
            elif kind == "wave":
                p_rgb, core_ch, tag = th["gold"], "◈", "[WAVE]"
            else:
                p_rgb, core_ch, tag = th["good"], "◎", "[CUBE]"
            core_rgb = _lerp_rgb(p_rgb, (255, 255, 255), 0.45 + 0.45 * pulse_f)
            gate_bg = _blend_bg(th["bg"], p_rgb, 0.24)
            glow_tiny(pr_mid, pc, p_rgb, 2, 3, 0.30)
            # Label above portal
            lbl_r = max(self.ceil_r + 1, pr_mid - 4)
            for i, ch in enumerate(tag):
                put_s(lbl_r, pc - len(tag) // 2 + i, ch, core_rgb, bg_override=gate_bg)
            for dr in (-3, -2, -1, 0, 1, 2, 3):
                rr = pr_mid + dr
                if self.ceil_r < rr <= self.ground:
                    put_s(rr, pc - 2, "║", p_rgb, bg_override=gate_bg)
                    put_s(rr, pc - 1, "░" if abs(dr) > 1 else "▒", p_rgb, bg_override=gate_bg)
                    put_s(rr, pc, core_ch if dr == 0 else ("◈" if abs(dr) == 1 else "│"), core_rgb, bg_override=gate_bg)
                    put_s(rr, pc + 1, "░" if abs(dr) > 1 else "▒", p_rgb, bg_override=gate_bg)
                    put_s(rr, pc + 2, "║", p_rgb, bg_override=gate_bg)

        # 7. Crisp 3x3 Rhythm Orbs with Lock-On Halo!
        hero_cy = self.y + (self.hero_h * 0.5)
        for ox, oy, used, okind in self.orbs:
            if used:
                continue
            r = self.ground - int(round(oy))
            c = int(round(ox))
            if c < -2 or c >= sw + 2:
                continue
            base_c = th["accent"] if okind == "cyan" else th["gold"]
            in_range = abs(ox - self.px) <= 5.5 and abs(oy - hero_cy) <= 3.2
            orb_c = (255, 255, 255) if in_range else _lerp_rgb(base_c, (255, 255, 220), pulse_f)
            ring_c = (255, 255, 190) if in_range else base_c
            glow_tiny(r, c, base_c, 1, 3, 0.36 if in_range else 0.24)
            put_s(r - 1, c - 1, "╭", ring_c)
            put_s(r - 1, c, "─" if not in_range else "═", ring_c)
            put_s(r - 1, c + 1, "╮", ring_c)
            put_s(r, c - 1, "│" if not in_range else "◀", ring_c)
            put_s(r, c, "◉" if (pulse_f > 0.45 or in_range) else "◎", orb_c)
            put_s(r, c + 1, "│" if not in_range else "▶", ring_c)
            put_s(r + 1, c - 1, "╰", ring_c)
            put_s(r + 1, c, "─" if not in_range else "═", ring_c)
            put_s(r + 1, c + 1, "╯", ring_c)

        if self.orb_ring_t > 0:
            orx, ory = self.orb_ring_pos
            rr = self.ground - int(round(ory))
            rc = int(round(orx))
            glow_tiny(rr, rc, self.orb_ring_rgb, 2, 4, 0.45 * (self.orb_ring_t / 0.28))

        # 8. Emerald Launch Pads (clearly distinct from red spikes!)
        reflect = {}
        for px_pad, py_pad, pdir in self.pads:
            c = int(round(px_pad))
            r = self.ground - int(round(py_pad))
            if c < -3 or c >= sw + 3:
                continue
            pad_c = _lerp_rgb(th["good"], (215, 255, 225), pulse_f)
            glow_tiny(r, c, th["good"], 1, 3, 0.30)
            put_s(r, c - 2, "╔", th["good"])
            put_s(r, c - 1, "▲", pad_c)
            put_s(r, c, "▲", (255, 255, 220))
            put_s(r, c + 1, "▲", pad_c)
            put_s(r, c + 2, "╗", th["good"])
            if r - 1 > self.ceil_r:
                put_s(r - 1, c, "╵", _lerp_rgb(th["bg2"], th["good"], 0.65))
            if py_pad == 0:
                for dc in (-2, -1, 0, 1, 2):
                    reflect[c + dc] = (th["good"], "╩")

        # 9. Crimson Neon Spikes (floor & ceiling)
        for sx, sy, sdir in self.spikes:
            c = int(round(sx))
            r = self.ground - int(round(sy))
            if c < -2 or c >= sw + 2:
                continue
            tip_c = _lerp_rgb(th["bad"], (255, 200, 185), pulse_f)
            glow_tiny(r, c, th["bad"], 1, 2, 0.26)
            if sdir == 1:
                put_s(r, c - 1, "◢", th["bad"])
                put_s(r, c, "█", th["bad"])
                put_s(r, c + 1, "◣", th["bad"])
                if r - 1 > self.ceil_r:
                    put_s(r - 1, c, "▲", tip_c)
                if sy == 0:
                    for dc in (-1, 0, 1):
                        reflect[c + dc] = (th["bad"], "╩")
                    if c - 5 > self.px + 2:
                        reflect.setdefault(c - 5, (th["gold"], "▴"))
            else:
                put_s(r, c - 1, "◥", th["bad"])
                put_s(r, c, "▼", tip_c)
                put_s(r, c + 1, "◤", th["bad"])

        # 10. Particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr = self.ground - int(round(py))
            pc = int(round(px))
            put_s(pr, pc, ch, col)

        # 11. BOLD 3-ROW GLOWING CUBE (5x3) OR WAVE/SHIP DART (6x3)!
        if self.crash_timer <= 0:
            r_bot = max(self.ceil_r + self.hero_h, min(self.ground, self.ground - int(round(self.y))))
            r_mid = r_bot - 1
            r_top = r_bot - 2
            c = self.px
            if self.mode == "wave":
                wing_c = th["gold"]
                nose_c = (255, 255, 225)
                thr_c = th["accent2"] if pulse_f > 0.5 else th["warn"]
                glow_tiny(r_mid, c, wing_c, 1, 3, 0.34)
                tilt = 1 if self.vy > 2.5 else (-1 if self.vy < -2.5 else 0)
                if self.hero_h == 3:
                    if tilt > 0:
                        put_s(r_top, c, "◢", wing_c)
                        put_s(r_top, c + 1, "█", wing_c)
                        put_s(r_top, c + 2, "▶", nose_c)
                        put_s(r_mid, c - 2, "═", thr_c)
                        put_s(r_mid, c - 1, "◢", wing_c)
                        put_s(r_mid, c, "◈", nose_c)
                        put_s(r_mid, c + 1, "▀", wing_c)
                        put_s(r_bot, c - 2, "╱", thr_c)
                        put_s(r_bot, c - 1, "▀", wing_c)
                    elif tilt < 0:
                        put_s(r_top, c - 2, "╲", thr_c)
                        put_s(r_top, c - 1, "▄", wing_c)
                        put_s(r_mid, c - 2, "═", thr_c)
                        put_s(r_mid, c - 1, "◥", wing_c)
                        put_s(r_mid, c, "◈", nose_c)
                        put_s(r_mid, c + 1, "▄", wing_c)
                        put_s(r_bot, c, "◥", wing_c)
                        put_s(r_bot, c + 1, "█", wing_c)
                        put_s(r_bot, c + 2, "▶", nose_c)
                    else:
                        put_s(r_top, c - 1, "◢", wing_c)
                        put_s(r_top, c, "▄", wing_c)
                        put_s(r_mid, c - 2, "━", thr_c)
                        put_s(r_mid, c - 1, "█", wing_c)
                        put_s(r_mid, c, "◈", nose_c)
                        put_s(r_mid, c + 1, "█", wing_c)
                        put_s(r_mid, c + 2, "▶", nose_c)
                        put_s(r_bot, c - 1, "◥", wing_c)
                        put_s(r_bot, c, "▀", wing_c)
                else:
                    put_s(r_bot, c - 1, "═", thr_c)
                    put_s(r_bot, c, "◈", nose_c)
                    put_s(r_bot, c + 1, "▶", wing_c)
            else:
                edge_c = th["accent2"] if inv else th["accent"]
                core_c = th["gold"]
                inner_bg = _blend_bg(th["bg"], edge_c, 0.28)
                glow_tiny(r_mid, c, edge_c, 1, 3, 0.30)
                frame = int(abs(self.rot_phase)) % 4 if not self.on_ground else 0
                if self.hero_h == 3:
                    if frame == 0:
                        rows_art = [
                            ("┏━━━┓", edge_c),
                            ("┃◉◈◉┃", core_c),
                            ("┗━━━┛", edge_c),
                        ]
                    elif frame == 1:
                        rows_art = [
                            ("◢━━━◣", edge_c),
                            ("┃╱◆╲┃", core_c),
                            ("◥━━━◤", edge_c),
                        ]
                    elif frame == 2:
                        rows_art = [
                            ("╔═══╗", edge_c),
                            ("║✦◉✦║", core_c),
                            ("╚═══╝", edge_c),
                        ]
                    else:
                        rows_art = [
                            ("◤━━━◥", edge_c),
                            ("┃╲◇╱┃", core_c),
                            ("◣━━━◢", edge_c),
                        ]
                    for dr, (line_s, mid_col) in enumerate(rows_art):
                        rr = r_top + dr
                        for dc, ch in enumerate(line_s):
                            cc = c - 2 + dc
                            col = mid_col if (dr == 1 and 1 <= dc <= 3) else edge_c
                            put_s(rr, cc, ch, col, bg_override=inner_bg)
                else:
                    put_s(r_mid, c - 1, "┏", edge_c, bg_override=inner_bg)
                    put_s(r_mid, c, "◉", core_c, bg_override=inner_bg)
                    put_s(r_mid, c + 1, "┓", edge_c, bg_override=inner_bg)
                    put_s(r_bot, c - 1, "┗", edge_c, bg_override=inner_bg)
                    put_s(r_bot, c, "▀", core_c, bg_override=inner_bg)
                    put_s(r_bot, c + 1, "┛", edge_c, bg_override=inner_bg)
                if self.y <= 0.15 and not inv:
                    for dc in (-2, -1, 0, 1, 2):
                        reflect.setdefault(c + dc, (edge_c, None))
        else:
            r_mid = max(self.ceil_r + 1, min(self.ground, self.ground - int(round(self.y)) - 1))
            glow_tiny(r_mid, self.px, th["bad"], 2, 4, 0.45)
            put_s(r_mid, self.px - 1, "✦", th["bad"])
            put_s(r_mid, self.px, "✕", (255, 245, 200))
            put_s(r_mid, self.px + 1, "✦", th["bad"])

        # 12. Floating Popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(self.ceil_r + 1, min(self.ground, int(round(pop_r))))
            ci = int(round(pop_x))
            col = _lerp_rgb(th["bg2"], rgb, min(1.0, ttl * 2.2))
            self._draw_text(chars, fgs, bgs, ri, ci, txt, col, max_c=sw - 1)

        # 13. Non-intrusive Ready Prompt before first key
        if not self.ever_played and not self.show_help:
            cta = " ▸ PRESS [SPACE / ↑] TO DROP IN · [?] LEGEND ◂ "
            cx0 = max(2, (sw - len(cta)) // 2)
            cr = max(self.ceil_r + 2, self.ceil_r + (self.ground - self.ceil_r) // 3)
            c_col = _lerp_rgb(th["accent"], th["gold"], pulse_f)
            self._draw_text(chars, fgs, bgs, cr, cx0, cta, c_col, _blend_bg(th["panel"], th["bg"], 0.2), max_c=sw - 1)

        # 14. Pulse Floor Rail (ALWAYS INSIDE THE h ROWS — NEVER TRUNCATED!)
        beat_c = _lerp_rgb(th["accent2"] if inv else th["accent"], (255, 220, 255), beat)
        fl_dim = _lerp_rgb(th["bg2"], th["border"], 0.72)
        fl_bg_base = _blend_bg(th["bg"], th["accent2"] if inv else th["accent"], 0.12)
        for c in range(sw):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                chars[self.floor_r][c] = ch_ov if ch_ov else ("▀" if use_color else "═")
                fgs[self.floor_r][c] = ref_rgb
                if use_color:
                    bgs[self.floor_r][c] = _blend_bg(th["bg"], ref_rgb, 0.25)
            elif (c + shift) % 8 == 0:
                chars[self.floor_r][c] = "▀" if use_color else "━"
                fgs[self.floor_r][c] = beat_c
                if use_color:
                    bgs[self.floor_r][c] = fl_bg_base
            else:
                chars[self.floor_r][c] = "▀" if use_color else "═"
                fgs[self.floor_r][c] = fl_dim
                if use_color:
                    bgs[self.floor_r][c] = th["bg"]

        # Underdeck equalizer rail on tall wide screens (row floor_r + 1)
        if self.wide and self.floor_r + 1 < h - 1:
            ur = self.floor_r + 1
            for c in range(sw):
                if (c + shift // 2) % 6 == 0:
                    chars[ur][c] = "┴"
                    fgs[ur][c] = _lerp_rgb(th["border"], beat_c, 0.35 + 0.4 * beat)
                elif (c + shift // 2) % 2 == 0:
                    chars[ur][c] = "─"
                    fgs[ur][c] = th["border"]

        # 15. Active Border Flash (live perimeter glow on stage!)
        if self.border_flash > 0 and use_color:
            bf = min(1.0, self.border_flash / 0.28)
            frgb = _lerp_rgb(th["border"], self.border_flash_rgb, bf)
            if self.wide:
                for cc in range(sw):
                    fgs[0][cc] = frgb
                    fgs[h - 1][cc] = frgb
                for rr in range(h):
                    fgs[rr][sw] = frgb
            else:
                for cc in range(0, sw, 2):
                    fgs[self.ceil_r][cc] = frgb

        # 16. HUD Rendering (Wide Right Command Panel OR Compact Top/Bottom Bars)
        if self.wide:
            hx = self.hud_x + 2
            hw = self.hud_w - 3
            p_bg = th["panel"]
            hdr_bg = _blend_bg(p_bg, th["accent"], 0.14)

            bpm_dot = "●" if beat > 0.35 else "○"
            self._draw_text(chars, fgs, bgs, 1, hx, "GEOMETRY DASH", th["accent"], hdr_bg, w - 1)
            self._draw_text(chars, fgs, bgs, 2, hx, f"{bpm_dot} 128 BPM · HYPER-RHYTHM", th["gold"] if beat > 0.35 else th["muted"], hdr_bg, w - 1)

            r_cur = 4
            # Score & Live Delta
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"SCORE  {int(self.score):06d}", th["gold"], p_bg, w - 1)
            if self.score_delta_t > 0 and self.score_delta_txt:
                self._draw_text(chars, fgs, bgs, r_cur, hx + 15, self.score_delta_txt[: max(0, hw - 15)], self.score_delta_rgb, p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"BEST   {int(self.best):06d}   ATT #{self.attempt}", th["text"], p_bg, w - 1)
            r_cur += 2

            # Stage Progress Bar
            bar_w = max(10, min(22, hw - 10))
            pfill = int(round((self.progress / 100.0) * bar_w))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"STAGE {self.level} PROGRESS  {int(self.progress):2d}%", th["good"], p_bg, w - 1)
            r_cur += 1
            pbar = ("█" * pfill) + ("░" * (bar_w - pfill))
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"[{pbar}]", th["good"], p_bg, w - 1)
            r_cur += 2

            # Mode & Gravity Status
            mode_txt = "WAVE SHIP · FLIGHT" if wave else ("CUBE · CEIL [INV]" if inv else "CUBE · FLOOR")
            mode_col = th["gold"] if wave else (th["accent2"] if inv else th["accent"])
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"MODE   {mode_txt}", mode_col, p_bg, w - 1)
            r_cur += 1
            spd_lbl, _ = self.SPEED_PRESETS[self.speed_preset_idx]
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"TEMPO  {spd_lbl} ({self.speed:.0f} c/s)", th["text"], p_bg, w - 1)
            r_cur += 1
            self._draw_text(chars, fgs, bgs, r_cur, hx, f"CHAIN  x{self.rhythm_chain} (MAX x{self.best_chain}) · ORBS:{self.orbs_hit}", th["accent"], p_bg, w - 1)
            r_cur += 1
            if self.last_death_reason != "NONE":
                self._draw_text(chars, fgs, bgs, r_cur, hx, f"LAST   {self.last_death_reason}", th["bad"], p_bg, w - 1)
            else:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "STATUS CLEAN RUN", th["good"], p_bg, w - 1)
            r_cur += 2

            # Tempo Presets selector row
            if r_cur + 2 < h - 4:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "SPEED: [1]1.0x [2]1.25x [3]1.5x", th["muted"], p_bg, w - 1)
                r_cur += 2

            # Persistent Event Log
            log_space = (h - 4) - r_cur
            if log_space >= 3:
                self._draw_text(chars, fgs, bgs, r_cur, hx, "── EVENT TELEMETRY ──", th["accent"], p_bg, w - 1)
                r_cur += 1
                shown = self.log_lines[-(log_space):]
                for msg, lcol in shown:
                    if r_cur >= h - 3:
                        break
                    self._draw_text(chars, fgs, bgs, r_cur, hx, f"▸ {msg[: max(1, hw - 2)]}", lcol, p_bg, w - 1)
                    r_cur += 1

            # Bottom HUD quick keys
            self._draw_text(chars, fgs, bgs, h - 2, hx, "[Space/↑] Jump  [r] Retry  [?] Help", th["muted"], p_bg, w - 1)
        else:
            # Compact Top HUD (row 0)
            mode_tag = "WAVE" if wave else ("INV" if inv else "CUBE")
            mcol = th["gold"] if wave else (th["accent2"] if inv else th["accent"])
            left_h = f"ATT#{self.attempt} {mode_tag}"
            self._draw_text(chars, fgs, bgs, 0, 1, left_h, mcol, max_c=w - 1)
            pw = 10 if w >= 74 else 6
            pf = int(round((self.progress / 100.0) * pw))
            mid_h = f"STG {self.level} [{'━' * pf}{'─' * (pw - pf)}] {int(self.progress):2d}%"
            right_h = f"SCORE {int(self.score):05d}"
            rx = max(len(left_h) + 2, w - len(right_h) - 1)
            mx = len(left_h) + 3
            if mx + len(mid_h) + 2 < rx:
                self._draw_text(chars, fgs, bgs, 0, mx, mid_h, th["good"], max_c=rx - 1)
            self._draw_text(chars, fgs, bgs, 0, rx, right_h, th["gold"], max_c=w - 1)

            # Compact Bottom Persistent Event Ticker (row h-1)
            last_msg, last_col = self.log_lines[-1] if self.log_lines else ("READY", th["text"])
            hint = "[r] Рестарт · [?] Легенда"
            hx_r = max(2, w - len(hint) - 1)
            self._draw_text(chars, fgs, bgs, h - 1, 1, f"▸ {last_msg}", last_col, max_c=hx_r - 2)
            self._draw_text(chars, fgs, bgs, h - 1, hx_r, hint, th["muted"], max_c=w - 1)

        # 17. Centered Help & Symbol Legend Overlay
        if self.show_help:
            self._draw_help_overlay(chars, fgs, bgs)

        # 18. Blazing-Fast RLE TrueColor ANSI Row Emitter (exact h rows, exact w width!)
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
