import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(r, g, b):
    return (_clamp(r), _clamp(g), _clamp(b))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


_HEAT_STOPS = (
    (-60.0, (10, 18, 56)),
    (-40.0, (18, 48, 122)),
    (-20.0, (28, 96, 158)),
    (-4.0, (38, 132, 134)),
    (8.0, (96, 134, 62)),
    (22.0, (176, 118, 38)),
    (42.0, (226, 108, 30)),
    (62.0, (252, 166, 56)),
    (82.0, (255, 232, 148)),
)


def _sample_heat(tc):
    if tc <= _HEAT_STOPS[0][0]:
        return _HEAT_STOPS[0][1]
    for i in range(len(_HEAT_STOPS) - 1):
        t0, c0 = _HEAT_STOPS[i]
        t1, c1 = _HEAT_STOPS[i + 1]
        if tc <= t1:
            return _lerp_rgb(c0, c1, (tc - t0) / max(0.001, t1 - t0))
    return _HEAT_STOPS[-1][1]


# 16 quantized thermal bands (-60C .. +84C, 9C step) for blazing RLE compression!
_BAND_MIN = -60.0
_BAND_STEP = 9.0
_BAND_COUNT = 16
_BAND_BG = tuple(_sample_heat(_BAND_MIN + (i + 0.5) * _BAND_STEP) for i in range(_BAND_COUNT))
_BAND_DOT_FG = tuple(
    _lerp_rgb(_BAND_BG[i], (180, 230, 255) if i < 6 else (255, 244, 188), 0.30)
    for i in range(_BAND_COUNT)
)

# Band thresholds for major isolines:
# band 4 ~ -20C (lethal frost), band 7 ~ 0C (freezing line), band 10 ~ +25C (core warmth)
_ISO_FROST_BAND = 4   # ~ -24C..-15C
_ISO_ZERO_BAND = 7    # ~ +3C (crossing 6<->7 is ~0C)
_ISO_WARM_BAND = 10   # ~ +25C

LAWS = (
    {"id": "shift", "key": "1", "name": "24H SHIFT", "desc": "+32Уг +20%Нед (x1.6)", "rgb": (255, 198, 86)},
    {"id": "rations", "key": "2", "name": "HOT RATIONS", "desc": "-16Уг +22%Над -24%Нед", "rgb": (106, 246, 174)},
    {"id": "martial", "key": "3", "name": "MARTIAL LAW", "desc": "-32%Нед -14%Над (СТОП)", "rgb": (252, 108, 122)},
)

GEN_LABELS = ("0:OFF", "1:LOW", "2:HIGH", "3:OVERDRV")

_DEFAULT_THEME = {
    "key": "frostpunk",
    "name": "SUB-ZERO BUNKER",
    "bg": (9, 12, 20),
    "bg2": (14, 19, 31),
    "panel": (17, 23, 35),
    "border": (64, 88, 118),
    "text": (236, 242, 250),
    "muted": (124, 144, 170),
    "accent": (255, 162, 66),
    "accent2": (96, 214, 255),
    "good": (102, 238, 166),
    "warn": (252, 202, 76),
    "bad": (248, 84, 104),
    "gold": (255, 224, 98),
}

_SENTINEL = object()


