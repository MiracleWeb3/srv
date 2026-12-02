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


UNIT_CARDS = (
    {"id": "phalanx", "title": "+2 PHALANX", "glyph": "◆", "rule": "Щит-связка (-25% урон)", "rgb": (85, 228, 255)},
    {"id": "virus", "title": "+2 VIRUS", "glyph": "¤", "rule": "Перехват ИИ врагов!", "rgb": (215, 102, 255)},
    {"id": "splitter", "title": "+2 SPLITTER", "glyph": "◎", "rule": "Митоз: плодит бойцов", "rgb": (96, 250, 176)},
    {"id": "sniper", "title": "+2 SNIPER", "glyph": "▸", "rule": "Кайт + дальний биолуч", "rgb": (255, 226, 104)},
    {"id": "striker", "title": "+2 STRIKER", "glyph": "●", "rule": "Быстрый штурмовой рой", "rgb": (102, 200, 255)},
)

APEX_CARDS = (
    {"id": "mitosis_up", "title": "MITOSIS ++", "glyph": "✦", "rule": "Митоз всех +45% быстрее", "rgb": (108, 255, 192)},
    {"id": "shield_up", "title": "ARMOR LINK+", "glyph": "▣", "rule": "+25% HP и +4 радиус щита", "rgb": (92, 206, 255)},
    {"id": "dmg_up", "title": "TOXIN ENZYME", "glyph": "▲", "rule": "+25% урон всей колонии", "rgb": (255, 196, 86)},
    {"id": "surge_up", "title": "HYPER SURGE", "glyph": "◉", "rule": "Феромон копится +50%!", "rgb": (245, 128, 255)},
)

ORDERS = (
    ("ASSAULT", "1", "Штурм врага"),
    ("RALLY", "2", "Сбор у маяка (+)"),
    ("GUARD", "3", "Строй и кайт"),
)

_DEFAULT_THEME = {
    "key": "biolab",
    "name": "BIO-LAB PETRI ARENA",
    "bg": (6, 11, 17),
    "bg2": (9, 16, 25),
    "panel": (12, 20, 31),
    "border": (44, 92, 118),
    "text": (234, 245, 252),
    "muted": (118, 148, 170),
    "accent": (78, 232, 255),
    "accent2": (255, 86, 118),
    "good": (95, 248, 172),
    "warn": (252, 206, 78),
    "bad": (250, 82, 104),
    "gold": (255, 226, 104),
}

_SENTINEL = object()