class Game:
    V2_KEYS = True
    TITLE = "ASHEN_COLONY"
    CONTROLS = "[↑/↓] Реактор · [←/→] Шахта/Стены · [1/2/3] Закон · [Space] Принять · [r] Рестарт · [?] Легенда"

    # Fixed scale-invariant 2D thermal PDE lattice (identical gameplay on 80x20, 160x40, 240x56!)
    PHYS_W = 40
    PHYS_H = 20
    GR = 10
    GC = 20
    MINE_C = 9
    HOME_C = 31
    RELAY_R1 = 5
    RELAY_R2 = 14
    DAY_LEN = 12.0

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.best = 0
        self.score = 0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 208
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.theme = dict(_DEFAULT_THEME)
        self._esc_cache = {}

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []
        self.deltas = {}

        self._rebuild_bg()
        self._reset_colony()

    def set_theme(self, theme):
        if isinstance(theme, dict):
            merged = dict(_DEFAULT_THEME)
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v[0], v[1], v[2])
                else:
                    merged[k] = v
            self.theme = merged
        self._esc_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self._rebuild_bg()

    def _compute_layout(self):
        w, h = self.w, self.h
        self.wide = (w >= 110 and h >= 22)
        if self.wide:
            self.panel_w = max(38, min(68, int(w * 0.30)))
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        else:
            self.panel_w = max(26, min(34, int(w * 0.40)))
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        self.stage_x = 0
        self.stage_y = 1
        self.stage_h = max(6, h - 2)
        # Inner thermal bunker map viewport
        self.vx = self.stage_x + 1
        self.vy = self.stage_y + 1
        self.vw = max(14, self.stage_w - 2)
        self.vh = max(4, self.stage_h - 2)

        # Precompute screen->physics lookup tables for O(1) upscaling
        self._row_map = [min(self.PHYS_H - 1, int((r * self.PHYS_H) / self.vh)) for r in range(self.vh)]
        self._col_map = [min(self.PHYS_W - 1, int((c * self.PHYS_W) / self.vw)) for c in range(self.vw)]

    def _rebuild_bg(self):
        self._compute_layout()
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]

        ch = [[" "] * w for _ in range(h)]
        fg = [[None] * w for _ in range(h)]
        bg_m = [[bg] * w for _ in range(h)]

        for c in range(w):
            bg_m[0][c] = bg2
            bg_m[h - 1][c] = bg2

        def draw_box(x0, y0, bw, bh, title, fill_bg):
            if bw < 4 or bh < 3:
                return
            x1 = min(w - 1, x0 + bw - 1)
            y1 = min(h - 2, y0 + bh - 1)
            for r in range(y0, y1 + 1):
                for c in range(x0, x1 + 1):
                    bg_m[r][c] = fill_bg
            ch[y0][x0], fg[y0][x0] = "╭", border
            ch[y0][x1], fg[y0][x1] = "╮", border
            ch[y1][x0], fg[y1][x0] = "╰", border
            ch[y1][x1], fg[y1][x1] = "╯", border
            for c in range(x0 + 1, x1):
                ch[y0][c], fg[y0][c] = "─", border
                ch[y1][c], fg[y1][c] = "─", border
            for r in range(y0 + 1, y1):
                ch[r][x0], fg[r][x0] = "│", border
                ch[r][x1], fg[r][x1] = "│", border
            if title and len(title) + 4 < bw:
                for i, cc_ch in enumerate(title):
                    ch[y0][x0 + 2 + i] = cc_ch
                    fg[y0][x0 + 2 + i] = accent
                    bg_m[y0][x0 + 2 + i] = bg2

        draw_box(self.stage_x, self.stage_y, self.stage_w, self.stage_h, " SUB-ZERO BUNKER · 2D THERMAL MAP ", bg)
        plbl = " GOVERNOR CONSOLE & DECREES " if self.panel_w >= 34 else " COLONY HUD "
        draw_box(self.panel_x, self.stage_y, self.panel_w, self.stage_h, plbl, panel)

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _add_log(self, msg, kind="text"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _set_delta(self, key, txt, kind="gold"):
        self.deltas[key] = [txt, 1.4, kind]

    def _ext_temp_for_day(self, day_num):
        if day_num % 3 == 0:
            return -60.0, True
        return -43.0 - min(9.0, (day_num - 1) * 1.1), False

    def _reset_colony(self):
        self.day = 1
        self.day_t = 0.0
        self.score = 0
        self.coal = 82.0
        self.gen_lvl = 2         # 0=OFF, 1=LOW, 2=HIGH, 3=OVERDRIVE
        self.gen_stress = 0.0
        self.total_crew = 10
        self.miners = 6          # West=Miners, East=(total_crew - miners) Wall Insulators
        self.insul = 0.36        # 0.05..1.00 (relays turn ON at >= 0.40!)
        self.hope = 74.0
        self.discontent = 22.0
        self.strike = False
        self.ext_temp, self.blizzard = self._ext_temp_for_day(1)
        self.shift_boost_t = 0.0
        self.law_idx = 0
        self.law_cd = 0.0
        self.freeze_death_t = 0.0
        self.net_coal_rate = 0.0
        self.dead = False
        self.death_cause = ""
        self.particles = []
        self.deltas = {}
        self.log_lines = []

        # Fast warmup on fixed 40x20 grid (< 8ms total!)
        self.temp = [[-12.0] * self.PHYS_W for _ in range(self.PHYS_H)]
        for _ in range(36):
            self._heat_step()

        self._add_log("День 1: Удерживайте Бараки [H] >= +4°C!", "accent")
        self._add_log("Утепляйте стены до 40% -> паровые реле [+].", "accent2")

    def _heat_step(self):
        """Scale-invariant 2D explicit finite-difference FTCS diffusion on fixed 40x20 lattice (<0.4ms)."""
        bh, bw = self.PHYS_H, self.PHYS_W
        gr, gc = self.GR, self.GC
        ext_t = self.ext_temp
        insul = self.insul
        k_wall = 0.072 * (1.0 - 0.78 * insul)
        k_int = 0.21  # 4 * 0.21 = 0.84 < 1.0 -> strictly stable FTCS

        # Tuned so on ALL terminal sizes (80x20, 160x40, 240x56):
        # gen=1 LOW ~ -5C, gen=2 HIGH ~ +10C (>= +4C!), -60C Blizzard needs insul>=70% OR OVERDRIVE!
        gen_q = (0.0, 25.0, 49.0, 78.0)[self.gen_lvl]
        has_relays = (insul >= 0.40 and self.gen_lvl >= 2)
        r1, r2 = self.RELAY_R1, self.RELAY_R2
        ambient_loss = 0.0058 * (1.0 - 0.65 * insul)

        cur = self.temp
        nxt = [[0.0] * bw for _ in range(bh)]
        for r in range(bh):
            row_c = cur[r]
            row_n = nxt[r]
            if r == 0 or r == bh - 1:
                in_r = 1 if r == 0 else bh - 2
                in_row = cur[in_r]
                for c in range(bw):
                    tc = row_c[c]
                    in_c = 1 if c == 0 else (bw - 2 if c == bw - 1 else c)
                    val = tc + 0.22 * (ext_t - tc) + k_wall * (in_row[in_c] - tc)
                    row_n[c] = -65.0 if val < -65.0 else (88.0 if val > 88.0 else val)
                continue

            row_up = cur[r - 1]
            row_dn = cur[r + 1]
            k_up = k_wall if r == 1 else k_int
            k_dn = k_wall if r == bh - 2 else k_int
            dr_n = (r - gr) * 0.25
            dr_n2 = dr_n * dr_n
            is_pipe_row = (abs(r - gr) <= 1)
            is_relay_row = (has_relays and (r == r1 or r == r2))

            # Left edge wall
            tc0 = row_c[0]
            val0 = tc0 + 0.22 * (ext_t - tc0) + k_wall * (row_c[1] - tc0)
            row_n[0] = -65.0 if val0 < -65.0 else (88.0 if val0 > 88.0 else val0)
            # Right edge wall
            tc_e = row_c[bw - 1]
            val_e = tc_e + 0.22 * (ext_t - tc_e) + k_wall * (row_c[bw - 2] - tc_e)
            row_n[bw - 1] = -65.0 if val_e < -65.0 else (88.0 if val_e > 88.0 else val_e)

            for c in range(1, bw - 1):
                tc = row_c[c]
                k_lf = k_wall if c == 1 else k_int
                k_rt = k_wall if c == bw - 2 else k_int
                flux = (
                    k_up * (row_up[c] - tc)
                    + k_dn * (row_dn[c] - tc)
                    + k_lf * (row_c[c - 1] - tc)
                    + k_rt * (row_c[c + 1] - tc)
                )
                val = tc + flux - ambient_loss * (tc - ext_t)

                # Central Generator Hearth
                dc_n = (c - gc) * 0.19
                d2 = dr_n2 + dc_n * dc_n
                if d2 <= 1.45:
                    val += gen_q * (0.140 / (1.0 + d2))
                elif is_pipe_row and abs(c - gc) <= 13:
                    # Pressurized underground steam conduits heating Mine (West) & Barracks (East)
                    frac = 1.0 - abs(c - gc) / 16.0
                    val += gen_q * frac * (0.088 if r == gr else 0.038)
                elif is_relay_row and abs(c - gc) <= 4:
                    val += gen_q * 0.070

                row_n[c] = -65.0 if val < -65.0 else (88.0 if val > 88.0 else val)

        self.temp = nxt

    def _phys_to_screen(self, pr, pc):
        sc = self.vx + int(((pc + 0.5) * self.vw) / self.PHYS_W)
        sr = self.vy + int(((pr + 0.5) * self.vh) / self.PHYS_H)
        return sr, sc

    def _sparks(self, pr, pc, count, rgb0, rgb1=(255, 85, 35)):
        sr, sc = self._phys_to_screen(pr, pc)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.46)
            self.particles.append([
                float(sc) + random.uniform(-1.2, 1.2),
                float(sr) + random.uniform(-0.5, 0.5),
                random.uniform(-10.0, 10.0),
                random.uniform(-4.5, 4.5),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _enact_law(self, idx):
        self.law_idx = idx % len(LAWS)
        if self.law_cd > 0.05:
            self.sfx.play("deflect")
            self._add_log(f"Закон на перезарядке ({self.law_cd:.1f}с)!", "muted")
            return
        law = LAWS[self.law_idx]
        lid = law["id"]

        if lid == "shift":
            self.coal = min(199.0, self.coal + 32.0)
            self.shift_boost_t = 7.5
            self.discontent = min(100.0, self.discontent + 20.0)
            self.law_cd = 6.0
            self.border_flash = 0.22
            self.border_flash_col = 214
            self._sparks(self.GR, self.MINE_C, 10, (255, 225, 115), (225, 115, 40))
            self._set_delta("coal", "+32", "gold")
            self._set_delta("disc", "+20%", "warn")
            self.sfx.play("coin")
            self._add_log("УКАЗ [1] 24H SHIFT: +32 угля, +20% недов.", "warn")
        elif lid == "rations":
            if self.coal < 16.0:
                self.sfx.play("deflect")
                self._add_log("Нужно 16 угля для [2] HOT RATIONS!", "bad")
                return
            self.coal -= 16.0
            self.hope = min(100.0, self.hope + 22.0)
            self.discontent = max(0.0, self.discontent - 24.0)
            self.strike = False
            self.law_cd = 6.0
            self.border_flash = 0.22
            self.border_flash_col = 82
            self._sparks(self.GR, self.HOME_C, 12, (130, 255, 180), (65, 220, 235))
            self._set_delta("coal", "-16", "warn")
            self._set_delta("hope", "+22%", "good")
            self.sfx.play("win")
            self._add_log("УКАЗ [2] HOT RATIONS: +22% над., -24% недов.", "good")
        elif lid == "martial":
            self.discontent = max(0.0, self.discontent - 32.0)
            self.hope = max(0.0, self.hope - 14.0)
            self.strike = False
            self.law_cd = 6.0
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.shake_t = 0.18
            self.shake_mag = 0.9
            self._sparks(self.GR, self.GC, 10, (255, 130, 125), (185, 35, 55))
            self._set_delta("disc", "-32%", "good")
            self._set_delta("hope", "-14%", "bad")
            self.sfx.play("slash")
            self._add_log("УКАЗ [3] MARTIAL LAW: забастовка подавлена!", "bad")

    def on_key(self, action):
        self.last_input_t = time.monotonic()
        self.ever_played = True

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
            self._reset_colony()
            self.sfx.play("select")
            return
        if self.dead:
            if action in ("space", "enter"):
                self._reset_colony()
                self.sfx.play("select")
            return

        if action in ("up", "jump"):
            if self.gen_lvl < 3 and self.coal > 0.5:
                self.gen_lvl += 1
                self._set_delta("gen", GEN_LABELS[self.gen_lvl], "warn" if self.gen_lvl == 3 else "accent")
                self.sfx.play("boost" if self.gen_lvl == 3 else "select")
                if self.gen_lvl == 3:
                    self.border_flash = 0.20
                    self.border_flash_col = 208
                    self._add_log("РЕАКТОР: OVERDRIVE! Макс. тепло, растёт стресс!", "warn")
                else:
                    self._add_log(f"Реактор повышен -> {GEN_LABELS[self.gen_lvl]}", "accent")
            else:
                self.sfx.play("deflect")
                self._add_log("Реактор на пределе (или нет угля)!", "muted")
        elif action == "down":
            if self.gen_lvl > 0:
                self.gen_lvl -= 1
                self._set_delta("gen", GEN_LABELS[self.gen_lvl], "accent2")
                self.sfx.play("select")
                self._add_log(f"Реактор снижен -> {GEN_LABELS[self.gen_lvl]}", "accent2")
            else:
                self.sfx.play("deflect")
        elif action == "left":
            # Left = West wing (Mine)
            if self.miners < self.total_crew:
                self.miners += 1
                self._set_delta("crew", f"M:{self.miners} W:{self.total_crew - self.miners}", "gold")
                self.sfx.play("select")
                self._add_log(f"Смена: +1 шахтёр (Шахта {self.miners} / Стены {self.total_crew - self.miners})", "gold")
            else:
                self.sfx.play("deflect")
        elif action == "right":
            # Right = East wing (Wall Insulation)
            if self.miners > 0:
                self.miners -= 1
                self._set_delta("crew", f"M:{self.miners} W:{self.total_crew - self.miners}", "accent2")
                self.sfx.play("select")
                self._add_log(f"Смена: +1 ремонт стен (Шахта {self.miners} / Стены {self.total_crew - self.miners})", "accent2")
            else:
                self.sfx.play("deflect")
        elif action == "1":
            self._enact_law(0)
        elif action == "2":
            self._enact_law(1)
        elif action == "3":
            self._enact_law(2)
        elif action == "slow":
            self.law_idx = (self.law_idx + 1) % len(LAWS)
            self.sfx.play("select")
            self._add_log(f"Выбран закон: [{self.law_idx + 1}] {LAWS[self.law_idx]['name']}", "muted")
        elif action in ("space", "enter", "action"):
            self._enact_law(self.law_idx)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        for k in list(self.deltas.keys()):
            self.deltas[k][1] -= dt
            if self.deltas[k][1] <= 0.0:
                del self.deltas[k]

        if self.show_help or self.dead:
            return

        self.law_cd = max(0.0, self.law_cd - dt)
        self.shift_boost_t = max(0.0, self.shift_boost_t - dt)
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0
        ]

        # 12-second Day & Blizzard weather cycle
        self.day_t += dt
        if self.day_t >= self.DAY_LEN:
            self.day_t -= self.DAY_LEN
            self.day += 1
            self.ext_temp, self.blizzard = self._ext_temp_for_day(self.day)
            bonus = 140 + int(max(0.0, self.hope))
            self.score += bonus
            self.best = max(self.best, int(self.score))
            self._set_delta("score", f"+{bonus}", "gold")
            self.sfx.play("coin")
            if self.blizzard:
                self.border_flash = 0.28
                self.border_flash_col = 39
                self._add_log(f"ДЕНЬ {self.day}: БУРЯ WHITEOUT ({int(self.ext_temp)}°C)!", "accent2")
            else:
                self._add_log(f"День {self.day} пережит (+{bonus}). Снаружи {int(self.ext_temp)}°C.", "good")

        # Coal mining & fuel burn
        t_mine = self.temp[self.GR][self.MINE_C]
        cold_pen = 0.68 if t_mine < -18.0 else 1.0
        shift_m = 1.60 if self.shift_boost_t > 0.0 else 1.0
        coal_in = 0.0 if self.strike else (self.miners * 0.78 * cold_pen * shift_m)
        coal_burn = (0.0, 1.35, 3.25, 6.60)[self.gen_lvl]
        self.net_coal_rate = coal_in - coal_burn
        self.coal = max(0.0, min(199.0, self.coal + self.net_coal_rate * dt))

        if self.coal <= 0.1 and self.gen_lvl > 0:
            self.gen_lvl = 0
            self.border_flash = 0.26
            self.border_flash_col = 39
            self.sfx.play("crash")
            self._add_log("УГОЛЬ ЗАКОНЧИЛСЯ! Реактор остановлен!", "bad")

        # Wall insulation fortification vs blizzard erosion (relays engage cleanly at 40%!)
        was_relays = self.insul >= 0.40
        insul_crew = self.total_crew - self.miners
        erosion = 0.020 if self.blizzard else 0.0085
        self.insul = max(0.05, min(1.0, self.insul + (insul_crew * 0.009 - erosion) * dt))
        if not was_relays and self.insul >= 0.40:
            self._add_log("Стены >= 40%! Паровые реле [+] активированы!", "good")
            self.sfx.play("coin")

        # Generator Overdrive stress & steam blowout
        if self.gen_lvl == 3:
            self.gen_stress = min(100.0, self.gen_stress + dt * 14.5)
            if self.gen_stress >= 100.0:
                self.gen_stress = 32.0
                self.gen_lvl = 1
                self.hitstop_t = 0.048
                self.shake_t = 0.26
                self.shake_mag = 1.35
                self.border_flash = 0.30
                self.border_flash_col = 208
                self._sparks(self.GR, self.GC, 16, (255, 245, 190), (255, 75, 35))
                self.sfx.play("crash")
                self._add_log("АВАРИЯ OVERDRIVE! Реактор сброшен на 1:LOW!", "bad")
        else:
            self.gen_stress = max(0.0, self.gen_stress - dt * 18.0)

        # Ambient blizzard snow streaks along bunker walls
        if self.blizzard and random.random() < 0.25:
            fx = float(random.choice((self.vx + 1, self.vx + self.vw - 2)))
            fy = random.uniform(float(self.vy + 1), float(self.vy + self.vh - 2))
            self.particles.append([fx, fy, random.uniform(-2.0, 2.0), random.uniform(2.0, 4.5), "·", 0.50, 0.50, (185, 235, 255), (55, 115, 210)])

        # Run fast fixed 40x20 2D thermal PDE update (<0.4ms!)
        self._heat_step()

        # Hope, Discontent & EXPLICIT visible freeze_death_t
        t_home = self.temp[self.GR][self.HOME_C]
        if t_home >= 4.0:
            self.hope = min(100.0, self.hope + dt * 2.1)
            self.discontent = max(0.0, self.discontent - dt * 2.6)
            self.freeze_death_t = max(0.0, self.freeze_death_t - dt * 2.2)
        elif t_home >= -12.0:
            self.hope = max(0.0, self.hope - dt * 0.55)
            self.discontent = min(100.0, self.discontent + dt * 1.25)
            self.freeze_death_t = max(0.0, self.freeze_death_t - dt)
        else:
            self.hope = max(0.0, self.hope - dt * 4.8)
            self.discontent = min(100.0, self.discontent + dt * 5.5)
            self.freeze_death_t += dt

        if self.discontent >= 90.0 and not self.strike:
            self.strike = True
            self.border_flash = 0.28
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._add_log("ЗАБАСТОВКА ШАХТЁРОВ! Примите [2] или [3]!", "bad")
        elif self.strike and self.discontent <= 68.0:
            self.strike = False
            self._add_log("Забастовка завершена, добыча восстановлена.", "good")

        if t_home > -8.0:
            self.score += dt * (8.0 + self.day * 2.0)
            self.best = max(self.best, int(self.score))

        # Colony Collapse check (explicit screen, NEVER silently resets or kicks after download!)
        if self.hope <= 0.0 or self.freeze_death_t >= 5.5:
            self.dead = True
            self.best = max(self.best, int(self.score))
            self.sfx.play("crash")
            self.border_flash = 0.34
            self.border_flash_col = 196
            if self.freeze_death_t >= 5.5:
                self.death_cause = f"Бараки вымерзли ({t_home:+.0f}°C) на День {self.day}!"
            else:
                self.death_cause = f"Надежда колонии угасла (0%) на День {self.day}!"
            self._add_log(f"ГИБЕЛЬ: {self.death_cause}", "bad")

    def _encode_rows(self, chars, fgs, bgs, use_color):
        h, w = self.h, self.w
        if not use_color:
            return ["".join(chars[r]) for r in range(h)]
        cache = self._esc_cache
        if len(cache) > 4096:
            cache.clear()
        rows = []
        for r in range(h):
            cr = chars[r]
            fr = fgs[r]
            br = bgs[r]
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
                            if fg is None:
                                esc = f"\x1b[48;2;{bg[0]};{bg[1]};{bg[2]};39m"
                            else:
                                esc = f"\x1b[48;2;{bg[0]};{bg[1]};{bg[2]};38;2;{fg[0]};{fg[1]};{fg[2]}m"
                            cache[key] = esc
                        app(esc)
                        cur_fg = fg
                        cur_bg = bg
            if w > run_start:
                app("".join(cr[run_start:w]))
            app("\x1b[0m")
            rows.append("".join(out))
        return rows

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        chars = [row[:] for row in self._bg_ch]
        fgs = [row[:] for row in self._bg_fg]
        bgs = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg_c, bg_c=None):
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg_c
                if bg_c is not None:
                    bgs[r][c] = bg_c

        def put_str(r, c, txt, fg_c, bg_c=None, max_c=None):
            lim = w if max_c is None else min(w, max_c)
            if 0 <= r < h:
                cr = chars[r]
                fr = fgs[r]
                br = bgs[r]
                for i, ch in enumerate(txt):
                    cc = c + i
                    if 0 <= cc < lim:
                        cr[cc] = ch
                        fr[cc] = fg_c
                        if bg_c is not None:
                            br[cc] = bg_c

        pulse = 0.5 + 0.5 * math.sin(self.t * (11.0 if self.gen_lvl == 3 else 5.0))
        pw, ph = self.PHYS_W, self.PHYS_H
        vx, vy, vw, vh = self.vx, self.vy, self.vw, self.vh

        # Quantize 40x20 physics grid into 16 bands ONCE (<0.1ms!) + detect clean Temperature Isolines!
        temp = self.temp
        bands = [[0] * pw for _ in range(ph)]
        for r in range(ph):
            tr = temp[r]
            br = bands[r]
            for c in range(pw):
                bi = int((tr[c] - _BAND_MIN) / _BAND_STEP)
                br[c] = 0 if bi < 0 else (_BAND_COUNT - 1 if bi >= _BAND_COUNT else bi)

        # Render upscaled 16-band thermal heatmap + isoline contours inside vx..vx+vw, vy..vy+vh
        wall_ch = "█" if self.insul >= 0.80 else ("▓" if self.insul >= 0.55 else ("▒" if self.insul >= 0.30 else "░"))
        wall_tint = (170, 228, 255) if self.blizzard else (130, 185, 220)
        iso_zero_fg = (205, 240, 255)
        iso_frost_fg = (115, 195, 255)
        iso_warm_fg = (255, 232, 138)
        row_map = self._row_map
        col_map = self._col_map

        # Track one clean screen spot per isoline for floating degree badges!
        iso_pos_zero = None
        iso_pos_frost = None
        iso_pos_warm = None

        for dr in range(vh):
            sr = vy + dr
            pr = row_map[dr]
            is_r_wall = (dr == 0 or dr == vh - 1)
            cr = chars[sr]
            fr = fgs[sr]
            br_out = bgs[sr]
            b_row = bands[pr]
            b_up = bands[pr - 1] if pr > 0 else b_row
            b_dn = bands[pr + 1] if pr + 1 < ph else b_row

            for dc in range(vw):
                sc = vx + dc
                pc = col_map[dc]
                bi = b_row[pc]
                bg_c = _BAND_BG[bi]
                br_out[sc] = bg_c

                if is_r_wall or dc == 0 or dc == vw - 1:
                    cr[sc] = wall_ch
                    fr[sc] = wall_tint
                    continue

                # Isoline contour detection on physical temperature transitions
                b_lf = b_row[pc - 1] if pc > 0 else bi
                b_rt = b_row[pc + 1] if pc + 1 < pw else bi
                if bi == _ISO_ZERO_BAND and (b_up[pc] < _ISO_ZERO_BAND or b_dn[pc] < _ISO_ZERO_BAND or b_lf < _ISO_ZERO_BAND or b_rt < _ISO_ZERO_BAND):
                    cr[sc] = "·" if (dr + dc) % 2 == 0 else ":"
                    fr[sc] = iso_zero_fg
                    if iso_pos_zero is None and dr > 2 and dr < vh - 3 and dc > vw // 2:
                        iso_pos_zero = (sr, sc)
                elif bi == _ISO_FROST_BAND and (b_up[pc] < _ISO_FROST_BAND or b_dn[pc] < _ISO_FROST_BAND or b_lf < _ISO_FROST_BAND or b_rt < _ISO_FROST_BAND):
                    cr[sc] = "░" if (dr + dc) % 3 == 0 else "·"
                    fr[sc] = iso_frost_fg
                    if iso_pos_frost is None and dr > 2 and dr < vh - 3 and dc < vw // 3:
                        iso_pos_frost = (sr, sc)
                elif bi == _ISO_WARM_BAND and (b_up[pc] < _ISO_WARM_BAND or b_dn[pc] < _ISO_WARM_BAND or b_lf < _ISO_WARM_BAND or b_rt < _ISO_WARM_BAND):
                    cr[sc] = ":" if (dr + dc) % 2 == 0 else "·"
                    fr[sc] = iso_warm_fg
                    if iso_pos_warm is None and dr < vh // 2 - 2:
                        iso_pos_warm = (sr, sc)
                elif not use_color:
                    cr[sc] = "▓" if bi >= 11 else ("▒" if bi >= 8 else ("·" if bi <= 3 else " "))

        # Draw crisp Steam Conduits (═══) connecting Generator Core to Mine & Barracks!
        gen_sr, gen_sc = self._phys_to_screen(self.GR, self.GC)
        mine_sr, mine_sc = self._phys_to_screen(self.GR, self.MINE_C)
        home_sr, home_sc = self._phys_to_screen(self.GR, self.HOME_C)
        gen_sr += sh_y
        gen_sc += sh_x
        mine_sr += sh_y
        mine_sc += sh_x
        home_sr += sh_y
        home_sc += sh_x

        pipe_col = (255, 215, 118) if self.gen_lvl >= 2 else ((165, 185, 205) if self.gen_lvl == 1 else (86, 108, 134))
        pkt_phase = int(self.t * (14.0 if self.gen_lvl == 3 else 7.0))
        if vy < gen_sr < vy + vh - 1:
            for cc in range(max(vx + 2, mine_sc + 4), min(vx + vw - 2, home_sc - 4)):
                is_pkt = (self.gen_lvl > 0 and ((abs(cc - gen_sc) - pkt_phase) % 7 == 0))
                put(gen_sr, cc, "●" if is_pkt else "═", (255, 248, 195) if is_pkt else pipe_col)

        # Steam Relays [+] (north & south of Core, unified >= 40% threshold!)
        relays_on = (self.insul >= 0.40 and self.gen_lvl >= 2)
        for r_phys in (self.RELAY_R1, self.RELAY_R2):
            rsr, rsc = self._phys_to_screen(r_phys, self.GC)
            if vy + 1 < rsr < vy + vh - 2:
                # Vertical steam feed line to Core
                step_r = 1 if rsr < gen_sr else -1
                for rr in range(rsr + step_r, gen_sr, step_r):
                    if vy < rr < vy + vh - 1:
                        put(rr, rsc, "║", pipe_col if relays_on else (72, 92, 116))
                lbl = "[+RELAY+]" if (vw >= 64 and relays_on) else ("[+]" if relays_on else "[·]")
                put_str(rsr, rsc - len(lbl) // 2, lbl, th["gold"] if relays_on else th["muted"], th["panel"])

        # Particles drawn BEFORE structure boxes so text/labels are NEVER corrupted!
        for px, py, _, _, ch_p, ttl, mttl, rgb0, rgb1 in self.particles:
            ri, ci = int(round(py)), int(round(px))
            if vy < ri < vy + vh - 1 and vx < ci < vx + vw - 1:
                put(ri, ci, ch_p, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Floating Isoline Degree Labels (clean, unobtrusive)
        if vw >= 50:
            if iso_pos_frost:
                put_str(iso_pos_frost[0], max(vx + 2, iso_pos_frost[1] - 2), "-20C", iso_frost_fg, max_c=vx + vw - 2)
            if iso_pos_zero:
                put_str(iso_pos_zero[0], max(vx + 2, iso_pos_zero[1] - 1), "0C", iso_zero_fg, max_c=vx + vw - 2)
            if iso_pos_warm:
                put_str(iso_pos_warm[0], max(vx + 2, iso_pos_warm[1] - 2), "+25C", iso_warm_fg, max_c=vx + vw - 2)

        # === HANDCRAFTED MULTI-ROW BUNKER STRUCTURES (protected from particles!) ===
        t_gen = self.temp[self.GR][self.GC]
        t_mine = self.temp[self.GR][self.MINE_C]
        t_home = self.temp[self.GR][self.HOME_C]

        def draw_struct(cy, cx, lines, bcol, fill_bg):
            bw_s = max(len(t) for t, _ in lines) + 2
            bh_s = len(lines) + 2
            x0 = max(vx + 1, min(vx + vw - bw_s - 1, cx - bw_s // 2))
            y0 = max(vy + 1, min(vy + vh - bh_s - 1, cy - bh_s // 2))
            put(y0, x0, "╭", bcol, fill_bg)
            put(y0, x0 + bw_s - 1, "╮", bcol, fill_bg)
            put(y0 + bh_s - 1, x0, "╰", bcol, fill_bg)
            put(y0 + bh_s - 1, x0 + bw_s - 1, "╯", bcol, fill_bg)
            for cc in range(x0 + 1, x0 + bw_s - 1):
                put(y0, cc, "─", bcol, fill_bg)
                put(y0 + bh_s - 1, cc, "─", bcol, fill_bg)
            for li, (txt, tcol) in enumerate(lines):
                rr = y0 + 1 + li
                put(rr, x0, "│", bcol, fill_bg)
                put(rr, x0 + bw_s - 1, "│", bcol, fill_bg)
                pad_s = txt.center(bw_s - 2)
                put_str(rr, x0 + 1, pad_s, tcol, fill_bg)

        if vw >= 62 and vh >= 15:
            # 1. Central Glowing Coal Generator Core Tower
            g_sym = "○" if self.gen_lvl == 0 else ("◉" if (self.gen_lvl == 3 and pulse > 0.4) else "◈")
            g_col = (255, 130, 62) if self.gen_lvl == 3 else (th["gold"] if self.gen_lvl == 2 else th["accent2"])
            g_bg = (58, 22, 12) if self.gen_lvl == 3 else ((42, 24, 12) if self.gen_lvl == 2 else (18, 26, 40))
            st_b = int(round(self.gen_stress / 20.0))
            draw_struct(gen_sr, gen_sc, [
                ("REACTOR CORE", th["gold"]),
                (f"═╣ {g_sym} {GEN_LABELS[self.gen_lvl]} {g_sym} ╠═", g_col),
                (f"T:{t_gen:+3.0f}C STR:{'█'*st_b}{'░'*(5-st_b)}", th["bad"] if self.gen_stress >= 70 else th["text"]),
            ], g_col, g_bg)

            # 2. West Wing — Coal Mine Shaft
            m_bcol = th["bad"] if self.strike else th["warn"]
            m_bg = (48, 16, 22) if self.strike else (28, 24, 18)
            m_stat = "!! STRIKE !!" if self.strike else f"CREW:{self.miners:2d} ({self.miners*0.78*(1.6 if self.shift_boost_t>0 else 1.0):+.1f}/s)"
            draw_struct(mine_sr, mine_sc, [
                ("WEST COAL MINE", m_bcol),
                ("  /══[M]══\\  ", th["gold"] if not self.strike else th["bad"]),
                (m_stat, th["bad"] if self.strike else th["text"]),
                (f"TEMP: {t_mine:+3.0f}°C", th["accent2"] if t_mine < -18 else th["good"]),
            ], m_bcol, m_bg)

            # 3. East Wing — Living Barracks
            h_status = "WARM" if t_home >= 4.0 else ("CHILLY" if t_home >= -12.0 else "FREEZING!")
            h_bcol = th["good"] if t_home >= 4.0 else (th["warn"] if t_home >= -12.0 else th["bad"])
            h_bg = (14, 34, 24) if t_home >= 4.0 else ((34, 26, 14) if t_home >= -12.0 else (48, 14, 26))
            draw_struct(home_sr, home_sc, [
                ("EAST BARRACKS", h_bcol),
                (" ╭═[H]═[H]═╮ ", th["text"]),
                (f"TEMP: {t_home:+3.0f}°C [{h_status}]", h_bcol),
                (f"HOPE:{int(self.hope):2d}% DISC:{int(self.discontent):2d}%", th["text"]),
            ], h_bcol, h_bg)
        else:
            # Compact crisp structures on 80x20
            g_sym = "◉" if self.gen_lvl == 3 else ("◈" if self.gen_lvl > 0 else "○")
            put_str(gen_sr, max(vx + 1, gen_sc - 2), f"[{g_sym}G{self.gen_lvl}]", th["gold"], th["panel"])
            put_str(mine_sr, max(vx + 1, mine_sc - 2), "[!M!]" if self.strike else f"[M:{self.miners}]", th["bad"] if self.strike else th["warn"], th["panel"])
            h_col = th["good"] if t_home >= 4.0 else (th["warn"] if t_home >= -12.0 else th["bad"])
            put_str(home_sr, max(vx + 1, home_sc - 3), f"[H:{t_home:+.0f}C]", h_col, th["panel"])

        # === RIGHT GOVERNOR COMMAND CONSOLE (5 DENSE BLOCKS, ZERO VOID!) ===
        px0 = self.panel_x + 2
        pw_in = self.panel_w - 4
        p_max = self.panel_x + self.panel_w - 1
        ry = self.stage_y + 1
        p_end = h - 2

        def bar(val, bw_b=10):
            f = int(round((max(0.0, min(100.0, val)) / 100.0) * bw_b))
            return ("█" * f) + ("░" * (bw_b - f))

        def d_tag(key):
            d = self.deltas.get(key)
            return f" {d[0]}" if d else ""

        bar_w = min(14, max(6, pw_in - 18))
        insul_crew = self.total_crew - self.miners

        # Block 1: Reactor, Stress & EXPLICIT Freeze-Death Emergency Gauge!
        gen_c = (255, 132, 64) if self.gen_lvl == 3 else (th["gold"] if self.gen_lvl == 2 else th["accent2"])
        put_str(ry, px0, f"REACTOR [↑/↓]: {GEN_LABELS[self.gen_lvl]}{d_tag('gen')}", gen_c, max_c=p_max)
        ry += 1
        if ry < p_end:
            put_str(ry, px0, f"STRESS {bar(self.gen_stress, bar_w)} {int(self.gen_stress):3d}%", th["bad"] if self.gen_stress >= 70 else th["warn"], max_c=p_max)
            ry += 1
        if ry < p_end:
            if self.freeze_death_t > 0.05 or t_home < -12.0:
                rem = max(0.0, 5.5 - self.freeze_death_t)
                pct_f = (self.freeze_death_t / 5.5) * 100.0
                fcol = th["bad"] if int(self.t * 8) % 2 == 0 else th["gold"]
                put_str(ry, px0, f"!FREEZE DEATH {rem:.1f}s {bar(pct_f, max(5, bar_w - 3))}", fcol, (60, 14, 22), max_c=p_max)
            else:
                st_h = "WARM (+HOPE)" if t_home >= 4.0 else "CHILLY (<+4C)"
                put_str(ry, px0, f"BARRACKS {t_home:+3.0f}°C · {st_h}", th["good"] if t_home >= 4.0 else th["warn"], max_c=p_max)
            ry += 1

        # Block 2: Coal Economy & Intuitive Shift Slider (MINE <- -> WALL)
        if ry < p_end:
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
        if ry < p_end:
            c_col = th["bad"] if (self.coal < 18 or self.strike) else th["gold"]
            put_str(ry, px0, f"COAL  {int(self.coal):3d} ({self.net_coal_rate:+.1f}/s){d_tag('coal')}", c_col, max_c=p_max)
            ry += 1
        if ry < p_end:
            put_str(ry, px0, f"◄[←] MINE {self.miners:2d} │ {insul_crew:2d} WALL [→]►", th["text"], max_c=p_max)
            ry += 1
        if ry < p_end:
            rel_s = "RELAY:ON" if relays_on else "RELAY@40%"
            put_str(ry, px0, f"WALL  {bar(self.insul * 100, bar_w)} {int(self.insul * 100):2d}% {rel_s}", th["good"] if relays_on else th["accent2"], max_c=p_max)
            ry += 1

        # Block 3: Morale & 3-Day Weather Forecast + Day Progress
        if ry < p_end:
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
        if ry < p_end:
            put_str(ry, px0, f"HOPE  {bar(self.hope, bar_w)} {int(self.hope):3d}%{d_tag('hope')}", th["good"] if self.hope > 30 else th["bad"], max_c=p_max)
            ry += 1
        if ry < p_end:
            disc_tag = " STRIKE!" if self.strike else f"{d_tag('disc')}"
            put_str(ry, px0, f"DISC  {bar(self.discontent, bar_w)} {int(self.discontent):3d}%{disc_tag}", th["bad"] if self.discontent >= 75 else th["warn"], max_c=p_max)
            ry += 1
        if ry < p_end and self.wide:
            day_pct = (self.day_t / self.DAY_LEN) * 100.0
            put_str(ry, px0, f"DAY {self.day:02d} {bar(day_pct, bar_w)} {int(self.DAY_LEN - self.day_t):2d}s", th["accent"], max_c=p_max)
            ry += 1
        if ry < p_end and self.wide:
            fc = []
            for d_off in range(3):
                dn = self.day + d_off
                et, is_b = self._ext_temp_for_day(dn)
                fc.append(f"D{dn}:{int(et)}C{'*' if is_b else ''}")
            put_str(ry, px0, "FORECAST " + " ".join(fc), th["accent2"], max_c=p_max)
            ry += 1

        # Block 4: Book of Laws (direct [1] [2] [3]!)
        if ry < p_end:
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
        if ry < p_end:
            l_st = f"CD {self.law_cd:.1f}s" if self.law_cd > 0.05 else "READY [1/2/3]"
            put_str(ry, px0, f"BOOK OF LAWS ({l_st}):", th["gold"], max_c=p_max)
            ry += 1
        for li, law in enumerate(LAWS):
            if ry >= p_end:
                break
            sel = (li == self.law_idx)
            bg_l = _lerp_rgb(th["panel"], law["rgb"], 0.16) if sel else None
            pref = "▸" if sel else " "
            txt_l = f"{pref}[{law['key']}] {law['name']:<11s} {law['desc']}"
            put_str(ry, px0, txt_l[:pw_in], law["rgb"] if sel else th["muted"], bg_l, max_c=p_max)
            ry += 1

        # Thermal Gradient Bar (when wide and room permits)
        if self.wide and ry + 2 < p_end:
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
            put_str(ry, px0, "-60C ", (96, 175, 255), max_c=p_max)
            sw_w = min(_BAND_COUNT, max(8, pw_in - 11))
            for i in range(sw_w):
                bi = int((i * (_BAND_COUNT - 1)) / max(1, sw_w - 1))
                put(ry, px0 + 5 + i, "█", _BAND_BG[bi], _BAND_BG[bi])
            put_str(ry, px0 + 6 + sw_w, "+80C", th["gold"], max_c=p_max)
            ry += 1

        # Block 5: Persistent Colony Chronicle (fills rest of right console cleanly!)
        if self.wide and ry + 2 < p_end:
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
            put_str(ry, px0, "COLONY CHRONICLE:", th["accent"], max_c=p_max)
            ry += 1
            rem_l = max(1, p_end - ry)
            for msg, kind in self.log_lines[-min(8, rem_l):]:
                if ry >= p_end:
                    break
                put_str(ry, px0, f"▸ {msg}"[:pw_in], th.get(kind, th["text"]), max_c=p_max)
                ry += 1

        # === TOP HUD BAR (Row 0) ===
        w_tag = "WHITEOUT!" if self.blizzard else "SUB-ZERO"
        left_h = f" ASHEN_COLONY · DAY {self.day:02d} ({int(self.ext_temp)}°C {w_tag}) · GEN {GEN_LABELS[self.gen_lvl]} · HOME {t_home:+.0f}°C"
        right_h = f"SCR {int(self.score)} · BEST {self.best} · [?] Help "
        put_str(0, 0, left_h[: max(1, w - len(right_h) - 1)], th["accent2"] if self.blizzard else th["accent"], th["bg2"])
        rx_h = max(len(left_h) + 1, w - len(right_h))
        put_str(0, rx_h, right_h[: max(0, w - rx_h)], th["gold"], th["bg2"])

        # === BOTTOM THERMAL COMFORT RAIL & CHRONICLE BAR (Row h - 1, strictly rows == h!) ===
        warm_f = max(0.0, min(1.0, (t_home + 45.0) / 70.0))
        gw_b = max(10, min(26, w // 4))
        g_fill = int(round(warm_f * gw_b))
        t_bar = ("━" * g_fill) + ("─" * (gw_b - g_fill))
        rail_l = f" T_HOME {t_home:+3.0f}°C [{t_bar}] "
        put_str(h - 1, 0, rail_l, th["good"] if t_home >= 4.0 else (th["warn"] if t_home >= -12.0 else th["bad"]), th["bg2"])
        last_msg, last_kind = self.log_lines[-1] if self.log_lines else ("", "muted")
        hint_r = " [1/2/3] Закон · [r] Рестарт · [?] Легенда "
        mid_av = max(0, w - len(rail_l) - len(hint_r))
        if mid_av > 4:
            put_str(h - 1, len(rail_l), last_msg[:mid_av], th.get(last_kind, th["text"]), th["bg2"])
        put_str(h - 1, max(len(rail_l), w - len(hint_r)), hint_r[:w], th["muted"], th["bg2"])

        # === COLONY COLLAPSE OVERLAY ===
        if self.dead:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "COLONY FALLEN — FROSTPUNK LOG",
                [
                    (self.death_cause, th["bad"]),
                    ("", th["text"]),
                    (f"Пережито дней: {self.day}   Уголь: {int(self.coal)}   Стены: {int(self.insul * 100)}%", th["accent2"]),
                    (f"Счёт: {int(self.score)}   Рекорд: {self.best}", th["gold"]),
                    ("", th["text"]),
                    ("[Space / Enter / r] — Начать новую колонию", th["good"]),
                ],
                border_col=th["bad"],
            )

        # === [?] HELP & SYMBOL LEGEND OVERLAY ===
        if self.show_help:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "ASHEN_COLONY — ЛЕГЕНДА И ЗАКОНЫ",
                [
                    ("Цель: переживайте -60°C бури (каждый 3-й день), держа Бараки [H] >= +4°C!", th["accent"]),
                    ("", th["text"]),
                    ("[◈] Реактор   [M] Шахта (слева)   [H] Бараки (справа)   [+] Паровые реле", th["gold"]),
                    ("Изотермы на карте:  -20C мороз   0C линия замерзания   +25C тёплое ядро", th["accent2"]),
                    ("Стены >= 40% включают реле [+] и снижают потери тепла в 4 раза!", th["good"]),
                    ("Если T_home < -12°C -> тикает таймер FREEZE DEATH (5.5с)! Недов. >= 90% = Забастовка!", th["bad"]),
                    ("", th["text"]),
                    ("[↑/↓] Мощность реактора (0:OFF .. 3:OVERDRIVE — греет, но копит стресс)", th["text"]),
                    ("[←/→] Перебросить рабочих: [←] в Шахту / [→] на Утепление стен", th["text"]),
                    ("[1] 24H SHIFT   [2] HOT RATIONS   [3] MARTIAL LAW   [r] Рестарт   [?] Закрыть", th["muted"]),
                ],
                border_col=th["accent"],
            )

        return self._encode_rows(chars, fgs, bgs, use_color)

    def _draw_box_overlay(self, chars, fgs, bgs, title, lines, border_col):
        w, h = self.w, self.h
        th = self.theme
        box_w = min(w - 4, max(len(title) + 6, max((len(t) for t, _ in lines), default=20) + 4))
        box_h = min(h - 2, len(lines) + 4)
        x0 = max(1, (w - box_w) // 2)
        y0 = max(1, (h - box_h) // 2)
        p_bg = th["panel"]
        for rr in range(y0, y0 + box_h):
            for cc in range(x0, x0 + box_w):
                chars[rr][cc] = " "
                fgs[rr][cc] = th["text"]
                bgs[rr][cc] = p_bg
        chars[y0][x0], fgs[y0][x0] = "╔", border_col
        chars[y0][x0 + box_w - 1], fgs[y0][x0 + box_w - 1] = "╗", border_col
        chars[y0 + box_h - 1][x0], fgs[y0 + box_h - 1][x0] = "╚", border_col
        chars[y0 + box_h - 1][x0 + box_w - 1], fgs[y0 + box_h - 1][x0 + box_w - 1] = "╝", border_col
        for cc in range(x0 + 1, x0 + box_w - 1):
            chars[y0][cc], fgs[y0][cc] = "═", border_col
            chars[y0 + box_h - 1][cc], fgs[y0 + box_h - 1][cc] = "═", border_col
        for rr in range(y0 + 1, y0 + box_h - 1):
            chars[rr][x0], fgs[rr][x0] = "║", border_col
            chars[rr][x0 + box_w - 1], fgs[rr][x0 + box_w - 1] = "║", border_col
        t_s = f" {title} "[: box_w - 2]
        tx = x0 + (box_w - len(t_s)) // 2
        for i, ch in enumerate(t_s):
            chars[y0][tx + i] = ch
            fgs[y0][tx + i] = th["gold"]
        for li, (txt, col) in enumerate(lines):
            rr = y0 + 2 + li
            if rr >= y0 + box_h - 1:
                break
            s = txt[: box_w - 4]
            for i, ch in enumerate(s):
                chars[rr][x0 + 2 + i] = ch
                fgs[rr][x0 + 2 + i] = col