class Game:
    V2_KEYS = True
    TITLE = "AUTOWAR // CELL"
    CONTROLS = "[←→↑↓/WASD] Маяк/Магазин · [1/2/3] Приказ/Карта · [Space] Феромон · [c] 1x/2x/Пауза · [r] Рестарт · [?]"

    # Scale-invariant logical Petri dish space (100 x 40) -> consistent ~1.5s first contact at EVERY resolution!
    LOG_W = 100.0
    LOG_H = 40.0
    DISH_CX = 50.0
    DISH_CY = 20.0
    DISH_RX = 46.0
    DISH_RY = 18.2
    ROSTER_CAP = 7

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
        self.border_flash_col = 39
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
        self.deltas = {}

        self._rebuild_bg()
        self._reset_run()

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
            self.panel_w = max(36, min(64, int(w * 0.28)))
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        else:
            self.panel_w = 0
            self.stage_w = w
            self.panel_x = w
        self.stage_x = 0
        self.stage_y = 1
        self.stage_h = max(6, h - 2)
        self.vx = self.stage_x + 1
        self.vy = self.stage_y + 1
        self.vw = max(16, self.stage_w - 2)
        self.vh = max(4, self.stage_h - 2)
        self.big_sprites = (self.vw >= 66 and self.vh >= 18)

    def _rebuild_bg(self):
        self._compute_layout()
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]
        muted = th["muted"]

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

        draw_box(self.stage_x, self.stage_y, self.stage_w, self.stage_h, " BIO-LAB MICROSCOPE · 400x MAG · PETRI #A4 ", bg)
        if self.wide:
            draw_box(self.panel_x, self.stage_y, self.panel_w, self.stage_h, " BIO-ANALYTICS & GENOME LAB ", panel)

        # Precompute Circular/Oval Microscope Petri Dish Rim & Optical Agar Grid ONCE here!
        cx = self.vx + (self.vw - 1) * 0.5
        cy = self.vy + (self.vh - 1) * 0.5
        rx = max(6.0, self.vw * 0.475)
        ry = max(2.2, self.vh * 0.475)
        agar_bg = _lerp_rgb(bg, accent, 0.06)
        agar_in = _lerp_rgb(bg, accent, 0.10)
        rim_bg = _lerp_rgb(bg, border, 0.25)
        rim_fg = _lerp_rgb(border, accent, 0.55)
        grid_fg = _lerp_rgb(bg2, border, 0.42)

        for r in range(self.vy, self.vy + self.vh):
            dy = (r - cy) / ry
            dy2 = dy * dy
            for c in range(self.vx, self.vx + self.vw):
                dx = (c - cx) / rx
                d2 = dx * dx + dy2
                if d2 <= 0.94:
                    # Inside illuminated agar medium with subtle microscope reticle
                    bg_m[r][c] = agar_in if d2 <= 0.48 else agar_bg
                    if r == int(round(cy)) and c == int(round(cx)):
                        ch[r][c] = "┼"
                        fg[r][c] = rim_fg
                    elif (r - int(round(cy))) % 4 == 0 and (c - int(round(cx))) % 8 == 0:
                        ch[r][c] = "·"
                        fg[r][c] = grid_fg
                    elif r == int(round(cy)) and (c - int(round(cx))) % 4 == 0:
                        ch[r][c] = "─"
                        fg[r][c] = grid_fg
                    elif c == int(round(cx)) and (r - int(round(cy))) % 2 == 0:
                        ch[r][c] = "│"
                        fg[r][c] = grid_fg
                elif d2 <= 1.015:
                    # Crisp double glass Petri dish ocular rim!
                    bg_m[r][c] = rim_bg
                    adx, ady = abs(dx), abs(dy)
                    if ady > adx * 1.65:
                        ch[r][c] = "═"
                    elif adx > ady * 1.65:
                        ch[r][c] = "║"
                    else:
                        if dx < 0 and dy < 0:
                            ch[r][c] = "╭"
                        elif dx >= 0 and dy < 0:
                            ch[r][c] = "╮"
                        elif dx < 0 and dy >= 0:
                            ch[r][c] = "╰"
                        else:
                            ch[r][c] = "╯"
                    fg[r][c] = rim_fg
                else:
                    # Dark microscope optical stage outside ocular lens
                    bg_m[r][c] = bg
                    if (r + c) % 13 == 0:
                        ch[r][c] = "·"
                        fg[r][c] = _lerp_rgb(bg, muted, 0.22)

        # Degree reticle markings around the ocular lens (0°, 90°, 180°, 270°)
        def stamp_bg_str(rr, cc, txt, col):
            if self.vy <= rr < self.vy + self.vh:
                for i, s_ch in enumerate(txt):
                    if self.vx <= cc + i < self.vx + self.vw:
                        ch[rr][cc + i] = s_ch
                        fg[rr][cc + i] = col

        icx, icy = int(round(cx)), int(round(cy))
        if self.vh >= 12 and self.vw >= 40:
            stamp_bg_str(self.vy, max(self.vx + 1, icx - 1), "0°", accent)
            stamp_bg_str(self.vy + self.vh - 1, max(self.vx + 1, icx - 2), "180°", accent)
            stamp_bg_str(icy, self.vx + 1, "270°", accent)
            stamp_bg_str(icy, self.vx + self.vw - 4, "90°", accent)
            stamp_bg_str(self.vy + self.vh - 1, self.vx + 2, "BLUE COLONY", th["accent"])
            stamp_bg_str(self.vy + self.vh - 1, self.vx + self.vw - 13, "RED PATHOGEN", th["accent2"])

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _add_log(self, msg, kind="text"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _set_delta(self, key, txt, kind="gold"):
        self.deltas[key] = [txt, 1.4, kind]

    def _log_to_screen(self, lx, ly):
        sc = self.vx + int(round((lx / self.LOG_W) * (self.vw - 1)))
        sr = self.vy + int(round((ly / self.LOG_H) * (self.vh - 1)))
        return sr, sc

    def _reset_run(self):
        self.wave = 1
        self.score = 0
        self.wins = 0
        self.speed_mode = 0  # 0=1x, 1=2x, 2=PAUSE
        self.order_idx = 0   # 0=ASSAULT, 1=RALLY, 2=GUARD
        self.phase = "BATTLE"  # BATTLE | SHOP | EXTINCT
        self.phase_t = 0.0
        self.shop_cards = []
        self.shop_sel = 0
        self.last_wave_stats = {}

        self.roster = {
            "phalanx": 2,
            "virus": 1,
            "splitter": 1,
            "sniper": 1,
            "striker": 2,
        }
        self.mitosis_mult = 1.0
        self.hp_mult = 1.0
        self.dmg_mult = 1.0
        self.surge_mult = 1.0
        self.link_rad = 14.0  # logical units (14% of dish width -> solid shield webs!)

        self.total_kills = 0
        self.total_hijacks = 0
        self.total_mitosis = 0
        self.particles = []
        self.deltas = {}
        self.log_lines = []

        self._spawn_wave(1)
        self._add_log("Волна 1: [1]Штурм [2]Сбор [3]Кайт", "accent")
        self._add_log("Маяк (+) стрелками; [Space] Сурдж!", "muted")

    def _make_cell(self, team, kind, x, y, wave_scale=1.0):
        base_hp = {
            "phalanx": 58.0,
            "striker": 34.0,
            "splitter": 36.0,
            "virus": 32.0,
            "sniper": 26.0,
        }[kind]
        mult = self.hp_mult if team == "blue" else wave_scale
        mhp = base_hp * mult
        return {
            "x": float(x),
            "y": float(y),
            "team": team,
            "kind": kind,
            "hp": mhp,
            "max_hp": mhp,
            "cd": random.uniform(0.10, 0.42),
            "energy": random.uniform(0.15, 0.45),
            "hijacked": False,
            "flash_t": 0.0,
        }

    def _clamp_in_dish(self, x, y):
        dx = (x - self.DISH_CX) / (self.DISH_RX - 2.5)
        dy = (y - self.DISH_CY) / (self.DISH_RY - 1.5)
        d = math.hypot(dx, dy)
        if d > 1.0:
            x = self.DISH_CX + (dx / d) * (self.DISH_RX - 2.5)
            y = self.DISH_CY + (dy / d) * (self.DISH_RY - 1.5)
        return x, y

    def _spawn_wave(self, wave_num):
        self.wave = wave_num
        self.phase = "BATTLE"
        self.phase_t = 0.0
        self.cells = []
        self.bolts = []
        self.links = []
        self.surge_charge = 0.65  # Consistent starting surge charge every wave!
        self.surge_t = 0.0
        self.surge_ring_r = 0.0
        self.surge_origin = (50.0, 20.0)
        self.rally_x = 50.0
        self.rally_y = 20.0
        self.wave_hijacks = 0
        self.wave_mitosis = 0
        self.wave_kills = 0

        # Spawn Blue colony on left inner dish (x=22..36 -> ~1.5s contact time!)
        blue_units = []
        for k, cnt in self.roster.items():
            blue_units.extend([k] * cnt)
        n_b = max(1, len(blue_units))
        for idx, kind in enumerate(blue_units):
            bx = 22.0 if kind == "sniper" else (34.0 if kind == "phalanx" else random.uniform(25.0, 33.0))
            by = 9.0 + ((idx + 0.5) / n_b) * 22.0 + random.uniform(-1.0, 1.0)
            bx, by = self._clamp_in_dish(bx, by)
            self.cells.append(self._make_cell("blue", kind, bx, by))

        # Spawn Red pathogen swarm on right inner dish (x=64..78)
        red_units = ["striker"] * (2 + wave_num)
        red_units += ["phalanx"] * (1 + wave_num // 2)
        red_units += ["sniper"] * (1 + wave_num // 2)
        if wave_num >= 2:
            red_units += ["splitter"] * (1 + (wave_num - 1) // 2)
        if wave_num >= 3:
            red_units += ["virus"] * min(3, (wave_num - 1) // 2)
        wave_scale = 0.88 + wave_num * 0.14
        n_r = max(1, len(red_units))
        for idx, kind in enumerate(red_units):
            rx = 78.0 if kind == "sniper" else (66.0 if kind == "phalanx" else random.uniform(67.0, 75.0))
            ry = 9.0 + ((idx + 0.5) / n_r) * 22.0 + random.uniform(-1.0, 1.0)
            rx, ry = self._clamp_in_dish(rx, ry)
            self.cells.append(self._make_cell("red", kind, rx, ry, wave_scale=wave_scale))

    def _enter_shop(self, survivors, bonus):
        self.phase = "SHOP"
        self.phase_t = 0.0
        self.last_wave_stats = {
            "wave": self.wave,
            "survivors": survivors,
            "kills": self.wave_kills,
            "hijacks": self.wave_hijacks,
            "mitosis": self.wave_mitosis,
            "bonus": bonus,
        }
        # NEVER offer a maxed-out (7/7) unit card! Replace with Apex Mutations!
        pool = [c for c in UNIT_CARDS if self.roster.get(c["id"], 0) < self.ROSTER_CAP]
        pool.extend(APEX_CARDS)
        self.shop_cards = random.sample(pool, min(3, len(pool)))
        self.shop_sel = 0
        self._add_log(f"ВОЛНА {self.wave} ПРОЙДЕНА! +{bonus} очк. Выберите [1/2/3]!", "good")

    def _apply_card(self, card):
        cid = card["id"]
        if cid in self.roster:
            before = self.roster[cid]
            self.roster[cid] = min(self.ROSTER_CAP, before + 2)
            gained = self.roster[cid] - before
            if gained <= 0:
                # Overflow protection: convert to bonus HP + DMG mutation!
                self.hp_mult = min(3.0, self.hp_mult + 0.20)
                self.dmg_mult = min(3.0, self.dmg_mult + 0.15)
                self._add_log(f"КАП {cid}: конвертировано в +20% HP & +15% DMG!", "gold")
            else:
                self._add_log(f"Сращивание: +{gained} {cid.upper()} ({self.roster[cid]}/{self.ROSTER_CAP})", "accent")
        elif cid == "mitosis_up":
            self.mitosis_mult = min(3.0, self.mitosis_mult + 0.45)
            self._add_log(f"Мутация MITOSIS++ (x{self.mitosis_mult:.2f})", "good")
        elif cid == "shield_up":
            self.link_rad = min(26.0, self.link_rad + 4.0)
            self.hp_mult = min(3.0, self.hp_mult + 0.25)
            self._add_log(f"Мутация ARMOR LINK+ (HP x{self.hp_mult:.2f}, r={self.link_rad:.0f})", "accent")
        elif cid == "dmg_up":
            self.dmg_mult = min(3.0, self.dmg_mult + 0.25)
            self._add_log(f"Мутация TOXIN ENZYME (DMG x{self.dmg_mult:.2f})", "warn")
        elif cid == "surge_up":
            self.surge_mult = min(2.8, self.surge_mult + 0.50)
            self._add_log(f"Мутация HYPER SURGE (заряд x{self.surge_mult:.1f})", "gold")
        self.border_flash = 0.22
        self.border_flash_col = 51
        self.sfx.play("boost")
        self._spawn_wave(self.wave + 1)

    def _trigger_surge(self):
        if self.surge_charge < 0.99:
            self.sfx.play("deflect")
            self._add_log(f"Феромон заряжен на {int(self.surge_charge * 100)}% (нужно 100%).", "muted")
            return
        self.surge_charge = 0.0
        self.surge_t = 2.6
        self.surge_ring_r = 2.0
        self.surge_origin = (self.rally_x, self.rally_y)
        self.border_flash = 0.24
        self.border_flash_col = 226
        self._sparks(self.rally_x, self.rally_y, 16, (255, 245, 130), (75, 235, 255))
        healed = 0
        for c in self.cells:
            if self._effective_team(c) == "blue":
                c["hp"] = min(c["max_hp"], c["hp"] + c["max_hp"] * 0.18)
                c["energy"] = min(1.0, c["energy"] + 0.40)
                healed += 1
        self.sfx.play("boost")
        self._set_delta("surge", "SURGE!", "gold")
        self._add_log(f"ВСПЫШКА ФЕРОМОНА! Усилено клеток: {healed}.", "gold")

    def _sparks(self, lx, ly, count, rgb0, rgb1=(45, 95, 220)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.42)
            self.particles.append([
                float(lx) + random.uniform(-1.0, 1.0),
                float(ly) + random.uniform(-0.6, 0.6),
                random.uniform(-20.0, 20.0),
                random.uniform(-10.0, 10.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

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
            self._reset_run()
            self.sfx.play("select")
            return

        if self.phase == "EXTINCT":
            if action in ("space", "enter"):
                self._reset_run()
                self.sfx.play("select")
            return

        if self.phase == "SHOP":
            if action in ("1", "2", "3"):
                idx = int(action) - 1
                if idx < len(self.shop_cards):
                    self.shop_sel = idx
                    self._apply_card(self.shop_cards[idx])
                return
            if action in ("left", "up", "jump"):
                self.shop_sel = (self.shop_sel - 1) % max(1, len(self.shop_cards))
                self.sfx.play("select")
            elif action in ("right", "down"):
                self.shop_sel = (self.shop_sel + 1) % max(1, len(self.shop_cards))
                self.sfx.play("select")
            elif action in ("space", "enter", "action"):
                if self.shop_cards:
                    self._apply_card(self.shop_cards[self.shop_sel])
            elif action == "slow":
                self.speed_mode = (self.speed_mode + 1) % 3
                self.sfx.play("select")
            return

        # BATTLE controls
        if action in ("1", "2", "3"):
            self.order_idx = int(action) - 1
            oname, _, odesc = ORDERS[self.order_idx]
            self.sfx.play("select")
            self._add_log(f"ПРИКАЗ [{action}] {oname}: {odesc}", "accent")
        elif action == "left":
            self.rally_x, self.rally_y = self._clamp_in_dish(self.rally_x - 6.0, self.rally_y)
            self.sfx.play("select")
        elif action == "right":
            self.rally_x, self.rally_y = self._clamp_in_dish(self.rally_x + 6.0, self.rally_y)
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.rally_x, self.rally_y = self._clamp_in_dish(self.rally_x, self.rally_y - 3.2)
            self.sfx.play("select")
        elif action == "down":
            self.rally_x, self.rally_y = self._clamp_in_dish(self.rally_x, self.rally_y + 3.2)
            self.sfx.play("select")
        elif action in ("space", "enter", "action"):
            self._trigger_surge()
        elif action == "slow":
            self.speed_mode = (self.speed_mode + 1) % 3
            s_lbl = ("1x", "2x", "ПАУЗА")[self.speed_mode]
            self.sfx.play("select")
            self._add_log(f"Скорость симуляции: {s_lbl}", "muted")

    def _effective_team(self, c):
        if c["hijacked"]:
            return "red" if c["team"] == "blue" else "blue"
        return c["team"]

    def _apply_damage(self, target, dmg):
        t_eff = self._effective_team(target)
        cluster = [target]
        has_phalanx = (target["kind"] == "phalanx")
        lr = self.link_rad
        for ally in self.cells:
            if ally is target or ally["hp"] <= 0:
                continue
            if self._effective_team(ally) == t_eff:
                d = math.hypot(ally["x"] - target["x"], (ally["y"] - target["y"]) * 1.4)
                if d <= lr and (ally["kind"] == "phalanx" or target["kind"] == "phalanx"):
                    cluster.append(ally)
                    if ally["kind"] == "phalanx":
                        has_phalanx = True
        if has_phalanx and len(cluster) > 1:
            share = (dmg * 0.75) / len(cluster)
            for member in cluster:
                member["hp"] -= share
                member["flash_t"] = 0.12
        else:
            target["hp"] -= dmg
            target["flash_t"] = 0.12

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

        if self.show_help or self.phase != "BATTLE" or self.speed_mode == 2:
            return
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        sim_dt = dt * (2.0 if self.speed_mode == 1 else 1.0)
        self.phase_t += sim_dt
        self.surge_charge = min(1.0, self.surge_charge + sim_dt * 0.21 * self.surge_mult)
        if self.surge_t > 0.0:
            self.surge_t = max(0.0, self.surge_t - sim_dt)
            self.surge_ring_r += sim_dt * 34.0

        self.particles = [
            [p[0] + p[2] * sim_dt, p[1] + p[3] * sim_dt, p[2], p[3], p[4], p[5] - sim_dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - sim_dt > 0.0
        ]

        # Build live Phalanx shield bridges (logical space!)
        self.links = []
        lr = self.link_rad
        for i, a in enumerate(self.cells):
            if a["kind"] != "phalanx" or a["hp"] <= 0:
                continue
            a_eff = self._effective_team(a)
            for j in range(len(self.cells)):
                if i == j:
                    continue
                b = self.cells[j]
                if b["hp"] <= 0 or self._effective_team(b) != a_eff:
                    continue
                d = math.hypot(a["x"] - b["x"], (a["y"] - b["y"]) * 1.4)
                if d <= lr:
                    self.links.append((a["x"], a["y"], b["x"], b["y"], a_eff))
                    if len(self.links) >= 24:
                        break

        new_clones = []
        max_team_cells = 22
        blue_cnt = sum(1 for c in self.cells if self._effective_team(c) == "blue")
        red_cnt = sum(1 for c in self.cells if self._effective_team(c) == "red")

        for c in self.cells:
            if c["hp"] <= 0:
                continue
            c["flash_t"] = max(0.0, c["flash_t"] - sim_dt)
            c["cd"] = max(0.0, c["cd"] - sim_dt)
            eff = self._effective_team(c)
            boosted = (eff == "blue" and self.surge_t > 0.0)
            spd_m = 1.50 if boosted else 1.0

            # Nearest enemy (Virus prioritizes non-hijacked!)
            target = None
            best_d = 9999.0
            for o in self.cells:
                if o["hp"] <= 0 or self._effective_team(o) == eff:
                    continue
                d = math.hypot(o["x"] - c["x"], (o["y"] - c["y"]) * 1.4)
                if c["kind"] == "virus" and not o["hijacked"] and o["kind"] != "phalanx":
                    d -= 7.0
                if d < best_d:
                    best_d = d
                    target = o

            # Soft colony separation in logical space
            sep_x, sep_y = 0.0, 0.0
            for o in self.cells:
                if o is c or o["hp"] <= 0:
                    continue
                dx = c["x"] - o["x"]
                dy = c["y"] - o["y"]
                d2 = dx * dx + dy * dy * 2.2
                if 0.01 < d2 < 14.0:
                    inv = 1.0 / math.sqrt(d2)
                    sep_x += dx * inv * 6.5
                    sep_y += dy * inv * 3.8

            # Splitter Mitosis rule
            if c["kind"] == "splitter":
                rate = (0.30 * self.mitosis_mult if eff == "blue" else 0.21) * (1.55 if boosted else 1.0)
                c["energy"] += sim_dt * rate
                cur_team_n = blue_cnt if eff == "blue" else red_cnt
                if c["energy"] >= 1.0 and cur_team_n + len(new_clones) < max_team_cells:
                    c["energy"] = 0.0
                    cx_n, cy_n = self._clamp_in_dish(c["x"] + random.uniform(-2.5, 2.5), c["y"] + random.uniform(-1.5, 1.5))
                    clone = self._make_cell(c["team"], "striker", cx_n, cy_n)
                    clone["hijacked"] = c["hijacked"]
                    clone["hp"] = c["max_hp"] * 0.72
                    clone["max_hp"] = clone["hp"]
                    new_clones.append(clone)
                    if eff == "blue":
                        self.wave_mitosis += 1
                        self.total_mitosis += 1
                        self.sfx.play("coin")
                        self._add_log(f"МИТОЗ! Сплиттер создал нового бойца ({blue_cnt + 1})!", "good")
                    self._sparks(c["x"], c["y"], 7, (110, 255, 180), (45, 200, 235))

            if target is not None:
                dx = target["x"] - c["x"]
                dy = target["y"] - c["y"]
                dist = math.hypot(dx, dy * 1.4) + 0.001
                nx, ny = dx / dist, (dy * 1.4) / dist

                if c["kind"] == "sniper":
                    if dist < 14.0:
                        vx = -nx * 14.0 * spd_m + sep_x
                        vy = -ny * 7.5 * spd_m + sep_y
                    elif dist > 26.0:
                        vx = nx * 10.5 * spd_m + sep_x
                        vy = ny * 5.8 * spd_m + sep_y
                    else:
                        vx = sep_x * 0.6
                        vy = sep_y * 0.6
                    # FIXED Sniper range: fires at dist <= 36.0; bolt speed=54, ttl=0.95 -> range 51.3 > 36.0!
                    if c["cd"] <= 0.0 and dist <= 36.0:
                        c["cd"] = 0.72 if boosted else 1.02
                        b_spd = 54.0
                        eu = math.hypot(dx, dy) + 0.001
                        ux, uy = dx / eu, dy / eu
                        b_col = (255, 236, 118) if eff == "blue" else (255, 110, 120)
                        dmg_b = (13.5 * self.dmg_mult) if eff == "blue" else 10.5
                        self.bolts.append([c["x"], c["y"], ux * b_spd, uy * b_spd, eff, dmg_b, 0.95, b_col])
                        if eff == "blue":
                            self.sfx.play("laser")
                else:
                    base_spd = {"phalanx": 9.8, "striker": 15.2, "virus": 16.6, "splitter": 10.4}[c["kind"]]
                    vx = nx * base_spd * spd_m + sep_x
                    vy = ny * (base_spd * 0.56) * spd_m + sep_y

                    # Responsive Tactical Orders for Blue colony!
                    if eff == "blue" and not c["hijacked"]:
                        rx = self.rally_x - c["x"]
                        ry = self.rally_y - c["y"]
                        rd = math.hypot(rx, ry * 1.4) + 0.1
                        if self.order_idx == 1:  # RALLY: strong cohesive pull to beacon (+)
                            if rd > 2.5:
                                vx = (rx / rd) * 16.5 * spd_m + nx * 4.0 + sep_x
                                vy = (ry / rd) * 9.0 * spd_m + ny * 2.0 + sep_y
                        elif self.order_idx == 2:  # GUARD/KITE: Phalanx holds beacon, Splitter backs off
                            if c["kind"] == "phalanx" and rd > 4.0:
                                vx += (rx / rd) * 9.5
                                vy += (ry / rd) * 5.2
                            elif c["kind"] == "splitter" and dist < 16.0:
                                vx = -nx * 10.0 + sep_x
                                vy = -ny * 5.5 + sep_y
                        else:  # ASSAULT: gentle guidance toward beacon when far
                            if dist > 10.0 and rd > 5.0:
                                vx += (rx / rd) * 4.5
                                vy += (ry / rd) * 2.5

                    if dist <= 3.8 and c["cd"] <= 0.0:
                        c["cd"] = 0.40 if boosted else 0.58
                        if c["kind"] == "virus" and not target["hijacked"] and target["kind"] != "phalanx":
                            target["hijacked"] = True
                            target["hp"] = max(target["hp"], target["max_hp"] * 0.68)
                            if eff == "blue":
                                self.wave_hijacks += 1
                                self.total_hijacks += 1
                                self.sfx.play("slash")
                                self._add_log(f"ПЕРЕХВАТ! Вирус обратил врага [{target['kind']}]!", "gold")
                            self._sparks(target["x"], target["y"], 10, (235, 135, 255), (125, 45, 235))
                            self.border_flash = 0.16
                            self.border_flash_col = 171
                        else:
                            dmg = {"phalanx": 11.5, "striker": 13.0, "virus": 10.0, "splitter": 8.5}[c["kind"]]
                            if eff == "blue":
                                dmg *= self.dmg_mult * (1.30 if boosted else 1.0)
                            self._apply_damage(target, dmg)
                            self._sparks(target["x"], target["y"], 4, (130, 240, 255) if eff == "blue" else (255, 105, 120))

                c["x"], c["y"] = self._clamp_in_dish(c["x"] + vx * sim_dt, c["y"] + vy * sim_dt)

        self.cells.extend(new_clones)

        # Update Sniper Bio-Bolts
        kept_bolts = []
        for b in self.bolts:
            b[0] += b[2] * sim_dt
            b[1] += b[3] * sim_dt
            b[6] -= sim_dt
            if b[6] <= 0.0 or b[0] < 2.0 or b[0] > 98.0 or b[1] < 1.0 or b[1] > 39.0:
                continue
            hit = False
            for o in self.cells:
                if o["hp"] <= 0 or self._effective_team(o) == b[4]:
                    continue
                if abs(o["x"] - b[0]) <= 2.6 and abs(o["y"] - b[1]) <= 1.8:
                    self._apply_damage(o, b[5])
                    self._sparks(o["x"], o["y"], 5, b[7], (255, 85, 95))
                    hit = True
                    break
            if not hit:
                kept_bolts.append(b)
        self.bolts = kept_bolts

        # Remove dead cells
        alive = []
        for c in self.cells:
            if c["hp"] <= 0:
                eff = self._effective_team(c)
                self._sparks(c["x"], c["y"], 8, (255, 180, 120) if eff == "red" else (115, 225, 255), (190, 35, 75))
                if eff == "red":
                    self.score += 25
                    self.wave_kills += 1
                    self.total_kills += 1
                    self.best = max(self.best, int(self.score))
            else:
                alive.append(c)
        self.cells = alive

        # Check Wave Clear / Colony Extinction
        eff_blue = sum(1 for c in self.cells if self._effective_team(c) == "blue")
        eff_red = sum(1 for c in self.cells if self._effective_team(c) == "red")
        if eff_red == 0 and eff_blue > 0:
            self.wins += 1
            bonus = 150 * self.wave + eff_blue * 20
            self.score += bonus
            self.best = max(self.best, int(self.score))
            self._set_delta("score", f"+{bonus}", "good")
            self.sfx.play("win")
            self.border_flash = 0.28
            self.border_flash_col = 82
            self._sparks(50.0, 20.0, 20, (125, 255, 195), (75, 200, 255))
            self._enter_shop(eff_blue, bonus)
        elif eff_blue == 0:
            self.phase = "EXTINCT"
            self.best = max(self.best, int(self.score))
            self.hitstop_t = 0.050
            self.shake_t = 0.26
            self.shake_mag = 1.3
            self.border_flash = 0.32
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._add_log(f"КОЛОНИЯ ПОГИБЛА на Волне {self.wave}! ([r] Рестарт)", "bad")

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
        vx, vy, vw, vh = self.vx, self.vy, self.vw, self.vh

        # 1. Expanding Pheromone Surge Wave Ring
        if self.surge_t > 0.0:
            ox, oy = self.surge_origin
            scol = _lerp_rgb(th["gold"], th["accent"], 1.0 - min(1.0, self.surge_t / 2.6))
            for i in range(40):
                ang = (2.0 * math.pi * i) / 40.0
                lx = ox + math.cos(ang) * self.surge_ring_r
                ly = oy + math.sin(ang) * self.surge_ring_r * 0.55
                sr, sc = self._log_to_screen(lx, ly)
                if vy <= sr < vy + vh and vx <= sc < vx + vw:
                    put(sr, sc, "○" if i % 2 == 0 else "·", scol)

        # 2. Full Multi-Step Phalanx Linked-Shield Energy Beams!
        for x1, y1, x2, y2, eff in self.links:
            r1, c1 = self._log_to_screen(x1, y1)
            r2, c2 = self._log_to_screen(x2, y2)
            lcol = (72, 218, 255) if eff == "blue" else (255, 96, 118)
            steps = max(2, min(14, max(abs(c2 - c1), abs(r2 - r1))))
            for si in range(1, steps):
                t_f = si / float(steps)
                rr = int(round(r1 + (r2 - r1) * t_f)) + sh_y
                cc = int(round(c1 + (c2 - c1) * t_f)) + sh_x
                if vy <= rr < vy + vh and vx <= cc < vx + vw:
                    ch_l = "┈" if abs(c2 - c1) >= abs(r2 - r1) * 2 else ("┆" if abs(r2 - r1) > abs(c2 - c1) else "·")
                    put(rr, cc, ch_l, lcol)

        # 3. Pulsing Pheromone Rally Beacon ( + )
        if self.phase == "BATTLE":
            br_s, bc_s = self._log_to_screen(self.rally_x, self.rally_y)
            b_col = th["gold"] if (self.surge_charge >= 0.99 and pulse > 0.35) else th["accent"]
            if self.big_sprites:
                put_str(br_s, bc_s - 2, "( + )", b_col, max_c=vx + vw)
                ord_lbl = ORDERS[self.order_idx][0]
                if br_s + 1 < vy + vh:
                    put_str(br_s + 1, bc_s - len(ord_lbl) // 2, ord_lbl, th["muted"], max_c=vx + vw)
            else:
                put(br_s, bc_s, "+", b_col)

        # 4. Sniper Bio-Bolts with crisp trails
        for b in self.bolts:
            sr, sc = self._log_to_screen(b[0], b[1])
            sr += sh_y
            sc += sh_x
            if vy <= sr < vy + vh and vx <= sc < vx + vw:
                ch_b = "━" if abs(b[2]) > abs(b[3]) else "┃"
                put(sr, sc, ch_b, b[7])
                # Trail tail cell
                tr, tc = self._log_to_screen(b[0] - b[2] * 0.03, b[1] - b[3] * 0.03)
                if vy <= tr < vy + vh and vx <= tc < vx + vw and (tr, tc) != (sr, sc):
                    put(tr, tc, "·", _lerp_rgb(b[7], th["muted"], 0.5))

        # 5. Distinct Multi-Char Colony Shapes with Color-Coded Membranes & HP Readability!
        blue_bg = (14, 34, 52)
        red_bg = (48, 16, 26)
        hijack_bg = (44, 16, 56)

        for c in self.cells:
            sr, sc = self._log_to_screen(c["x"], c["y"])
            sr += sh_y
            sc += sh_x
            if not (vy <= sr < vy + vh and vx <= sc < vx + vw):
                continue
            eff = self._effective_team(c)
            hp_frac = max(0.0, min(1.0, c["hp"] / max(1.0, c["max_hp"])))
            kind = c["kind"]

            if c["flash_t"] > 0.0:
                core_fg = (255, 255, 255)
                mem_fg = (255, 240, 170)
                cell_bg = (74, 62, 34)
            elif c["hijacked"]:
                core_fg = (242, 140, 255) if pulse > 0.4 else (196, 86, 255)
                mem_fg = (255, 118, 246)
                cell_bg = hijack_bg
            elif eff == "blue":
                core_fg = {
                    "phalanx": (98, 238, 255),
                    "virus": (205, 132, 255),
                    "splitter": (106, 255, 188),
                    "sniper": (255, 236, 118),
                    "striker": (96, 198, 255),
                }[kind]
                mem_fg = core_fg if hp_frac > 0.5 else th["warn"]
                cell_bg = blue_bg
            else:
                core_fg = {
                    "phalanx": (255, 126, 98),
                    "virus": (255, 86, 196),
                    "splitter": (255, 174, 96),
                    "sniper": (255, 212, 115),
                    "striker": (255, 82, 102),
                }[kind]
                mem_fg = core_fg if hp_frac > 0.5 else (168, 62, 72)
                cell_bg = red_bg

            if self.big_sprites:
                # Distinct 3-char silhouettes per archetype!
                if kind == "phalanx":
                    l_ch, mid, r_ch = "[", "◆", "]"
                elif kind == "virus":
                    l_ch, mid, r_ch = "‹", "¤", "›"
                elif kind == "splitter":
                    # Mitosis charge visually fills the nucleus: ○ -> ◎ -> ◉!
                    en = c["energy"]
                    mid = "◉" if en >= 0.72 else ("◎" if en >= 0.35 else "○")
                    l_ch, r_ch = "(", ")"
                elif kind == "sniper":
                    if eff == "blue":
                        l_ch, mid, r_ch = "═", "▸", " "
                    else:
                        l_ch, mid, r_ch = " ", "◂", "═"
                else:
                    l_ch, mid, r_ch = "‹" if eff == "blue" else " ", "●", "›" if eff == "red" else " "

                if c["hijacked"]:
                    l_ch, r_ch = "«", "»"

                if vx <= sc - 1 < vx + vw and l_ch != " ":
                    put(sr, sc - 1, l_ch, mem_fg, cell_bg)
                put(sr, sc, mid, core_fg, cell_bg)
                if vx <= sc + 1 < vx + vw and r_ch != " ":
                    put(sr, sc + 1, r_ch, mem_fg, cell_bg)

                # Compact 3-pip HP bar right above damaged cells (when tall dish)
                if hp_frac < 0.72 and sr - 1 >= vy and vx <= sc - 1 and sc + 1 < vx + vw:
                    pips = max(1, int(round(hp_frac * 3)))
                    hp_col = th["good"] if hp_frac > 0.45 else th["bad"]
                    put_str(sr - 1, sc - 1, ("▪" * pips) + ("·" * (3 - pips)), hp_col)
            else:
                g_ch = {"phalanx": "◆", "virus": "¤", "splitter": "◎", "sniper": ("▸" if eff == "blue" else "◂"), "striker": "●"}[kind]
                put(sr, sc, g_ch, core_fg, cell_bg)

        # 6. Sparks
        for px, py, _, _, ch_p, ttl, mttl, rgb0, rgb1 in self.particles:
            sr, sc = self._log_to_screen(px, py)
            if vy <= sr < vy + vh and vx <= sc < vx + vw:
                put(sr, sc, ch_p, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # === COMPUTE BIOMASS TUG-OF-WAR ===
        b_cnt = 0
        r_cnt = 0
        b_hp = 0.0
        r_hp = 0.0
        for c in self.cells:
            if self._effective_team(c) == "blue":
                b_cnt += 1
                b_hp += max(0.0, c["hp"])
            else:
                r_cnt += 1
                r_hp += max(0.0, c["hp"])
        tot_hp = max(1.0, b_hp + r_hp)
        b_pct = int(round((b_hp / tot_hp) * 100.0))
        r_pct = 100 - b_pct

        # === RIGHT BIO-LAB ANALYTICS & GENOME PANEL (when wide) ===
        if self.wide:
            px0 = self.panel_x + 2
            pw_in = self.panel_w - 4
            p_max = self.panel_x + self.panel_w - 1
            p_end = h - 2
            ry = self.stage_y + 1

            # 1. Live Biomass Tug-of-War Bar with Exact % & HP!
            put_str(ry, px0, f"BIOMASS TUG-OF-WAR (WAVE {self.wave})", th["accent"], max_c=p_max)
            ry += 1
            put_str(ry, px0, f"BLU {b_pct:3d}% ({b_cnt:02d})   vs   ({r_cnt:02d}) {r_pct:3d}% RED", th["text"], max_c=p_max)
            ry += 1
            tw = max(10, pw_in)
            bf = max(0, min(tw, int(round((b_hp / tot_hp) * tw))))
            for ci in range(tw):
                if ci < bf:
                    put(ry, px0 + ci, "█", th["accent"], (12, 34, 52))
                else:
                    put(ry, px0 + ci, "▒", th["accent2"], (48, 16, 26))
            ry += 1
            put_str(ry, px0, f"HP: {int(b_hp):4d} BLU  │  {int(r_hp):4d} RED", th["muted"], max_c=p_max)
            ry += 1

            # 2. Tactical Orders & Pheromone Surge
            put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry += 1
            spd_lbl = ("1x", "2x FAST", "PAUSED")[self.speed_mode]
            put_str(ry, px0, f"ORDERS [1/2/3]   SPEED [c]: {spd_lbl}", th["gold"], max_c=p_max)
            ry += 1
            for oi, (oname, okey, odesc) in enumerate(ORDERS):
                if ry >= p_end:
                    break
                sel = (oi == self.order_idx)
                bg_o = _lerp_rgb(th["panel"], th["accent"], 0.16) if sel else None
                put_str(ry, px0, f"{'▸' if sel else ' '}[{okey}] {oname:<8s} {odesc}"[:pw_in], th["accent"] if sel else th["muted"], bg_o, max_c=p_max)
                ry += 1
            if ry < p_end:
                sb_w = max(8, min(14, pw_in - 20))
                sf = int(round(self.surge_charge * sb_w))
                s_ready = "READY [Space]!" if self.surge_charge >= 0.99 else f"{int(self.surge_charge * 100):2d}%"
                put_str(ry, px0, f"SURGE {'█'*sf}{'░'*(sb_w-sf)} {s_ready}", th["gold"] if self.surge_charge >= 0.99 else th["accent"], max_c=p_max)
                ry += 1

            # 3. Genome Roster (with 7/7 Caps!) & Active Mutations
            if ry + 5 < p_end:
                put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
                ry += 1
                put_str(ry, px0, "COLONY GENOME (CAP 7/7):", th["accent"], max_c=p_max)
                ry += 1
                roster_rows = (
                    (f"[◆] Phalanx  {self.roster['phalanx']}/{self.ROSTER_CAP}  (Щит r={self.link_rad:.0f})", (98, 238, 255)),
                    (f"‹¤› Virus    {self.roster['virus']}/{self.ROSTER_CAP}  (Перехват:{self.total_hijacks})", (205, 132, 255)),
                    (f"(◎) Splitter {self.roster['splitter']}/{self.ROSTER_CAP}  (Митоз:{self.total_mitosis})", (106, 255, 188)),
                    (f"═▸  Sniper   {self.roster['sniper']}/{self.ROSTER_CAP}  (DMG x{self.dmg_mult:.2f})", (255, 236, 118)),
                    (f"‹●› Striker  {self.roster['striker']}/{self.ROSTER_CAP}  (HP  x{self.hp_mult:.2f})", (96, 198, 255)),
                )
                for txt_r, col_r in roster_rows:
                    if ry >= p_end - 3:
                        break
                    put_str(ry, px0, txt_r[:pw_in], col_r, max_c=p_max)
                    ry += 1

            # 4. Persistent Bio-Log (7-8 color-coded lines)
            if ry + 2 < p_end:
                put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
                ry += 1
                put_str(ry, px0, "BIO-COMBAT LOG:", th["gold"], max_c=p_max)
                ry += 1
                rem_l = max(1, p_end - ry)
                for msg, kind in self.log_lines[-min(8, rem_l):]:
                    if ry >= p_end:
                        break
                    put_str(ry, px0, f"▸ {msg}"[:pw_in], th.get(kind, th["text"]), max_c=p_max)
                    ry += 1

        # === GENOME SHOP OVERLAY (inside Petri Stage — supports [1] [2] [3] + Arrows + Space/Enter!) ===
        if self.phase == "SHOP" and self.shop_cards:
            st = self.last_wave_stats
            box_w = min(self.stage_w - 4, 82)
            box_h = min(self.stage_h - 2, 16)
            x0 = self.stage_x + max(2, (self.stage_w - box_w) // 2)
            y0 = self.stage_y + max(1, (self.stage_h - box_h) // 2)
            p_bg = th["panel"]
            for rr in range(y0, y0 + box_h):
                for cc in range(x0, x0 + box_w):
                    put(rr, cc, " ", th["text"], p_bg)
            put(y0, x0, "╔", th["good"], p_bg)
            put(y0, x0 + box_w - 1, "╗", th["good"], p_bg)
            put(y0 + box_h - 1, x0, "╚", th["good"], p_bg)
            put(y0 + box_h - 1, x0 + box_w - 1, "╝", th["good"], p_bg)
            for cc in range(x0 + 1, x0 + box_w - 1):
                put(y0, cc, "═", th["good"], p_bg)
                put(y0 + box_h - 1, cc, "═", th["good"], p_bg)
            for rr in range(y0 + 1, y0 + box_h - 1):
                put(rr, x0, "║", th["good"], p_bg)
                put(rr, x0 + box_w - 1, "║", th["good"], p_bg)

            hdr = f" WAVE {st.get('wave', self.wave)} CLEARED! SPLICE GENOME FOR WAVE {self.wave + 1} "[: box_w - 2]
            put_str(y0, x0 + (box_w - len(hdr)) // 2, hdr, th["gold"], p_bg)
            stat_s = f"Выжило: {st.get('survivors', 0)} · Убито: {st.get('kills', 0)} · Перехват: {st.get('hijacks', 0)} · Митоз: {st.get('mitosis', 0)} · +{st.get('bonus', 0)} PTS"
            put_str(y0 + 2, x0 + max(2, (box_w - len(stat_s)) // 2), stat_s[: box_w - 4], th["good"], p_bg)

            n_c = len(self.shop_cards)
            gap = 2
            cw_card = max(16, (box_w - 6 - gap * (n_c - 1)) // n_c)
            cx_start = x0 + (box_w - (cw_card * n_c + gap * (n_c - 1))) // 2
            cy_card = y0 + 4

            for ci, card in enumerate(self.shop_cards):
                sel = (ci == self.shop_sel)
                cx0 = cx_start + ci * (cw_card + gap)
                c_fg = card["rgb"] if sel else th["muted"]
                c_bg = _lerp_rgb(p_bg, card["rgb"], 0.16) if sel else th["bg2"]
                top_b = ("╔" if sel else "╭") + (("═" if sel else "─") * (cw_card - 2)) + ("╗" if sel else "╮")
                bot_b = ("╚" if sel else "╰") + (("═" if sel else "─") * (cw_card - 2)) + ("╝" if sel else "╯")
                vt = "║" if sel else "│"
                t1 = f"[{ci + 1}] {card['glyph']} {card['title']}"[: cw_card - 2]
                t2 = card["rule"][: cw_card - 2]
                if card["id"] in self.roster:
                    t3 = f"Сейчас: {self.roster[card['id']]}/{self.ROSTER_CAP}"[: cw_card - 2]
                else:
                    t3 = "APEX МУТАЦИЯ"[: cw_card - 2]
                put_str(cy_card, cx0, top_b, c_fg, c_bg)
                put_str(cy_card + 1, cx0, vt + t1.center(cw_card - 2) + vt, th["text"] if sel else c_fg, c_bg)
                put_str(cy_card + 2, cx0, vt + t2.center(cw_card - 2) + vt, c_fg, c_bg)
                if box_h >= 12:
                    put_str(cy_card + 3, cx0, vt + t3.center(cw_card - 2) + vt, th["gold"] if sel else th["muted"], c_bg)
                    put_str(cy_card + 4, cx0, bot_b, c_fg, c_bg)
                else:
                    put_str(cy_card + 3, cx0, bot_b, c_fg, c_bg)

            foot = "[1 / 2 / 3] Мгновенный выбор   или   [←/→] + [Space/Enter]"
            put_str(y0 + box_h - 2, x0 + max(2, (box_w - len(foot)) // 2), foot[: box_w - 4], th["accent"], p_bg)

        # === EXTINCTION SUMMARY OVERLAY ===
        if self.phase == "EXTINCT":
            self._draw_box_overlay(
                chars, fgs, bgs,
                "COLONY EXTINCTION — LAB REPORT",
                [
                    (f"Синяя колония погибла на Волне {self.wave} (побед: {self.wins})!", th["bad"]),
                    ("", th["text"]),
                    (f"Убито врагов: {self.total_kills}   Перехватов: {self.total_hijacks}   Митозов: {self.total_mitosis}", th["accent"]),
                    (f"Итоговый счёт: {int(self.score)}   Рекорд: {self.best}", th["gold"]),
                    ("", th["text"]),
                    ("[Space / Enter / r] — Вырастить новую колонию", th["good"]),
                ],
                border_col=th["bad"],
            )

        # === TOP HUD BAR (Row 0) ===
        spd_tag = ("", " [2x]", " [PAUSE]")[self.speed_mode]
        left_h = f" AUTOWAR // CELL · WAVE {self.wave}{spd_tag} · BLU {b_cnt:02d} vs RED {r_cnt:02d} · ORDER:{ORDERS[self.order_idx][0]}"
        right_h = f"SCR {int(self.score)} · BEST {self.best} · [?] Help "
        put_str(0, 0, left_h[: max(1, w - len(right_h) - 1)], th["accent"], th["bg2"])
        rx_h = max(len(left_h) + 1, w - len(right_h))
        put_str(0, rx_h, right_h[: max(0, w - rx_h)], th["gold"], th["bg2"])

        # === BOTTOM INTEGRATED BIOMASS TUG-OF-WAR & CONTEXT RAIL (Row h - 1, strictly rows == h!) ===
        bar_w = max(10, min(30, w // 4))
        bf_bot = max(0, min(bar_w, int(round((b_hp / tot_hp) * bar_w))))
        left_r = f" BLU {b_pct:2d}% "
        right_r = f" {r_pct:2d}% RED "
        put_str(h - 1, 0, left_r, th["accent"], th["bg2"])
        bx0 = len(left_r)
        for ci in range(bar_w):
            if ci < bf_bot:
                put(h - 1, bx0 + ci, "━", th["accent"], (12, 30, 48))
            else:
                put(h - 1, bx0 + ci, "━", th["accent2"], (44, 14, 24))
        put_str(h - 1, bx0 + bar_w, right_r, th["accent2"], th["bg2"])
        mid_x = bx0 + bar_w + len(right_r) + 1
        hint_r = " [c] Скорость · [r] Рестарт · [?] Кодекс "
        last_msg, last_kind = self.log_lines[-1] if self.log_lines else ("", "muted")
        mid_av = max(0, (w - len(hint_r)) - mid_x)
        if mid_av > 4:
            put_str(h - 1, mid_x, last_msg[:mid_av], th.get(last_kind, th["text"]), th["bg2"])
        put_str(h - 1, max(mid_x, w - len(hint_r)), hint_r[:w], th["muted"], th["bg2"])

        # === [?] BIO-CODEX LEGEND OVERLAY ===
        if self.show_help:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "AUTOWAR // CELL — БИО-КОДЕКС И УПРАВЛЕНИЕ",
                [
                    ("Цель: побеждайте волны красных патогенов и улучшайте геном колонии!", th["accent"]),
                    ("", th["text"]),
                    ("[◆] Phalanx  — танк со щит-лучами (делит и снижает урон союзников на 25%)", (98, 238, 255)),
                    ("‹¤› Virus    — при ударе ПЕРЕХВАТЫВАЕТ врага (« ») на вашу сторону!", (205, 132, 255)),
                    ("(◎) Splitter — копит энергию (○→◎→◉) и делится митозом в новых бойцов!", (106, 255, 188)),
                    ("═▸  Sniper   — кайтит врагов и бьёт дальнобойным биолучом", (255, 236, 118)),
                    ("(+) Маяк     — точка сбора феромона; полоска ▪▪· показывает HP раненых", th["gold"]),
                    ("", th["text"]),
                    ("[←→↑↓/WASD] Двигать маяк (+)    [1] Штурм  [2] Сбор у маяка  [3] Кайт-строй", th["text"]),
                    ("[Space/Enter] Вспышка Феромона (+HP, +скорость, +митоз)  |  [1/2/3] в магазине", th["text"]),
                    ("[c/x] Скорость (1x / 2x / Пауза)   [r] Рестарт   [?] / [Esc] Закрыть", th["muted"]),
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
