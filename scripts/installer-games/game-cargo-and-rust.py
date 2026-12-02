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


_SECTORS = (
    ("BELT-4", "ORE", 75, 195),
    ("NEXUS-7", "MED", 95, 245),
    ("RUST-IX", "FUEL", 65, 185),
    ("HELIX-3", "CELL", 110, 280),
    ("DRIFT-0", "ORE", 80, 215),
    ("VEGA-2", "MED", 90, 255),
)

_GOODS = ("ORE", "MED", "FUEL", "CELL")
_GOOD_SHORT = {"ORE": "ORE", "MED": "MED", "FUEL": "FUL", "CELL": "CEL"}

_DEFAULT_THEME = {
    "key": "freighter",
    "name": "DERELICT FREIGHTER",
    "bg": (8, 10, 16),
    "bg2": (13, 16, 25),
    "panel": (16, 20, 30),
    "border": (92, 78, 64),
    "text": (238, 240, 244),
    "muted": (132, 140, 156),
    "accent": (244, 162, 68),
    "accent2": (86, 224, 248),
    "good": (98, 242, 168),
    "warn": (252, 204, 76),
    "bad": (248, 82, 98),
    "gold": (255, 224, 96),
}

_SENTINEL = object()


class Game:
    V2_KEYS = True
    TITLE = "CARGO & RUST"
    CONTROLS = "[1-4/←→] Отсек · [Space] Ремонт/Шлюз · [↑] Торг · [5-8] Товар · [↓] Прыжок · [c] Охл. · [0] Починка(100CR) · [r] · [?]"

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
        self.border_flash_col = 51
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

        # Stars normalized in [0..1] x [0..1] so resize NEVER breaks starfield!
        self.stars = [
            [random.random(), random.random(), random.uniform(0.04, 0.16), random.choice(("·", "·", "✦"))]
            for _ in range(36)
        ]

        self._rebuild_palette()
        self._rebuild_bg()
        self._reset_run()

    def _rebuild_palette(self):
        th = self.theme
        bg = th["bg"]
        self._esc_cache.clear()
        # 5 quantized O2 pressure shading levels (healthy teal -> amber -> dark vacuum)
        self._o2_bgs = (
            _lerp_rgb(bg, (38, 18, 56), 0.50),   # 0..19% vacuum indigo
            _lerp_rgb(bg, (66, 36, 20), 0.45),   # 20..39% critical amber
            _lerp_rgb(bg, (54, 48, 22), 0.35),   # 40..59% low pressure
            _lerp_rgb(bg, (18, 44, 58), 0.45),   # 60..79% nominal
            _lerp_rgb(bg, (16, 56, 68), 0.55),   # 80..100% rich O2 cyan-slate
        )
        self._fire_bg = _lerp_rgb(bg, (112, 34, 14), 0.65)
        self._breach_bg = _lerp_rgb(bg, (78, 24, 108), 0.65)
        self._warn_bg = _lerp_rgb(bg, (96, 72, 16), 0.50)
        self._hull_bg = _lerp_rgb(bg, th["border"], 0.24)

    def set_theme(self, theme):
        if isinstance(theme, dict):
            merged = dict(_DEFAULT_THEME)
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v[0], v[1], v[2])
                else:
                    merged[k] = v
            self.theme = merged
        self._rebuild_palette()
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self._rebuild_bg()

    def _compute_layout(self):
        w, h = self.w, self.h
        self.wide = (w >= 110 and h >= 22)
        # Upper Deck = Freighter Blueprint (~56% height), Lower Deck = Market + Systems/Log (~40%)
        avail_h = max(10, h - 2)
        if h >= 32:
            self.lower_h = max(11, int(avail_h * 0.40))
        elif h >= 22:
            self.lower_h = 8
        else:
            self.lower_h = 5
        self.upper_h = max(7, avail_h - self.lower_h)
        self.upper_y = 1
        self.lower_y = 1 + self.upper_h

        # Exterior space bands above & below ship hull inside upper deck
        self.space_top = self.upper_y
        self.has_space_rows = (self.upper_h >= 12)
        self.hull_y0 = self.upper_y + (2 if self.has_space_rows else 0)
        self.hull_y1 = self.lower_y - (2 if self.upper_h >= 14 else 1)
        self.room_y0 = self.hull_y0 + 1
        self.room_y1 = max(self.room_y0 + 4, self.hull_y1 - 1)

        # Freighter prow (left) & thruster nacelles (right)
        self.prow_w = 7 if w >= 110 else (4 if w >= 72 else 1)
        self.thruster_w = 8 if w >= 110 else (4 if w >= 72 else 1)
        self.deck_x0 = 1 + self.prow_w
        self.deck_x1 = w - 2 - self.thruster_w
        deck_w = max(44, self.deck_x1 - self.deck_x0 + 1)
        self.room_gap = 2 if w >= 110 else 1
        self.room_w = max(10, (deck_w - 3 * self.room_gap) // 4)
        total_rooms_w = self.room_w * 4 + 3 * self.room_gap
        self.rooms_x0 = self.deck_x0 + max(0, (deck_w - total_rooms_w) // 2)

        # Lower Deck Split: Left Market/Route (~56%), Right Ship Systems & Log (~44%)
        self.mkt_w = max(36, int(w * 0.56))
        self.sys_x = self.mkt_w
        self.sys_w = w - self.mkt_w

    def _rebuild_bg(self):
        self._compute_layout()
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]
        accent2 = th["accent2"]

        ch = [[" "] * w for _ in range(h)]
        fg = [[None] * w for _ in range(h)]
        bg_m = [[bg] * w for _ in range(h)]

        for c in range(w):
            bg_m[0][c] = bg2
            bg_m[h - 1][c] = bg2

        def draw_box(x0, y0, bw, bh, title, fill_bg, tcol=accent):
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
                    fg[y0][x0 + 2 + i] = tcol
                    bg_m[y0][x0 + 2 + i] = bg2

        # Lower Deck Panels
        draw_box(0, self.lower_y, self.mkt_w, self.lower_h, " CARGO MARKET & RELATIVISTIC ARBITRAGE ", panel, accent)
        draw_box(self.sys_x, self.lower_y, self.sys_w, self.lower_h, " SHIP SYSTEMS & LOG ", panel, accent2)

        # Static Ship Outer Hull Silhouette (Armored Prow + Double Bulkhead Spine + Thruster Mounts!)
        hx0 = max(1, self.rooms_x0 - 1)
        hx1 = min(w - 2, self.rooms_x0 + self.room_w * 4 + self.room_gap * 3)
        hy0, hy1 = self.hull_y0, self.hull_y1
        h_bg = self._hull_bg

        for r in range(hy0, hy1 + 1):
            for c in range(hx0, hx1 + 1):
                bg_m[r][c] = h_bg
        # Top & Bottom armored hull spine plates
        ch[hy0][hx0], fg[hy0][hx0] = "╔", border
        ch[hy0][hx1], fg[hy0][hx1] = "╗", border
        ch[hy1][hx0], fg[hy1][hx0] = "╚", border
        ch[hy1][hx1], fg[hy1][hx1] = "╝", border
        for c in range(hx0 + 1, hx1):
            ch[hy0][c], fg[hy0][c] = "═", border
            ch[hy1][c], fg[hy1][c] = "═", border
        for r in range(hy0 + 1, hy1):
            ch[r][hx0], fg[r][hx0] = "║", border
            ch[r][hx1], fg[r][hx1] = "║", border

        # Armored Beveled Freighter Nose Prow on the Left!
        mid_r = (hy0 + hy1) // 2
        if self.prow_w >= 4:
            for r in range(hy0 + 1, hy1):
                dist = abs(r - mid_r)
                max_d = max(1, (hy1 - hy0) // 2)
                inset = int((dist / float(max_d)) * (self.prow_w - 1))
                px = max(1, hx0 - (self.prow_w - inset))
                for c in range(px, hx0):
                    bg_m[r][c] = h_bg
                    ch[r][c] = "▓" if c == px else "▒"
                    fg[r][c] = border
                if r < mid_r:
                    ch[r][px], fg[r][px] = "╱", accent
                elif r > mid_r:
                    ch[r][px], fg[r][px] = "╲", accent
                else:
                    ch[r][px], fg[r][px] = "◄", accent2
                    if px > 1:
                        ch[r][px - 1], fg[r][px - 1] = "─", accent2

        # Twin Rear Thruster Cowlings on the Right!
        if self.thruster_w >= 4 and hy1 - hy0 >= 6:
            t1 = hy0 + max(2, (hy1 - hy0) // 3)
            t2 = hy1 - max(2, (hy1 - hy0) // 3)
            for tr in (t1, t2):
                for dr_t in (-1, 0, 1):
                    rr = tr + dr_t
                    if hy0 < rr < hy1:
                        for dc_t in range(1, min(4, self.thruster_w)):
                            cc = hx1 + dc_t
                            if cc < w - 1:
                                bg_m[rr][cc] = h_bg
                                ch[rr][cc] = "═" if dr_t != 0 else "▓"
                                fg[rr][cc] = border

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _add_log(self, msg, kind="text"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _set_delta(self, key, txt, kind="gold"):
        self.deltas[key] = [txt, 1.5, kind]

    def _roll_market(self, idx, guaranteed_boom=None):
        name, base_good, lo, hi = _SECTORS[idx % len(_SECTORS)]
        prices = {
            "ORE": random.randint(70, 195),
            "MED": random.randint(85, 245),
            "FUEL": random.randint(60, 180),
            "CELL": random.randint(100, 275),
        }
        prices[base_good] = random.randint(max(45, lo - 15), lo + 20)
        if guaranteed_boom is not None:
            prices[guaranteed_boom] = random.randint(hi - 15, hi + 45)
        return name, base_good, prices

    def _reset_run(self):
        self.hull = 100.0
        self.credits = 600
        self.profit_total = 0
        self.score = 0
        self.streak = 0
        self.jumps = 0
        self.selected = 0
        self.venting = False
        self.coolant_cd = 0.0
        self.patch_cd = 0.0
        self.warp_t = 0.0
        self.hazard_t = 3.5
        self.dead = False
        self.death_cause = ""
        self.particles = []
        self.deltas = {}
        self.log_lines = []

        self.rooms = [
            {"name": "REACTOR", "o2": 98.0, "temp": 44.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "CARGO", "o2": 99.0, "temp": 22.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "ENGINE", "o2": 96.0, "temp": 52.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "AIRLOCK", "o2": 100.0, "temp": 18.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
        ]
        # Active initial warning so deck feels alive immediately
        self.rooms[0]["warn"] = 2.0
        self.rooms[0]["warn_kind"] = "FIRE"

        self.sector_idx = 0
        self.sector_name, self.cheap_good, self.prices = self._roll_market(0)
        self.next_idx = 1
        self.boom_good = self.cheap_good
        self.next_name, _, self.next_prices = self._roll_market(1, guaranteed_boom=self.boom_good)
        self.sel_good_idx = _GOODS.index(max(_GOODS, key=lambda g: self.next_prices[g] - self.prices[g]))

        self.cargo_cap = 6
        self.cargo_good = None
        self.cargo_qty = 0
        self.cargo_avg = 0

        self._add_log(f"Сектор {self.sector_name}. Внимание: тревога в [1] REACTOR!", "warn")
        self._add_log("[1-4] Отсек · [Space] Починить · [↑] Купить/Продать", "accent2")

    def _room_rect(self, idx):
        rx = self.rooms_x0 + idx * (self.room_w + self.room_gap)
        return rx, self.room_y0, self.room_w, self.room_y1 - self.room_y0 + 1

    def _sparks(self, idx, count, rgb0, rgb1=(95, 35, 25)):
        rx, ry, rw, rh = self._room_rect(idx)
        cx, cy = rx + rw * 0.5, ry + rh * 0.5
        for _ in range(count):
            ttl = random.uniform(0.18, 0.42)
            self.particles.append([
                cx + random.uniform(-2.0, 2.0),
                cy + random.uniform(-0.8, 0.8),
                random.uniform(-12.0, 12.0),
                random.uniform(-4.5, 4.5),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
                idx,
            ])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _act_on_room(self):
        idx = self.selected
        rm = self.rooms[idx]

        if idx == 3:
            # AIRLOCK: Toggle Vacuum Vent -> snuffs all fires at the cost of O2!
            self.venting = not self.venting
            if self.venting:
                snuffed = 0
                for r in self.rooms:
                    if r["fire"] > 0.05:
                        snuffed += 1
                        r["fire"] = 0.0
                        r["temp"] = max(12.0, r["temp"] - 110.0)
                    if r["warn_kind"] == "FIRE":
                        r["warn"] = 0.0
                        r["warn_kind"] = ""
                    r["o2"] = max(8.0, r["o2"] - 30.0)
                self.hitstop_t = 0.042
                self._shake(0.22, 1.2)
                self.border_flash = 0.22
                self.border_flash_col = 51
                for i in range(4):
                    self._sparks(i, 5, (165, 245, 255), (45, 145, 255))
                self.sfx.play("boost")
                if snuffed > 0:
                    bonus = snuffed * 65
                    self.score += bonus
                    self.best = max(self.best, int(self.score))
                    self._set_delta("score", f"+{bonus} VAC!", "accent2")
                    self._add_log(f"ШЛЮЗ ОТКРЫТ! Вакуум потушил {snuffed} пожар(а) (+{bonus})!", "accent2")
                else:
                    self._add_log("ШЛЮЗ ОТКРЫТ! Идёт разгерметизация (O2 падает)!", "warn")
            else:
                self.sfx.play("select")
                self._add_log("Шлюз загерметизирован — давление O2 восстанавливается.", "good")
            return

        did = False
        if rm["fire"] > 0.05:
            rm["fire"] = max(0.0, rm["fire"] - 0.65)
            rm["temp"] = max(25.0, rm["temp"] - 65.0)
            did = True
            if rm["fire"] <= 0.05:
                rm["fire"] = 0.0
                self.score += 55
                self.best = max(self.best, int(self.score))
                self._sparks(idx, 8, (145, 245, 255), (45, 155, 235))
                self.sfx.play("deflect")
                self._set_delta("score", "+55", "good")
                self._add_log(f"[{idx + 1}] {rm['name']}: пожар потушен (+55 очк.)!", "good")
            else:
                self.sfx.play("slash")
                self._add_log(f"[{idx + 1}] {rm['name']}: тушение пожара ({int(rm['fire']*100)}%)...", "warn")
        if rm["breach"] > 0.05:
            rm["breach"] = max(0.0, rm["breach"] - 0.70)
            did = True
            if rm["breach"] <= 0.05:
                rm["breach"] = 0.0
                self.hull = min(100.0, self.hull + 3.0)  # small one-time breach weld bonus
                self.score += 65
                self.best = max(self.best, int(self.score))
                self._sparks(idx, 8, (255, 235, 130), (225, 145, 35))
                self.sfx.play("deflect")
                self._set_delta("hull", "+3%", "good")
                self._add_log(f"[{idx + 1}] {rm['name']}: пробоина заварена (+3% HULL, +65)!", "gold")
            else:
                self.sfx.play("slash")
                self._add_log(f"[{idx + 1}] {rm['name']}: заварка пробоины...", "warn")
        if rm["warn"] > 0.0:
            wk = rm["warn_kind"]
            rm["warn"] = 0.0
            rm["warn_kind"] = ""
            self.score += 35
            self.best = max(self.best, int(self.score))
            did = True
            self._sparks(idx, 6, (125, 255, 175), (35, 165, 105))
            self.sfx.play("deflect")
            self._set_delta("score", "+35", "good")
            self._add_log(f"[{idx + 1}] {rm['name']}: ЧП ({wk}) предотвращено (+35)!", "good")
        if not did:
            # FIXED EXPLOIT: routine check stabilizes Temp & O2, NEVER gives infinite free Hull HP!
            rm["temp"] = max(20.0, rm["temp"] - 15.0)
            rm["o2"] = min(100.0, rm["o2"] + 6.0)
            self._sparks(idx, 3, (120, 230, 255), (40, 95, 165))
            self.sfx.play("select")
            self._add_log(f"[{idx + 1}] {rm['name']}: профилактика (T-, O2+). Корпус чинится по [0]!", "muted")

    def _hull_patch_paid(self):
        if self.patch_cd > 0.05:
            self.sfx.play("deflect")
            self._add_log(f"Рем-дрон перезаряжается ({self.patch_cd:.1f}с)!", "muted")
            return
        if self.hull >= 99.5:
            self.sfx.play("deflect")
            self._add_log("Корпус уже на 100%!", "muted")
            return
        cost = 100
        if self.credits < cost:
            self.sfx.play("deflect")
            self._add_log(f"Нужно {cost} CR для ремонта корпуса (у вас {self.credits} CR)!", "bad")
            return
        self.credits -= cost
        self.hull = min(100.0, self.hull + 25.0)
        self.patch_cd = 4.0
        self.sfx.play("win")
        self._set_delta("hull", "+25% HULL", "good")
        self._set_delta("cr", f"-{cost} CR", "warn")
        self._sparks(self.selected, 10, (120, 255, 175), (255, 225, 105))
        self._add_log(f"РЕМ-ДОК: корпус +25% за -{cost} CR (HULL {int(self.hull)}%)!", "good")

    def _trade_safe(self):
        """[↑]: Profitable Sell OR Safe Buy of selected commodity. NEVER forces a loss sale!"""
        if self.cargo_qty > 0:
            cur_val = self.prices[self.cargo_good]
            if cur_val >= self.cargo_avg:
                self._execute_sell()
                return
            # Below purchase cost -> check if bay has space for same commodity, else refuse accidental loss!
            if self.cargo_qty >= self.cargo_cap:
                self.sfx.play("deflect")
                loss = (cur_val - self.cargo_avg) * self.cargo_qty
                self._add_log(f"УБЫТОК ({loss} CR)! Прыгайте [↓] или [z] продать в минус.", "warn")
                return
            # Buy more of same commodity to average down if affordable!
            self._execute_buy(self.cargo_good)
            return

        # Empty hold -> buy selected commodity [5-8]
        self._execute_buy(_GOODS[self.sel_good_idx])

    def _execute_buy(self, good):
        price = self.prices[good]
        space = self.cargo_cap - self.cargo_qty
        if space <= 0:
            self.sfx.play("deflect")
            self._add_log("Трюм полон (6/6)! Прыгайте [↓] в сектор со спросом.", "warn")
            return
        can_buy = min(space, self.credits // max(1, price))
        if can_buy <= 0:
            self.sfx.play("deflect")
            self._add_log(f"Недостаточно CR для закупки {good} (цена {price}c)!", "bad")
            return
        total_cost = self.cargo_avg * self.cargo_qty + price * can_buy
        self.credits -= price * can_buy
        self.cargo_qty += can_buy
        self.cargo_good = good
        self.cargo_avg = total_cost // self.cargo_qty
        self._sparks(1, 8, (115, 255, 195), (35, 145, 115))
        self.sfx.play("coin")
        self._set_delta("cr", f"-{price * can_buy} CR", "warn")
        self._add_log(f"ЗАКУПКА: {can_buy}x {good} по {price}c (спред -> {self.next_prices[good]}c)", "accent2")

    def _execute_sell(self):
        if self.cargo_qty <= 0 or not self.cargo_good:
            return
        good = self.cargo_good
        qty = self.cargo_qty
        cur_val = self.prices[good]
        revenue = cur_val * qty
        net = (cur_val - self.cargo_avg) * qty
        self.credits += revenue
        if net > 0:
            self.streak += 1
            bonus = int(net * (1.0 + min(1.5, (self.streak - 1) * 0.25)))
            self.profit_total += bonus
            self.score += bonus
            self.best = max(self.best, int(self.score))
            self.border_flash = 0.22
            self.border_flash_col = 226
            self._sparks(1, 14, (255, 245, 130), (245, 155, 35))
            self.sfx.play("win" if self.streak >= 2 else "coin")
            self._set_delta("cr", f"+{revenue} CR", "good")
            self._set_delta("score", f"+{bonus} x{self.streak}", "gold")
            self._add_log(f"ПРОДАНО {qty}x {good} за {revenue} CR (прибыль +{bonus}, x{self.streak})!", "good")
        else:
            self.streak = 0
            self.sfx.play("coin")
            self._set_delta("cr", f"+{revenue} CR", "warn")
            self._add_log(f"Сброс груза: {qty}x {good} за {revenue} CR ({net:+} CR).", "warn")
        self.cargo_good = None
        self.cargo_qty = 0
        self.cargo_avg = 0

    def _jump_sector(self):
        if self.warp_t > 0.10:
            self.sfx.play("deflect")
            self._add_log(f"Варп-прыжок уже в процессе ({self.warp_t:.1f}с)!", "muted")
            return
        if self.rooms[2]["fire"] > 0.55:
            self.sfx.play("deflect")
            self.border_flash = 0.18
            self.border_flash_col = 196
            self._add_log("ПРЫЖОК ЗАБЛОКИРОВАН: [3] ENGINE горит! Потушите его!", "bad")
            return
        self.jumps += 1
        self.warp_t = 0.65
        self.sector_idx = self.next_idx
        self.sector_name = self.next_name
        self.prices = self.next_prices
        self.cheap_good = _SECTORS[self.sector_idx % len(_SECTORS)][1]

        self.next_idx = (self.sector_idx + random.randint(1, 3)) % len(_SECTORS)
        self.boom_good = self.cheap_good
        self.next_name, _, self.next_prices = self._roll_market(self.next_idx, guaranteed_boom=self.boom_good)
        # Auto-focus highest arbitrage spread commodity in new sector
        best_g = max(_GOODS, key=lambda g: self.next_prices[g] - self.prices[g])
        self.sel_good_idx = _GOODS.index(best_g)

        self.score += 45
        self.best = max(self.best, int(self.score))
        self.border_flash = 0.20
        self.border_flash_col = 51
        self._shake(0.16, 0.85)
        self.sfx.play("jump")
        self._set_delta("score", "+45 JUMP", "accent2")
        self._add_log(f"ВАРП-ПРЫЖОК #{self.jumps} -> {self.sector_name}! Спрос: {best_g}", "accent2")

        if random.random() < 0.72:
            self._spawn_hazard()

    def _coolant_flush(self):
        if self.coolant_cd > 0.05:
            self.sfx.play("deflect")
            self._add_log(f"Охлаждение перезаряжается ({self.coolant_cd:.1f}с)!", "muted")
            return
        self.coolant_cd = 7.0
        for r in self.rooms:
            r["temp"] = max(18.0, r["temp"] - 60.0)
            if r["fire"] > 0.0:
                r["fire"] = max(0.0, r["fire"] - 0.50)
        self.border_flash = 0.16
        self.border_flash_col = 45
        for i in range(4):
            self._sparks(i, 4, (145, 245, 255), (35, 135, 225))
        self.sfx.play("slowmo")
        self._add_log("СБРОС ХЛАДАГЕНТА! Все отсеки -60°C, пожары сбиты!", "accent2")

    def _spawn_hazard(self):
        cands = [i for i in range(3) if self.rooms[i]["fire"] < 0.2 and self.rooms[i]["breach"] < 0.2 and self.rooms[i]["warn"] <= 0.0]
        if not cands:
            return
        idx = random.choice(cands)
        kind = "FIRE" if random.random() < 0.62 else "BREACH"
        self.rooms[idx]["warn"] = 1.85
        self.rooms[idx]["warn_kind"] = kind
        self._add_log(f"ТРЕВОГА: угроза {kind} в [{idx + 1}] {self.rooms[idx]['name']}!", "warn")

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
        if self.dead:
            if action in ("space", "enter"):
                self._reset_run()
                self.sfx.play("select")
            return

        if action in ("1", "2", "3", "4"):
            self.selected = int(action) - 1
            self.sfx.play("select")
        elif action in ("5", "6", "7", "8"):
            self.sel_good_idx = int(action) - 5
            g = _GOODS[self.sel_good_idx]
            self.sfx.play("select")
            self._add_log(f"Выбран товар [{action}] {g}: {self.prices[g]}c -> {self.next_prices[g]}c", "muted")
        elif action == "0":
            self._hull_patch_paid()
        elif action == "left":
            self.selected = (self.selected - 1) % 4
            self.sfx.play("select")
        elif action == "right":
            self.selected = (self.selected + 1) % 4
            self.sfx.play("select")
        elif action in ("space", "enter"):
            self._act_on_room()
        elif action in ("up", "jump"):
            self._trade_safe()
        elif action == "down":
            self._jump_sector()
        elif action == "slow":
            self._coolant_flush()
        elif action == "action":
            # [z/e]: explicit emergency loss dump if holding cargo below cost; otherwise cycle commodity!
            if self.cargo_qty > 0 and self.prices[self.cargo_good] < self.cargo_avg:
                self._execute_sell()
            else:
                self.sel_good_idx = (self.sel_good_idx + 1) % len(_GOODS)
                g = _GOODS[self.sel_good_idx]
                self.sfx.play("select")
                self._add_log(f"Товар: {g} ({self.prices[g]}c -> {self.next_prices[g]}c)", "muted")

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

        # Starfield animation continues gently
        warp_mul = 7.5 if self.warp_t > 0.0 else 1.0
        for st in self.stars:
            st[0] -= st[2] * warp_mul * dt
            if st[0] < 0.0:
                st[0] = 1.0
                st[1] = random.random()

        if self.show_help or self.dead:
            return

        self.coolant_cd = max(0.0, self.coolant_cd - dt)
        self.patch_cd = max(0.0, self.patch_cd - dt)
        self.warp_t = max(0.0, self.warp_t - dt)

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8], p[9]]
            for p in self.particles if p[5] - dt > 0.0
        ]

        # Periodic hazards
        self.hazard_t -= dt
        if self.hazard_t <= 0.0:
            self._spawn_hazard()
            self.hazard_t = max(3.0, 5.8 - self.jumps * 0.14)

        # Simulate room O2, temperature, BIDIRECTIONAL fire spread, breach vacuum & hull stress!
        total_o2 = 0.0
        spread_targets = []
        for i, rm in enumerate(self.rooms):
            if rm["warn"] > 0.0:
                rm["warn"] -= dt
                if rm["warn"] <= 0.0:
                    wk = rm["warn_kind"]
                    if wk == "FIRE":
                        rm["fire"] = 0.85
                        rm["temp"] = max(rm["temp"], 165.0)
                    elif wk == "BREACH":
                        rm["breach"] = 0.85
                    rm["warn_kind"] = ""
                    self._sparks(i, 7, (255, 165, 65), (255, 35, 65))
                    self.sfx.play("crash")
                    self._add_log(f"ВСПЫШКА {wk} в [{i + 1}] {rm['name']}!", "bad")

            if self.venting:
                rm["o2"] = max(0.0, rm["o2"] - dt * (28.0 if i == 3 else 18.0))
                rm["temp"] = max(4.0, rm["temp"] - dt * 26.0)
                if rm["o2"] < 15.0:
                    rm["fire"] = 0.0
            else:
                if rm["breach"] > 0.05:
                    rm["o2"] = max(0.0, rm["o2"] - dt * 22.0 * rm["breach"])
                    rm["temp"] = max(5.0, rm["temp"] - dt * 14.0)
                    self.hull = max(0.0, self.hull - dt * 2.2 * rm["breach"])
                elif rm["fire"] > 0.05:
                    rm["o2"] = max(0.0, rm["o2"] - dt * 12.0 * rm["fire"])
                    rm["temp"] = min(420.0, rm["temp"] + dt * 48.0 * rm["fire"])
                    rm["fire"] = min(1.0, rm["fire"] + dt * 0.06)
                    self.hull = max(0.0, self.hull - dt * 3.8 * rm["fire"])
                    if rm["o2"] <= 2.0:
                        rm["fire"] = max(0.0, rm["fire"] - dt * 0.5)
                    # FIXED: Bidirectional fire spread (both left i-1 AND right i+1 among rooms 0..2)!
                    if rm["temp"] > 275.0:
                        for ni in (i - 1, i + 1):
                            if 0 <= ni <= 2 and self.rooms[ni]["fire"] <= 0.05 and self.rooms[ni]["breach"] <= 0.05:
                                spread_targets.append((i, ni))
                else:
                    base_t = 44.0 if i == 0 else (50.0 if i == 2 else 21.0)
                    rm["o2"] = min(100.0, rm["o2"] + dt * 15.0)
                    rm["temp"] += (base_t - rm["temp"]) * min(1.0, dt * 1.4)
            total_o2 += rm["o2"]

        for src_i, dst_i in spread_targets:
            if self.rooms[dst_i]["fire"] <= 0.05:
                self.rooms[dst_i]["fire"] = 0.55
                self.rooms[dst_i]["temp"] = max(self.rooms[dst_i]["temp"], 145.0)
                self._add_log(f"ПОЖАР перекинулся: {self.rooms[src_i]['name']} -> {self.rooms[dst_i]['name']}!", "bad")

        self.avg_o2 = total_o2 * 0.25
        if self.avg_o2 < 15.0:
            self.hull = max(0.0, self.hull - dt * 5.5)

        if self.hull <= 0.1:
            self.hull = 0.0
            self.dead = True
            self.best = max(self.best, int(self.score))
            self.sfx.play("crash")
            self.border_flash = 0.32
            self.border_flash_col = 196
            self.death_cause = (
                "Разгерметизация и гипоксия корпуса!" if self.avg_o2 < 15.0 else f"Корпус разрушен в секторе {self.sector_name}!"
            )
            self._add_log(f"КОРАБЛЬ ПОТЕРЯН: {self.death_cause}", "bad")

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.5)
        avg_o2 = sum(rm["o2"] for rm in self.rooms) * 0.25

        # === 1. EXTERIOR DEEP-SPACE STARFIELD (strictly OUTSIDE hull & power bus!) ===
        if self.has_space_rows:
            for st in self.stars:
                sr = self.space_top if st[1] < 0.6 else (self.hull_y1 + 1 if self.hull_y1 + 1 < self.lower_y else self.space_top + 1)
                sc = int(st[0] * (w - 3)) + 1
                if sr < self.hull_y0 or sr > self.hull_y1:
                    if self.warp_t > 0.0:
                        put_str(sr, max(1, sc - 2), "━━━", th["accent2"], max_c=w - 1)
                    else:
                        put(sr, sc, st[3], th["muted"])

        # === 2. TOP HULL SPINE POWER BUS & COOLANT CONDUIT (NEVER overwritten by stars!) ===
        hx0 = max(1, self.rooms_x0 - 1)
        hx1 = min(w - 2, self.rooms_x0 + self.room_w * 4 + self.room_gap * 3)
        pipe_c = int(self.t * 18.0) % max(1, hx1 - hx0)
        for c in range(hx0 + 1, hx1):
            is_pkt = ((c - hx0 - pipe_c) % 10 == 0)
            # Show oxidized rust cracks on hull spine when Hull < 65%
            is_crack = (self.hull < 65.0 and (c * 7) % 19 == 0)
            if is_crack:
                put(self.hull_y0, c, "╳", th["bad"], self._hull_bg)
                put(self.hull_y1, c, "╳", th["bad"], self._hull_bg)
            elif is_pkt:
                put(self.hull_y0, c, "●", th["gold"], self._hull_bg)
        put_str(self.hull_y0, hx0 + 2, " [PWR BUS] ", th["accent"], th["bg2"])
        cool_s = " [COOLANT:READY [c]] " if self.coolant_cd <= 0.05 else f" [COOLANT:{self.coolant_cd:.1f}s] "
        put_str(self.hull_y0, max(hx0 + 15, hx1 - len(cool_s) - 1), cool_s, th["accent2"] if self.coolant_cd <= 0.05 else th["muted"], th["bg2"])
        hull_lbl = f" FREIGHTER 'RUSTBUCKET-IV' · HULL {int(self.hull):3d}% "
        if len(hull_lbl) + 6 < (hx1 - hx0):
            put_str(self.hull_y1, hx0 + 2, hull_lbl, th["good"] if self.hull >= 65 else (th["warn"] if self.hull >= 35 else th["bad"]), th["bg2"])

        # Animated Rear Thruster Plasma Plumes on the Right!
        if self.thruster_w >= 4 and self.hull_y1 - self.hull_y0 >= 6:
            t1 = self.hull_y0 + max(2, (self.hull_y1 - self.hull_y0) // 3)
            t2 = self.hull_y1 - max(2, (self.hull_y1 - self.hull_y0) // 3)
            plume_len = min(self.thruster_w - 3, 5 if self.warp_t > 0 else (3 if pulse > 0.45 else 2))
            p_col = th["accent2"] if self.warp_t > 0 else th["accent"]
            for tr in (t1, t2):
                px_e = hx1 + 4
                for k in range(max(1, plume_len)):
                    if px_e + k < w - 1:
                        put(tr, px_e + k, "═" if k == 0 else ("»" if k == plume_len - 1 else "─"), p_col)

        # === 3. FOUR PRESSURIZED COMPARTMENTS WITH O2 SHADING & RICH CUTAWAY ART ===
        for idx, rm in enumerate(self.rooms):
            rx, ry0, rw, rh = self._room_rect(idx)
            rx += sh_x
            ry0 += sh_y
            ry1 = ry0 + rh - 1
            sel = (idx == self.selected)
            on_fire = rm["fire"] > 0.05
            breached = rm["breach"] > 0.05
            warning = rm["warn"] > 0.0

            # Quantized Room Background Fill reflecting real O2 pressure / Fire / Breach!
            if on_fire:
                room_bg = self._fire_bg
            elif breached:
                room_bg = self._breach_bg
            elif warning and pulse > 0.45:
                room_bg = self._warn_bg
            else:
                o2_band = min(4, max(0, int(rm["o2"] / 20.0)))
                room_bg = self._o2_bgs[o2_band]

            # Fill interior pressure shading + subtle ambient texture
            for rr in range(ry0 + 1, ry1):
                for cc in range(rx + 1, rx + rw - 1):
                    if on_fire and (cc + rr + int(self.t * 9)) % 5 == 0:
                        put(rr, cc, "▲" if (cc + rr) % 2 == 0 else "░", (255, 130, 45), room_bg)
                    elif breached and (cc + rr + int(self.t * 7)) % 6 == 0:
                        put(rr, cc, "╳" if (cc + rr) % 2 == 0 else "·", (190, 128, 255), room_bg)
                    elif self.venting and (cc - int(self.t * 16)) % 4 == 0 and rr % 2 == 0:
                        put(rr, cc, "»", th["accent2"], room_bg)
                    elif rm["o2"] < 35.0 and (cc + rr) % 7 == 0:
                        put(rr, cc, "·", th["muted"], room_bg)
                    else:
                        put(rr, cc, " ", th["muted"], room_bg)

            # Sparks strictly inside room interior BEFORE protected labels/equipment!
            for p in self.particles:
                if p[9] == idx:
                    pr_i, pc_i = int(round(p[1])), int(round(p[0]))
                    if ry0 + 2 <= pr_i <= ry1 - 2 and rx + 1 <= pc_i <= rx + rw - 2:
                        put(pr_i, pc_i, p[4], _lerp_rgb(p[7], p[8], 1.0 - p[5] / max(0.01, p[6])), room_bg)

            # Frame borders & Active selection highlight
            if sel:
                tl, tr_c, bl, br_c, hz, vt = "╔", "╗", "╚", "╝", "═", "║"
                bcol = th["bad"] if on_fire else th["gold"]
            else:
                tl, tr_c, bl, br_c, hz, vt = "╭", "╮", "╰", "╯", "─", "│"
                bcol = th["bad"] if on_fire else ((185, 118, 255) if breached else (th["warn"] if warning else th["border"]))

            title = f"[{idx + 1}] {rm['name']}"[: max(4, rw - 4)]
            pad_l = max(0, (rw - 2 - len(title)) // 2)
            pad_r = max(0, rw - 2 - len(title) - pad_l)
            put_str(ry0, rx, (tl + hz * pad_l + title + hz * pad_r + tr_c)[:rw], bcol, self._hull_bg)
            put_str(ry0, rx + 1 + pad_l, title, th["gold"] if sel else (th["bad"] if on_fire else th["text"]), self._hull_bg)
            for rr in range(ry0 + 1, ry1):
                put(rr, rx, vt, bcol, self._hull_bg)
                put(rr, rx + rw - 1, vt, bcol, self._hull_bg)
            put_str(ry1, rx, (bl + hz * max(0, rw - 2) + br_c)[:rw], bcol, self._hull_bg)

            # Pressurized Bulkhead Airlock Valves between compartments!
            door_r = ry0 + rh // 2
            if idx < 3:
                if self.venting:
                    put(door_r, rx + rw - 1, "»", th["accent2"], room_bg)
                    for g in range(self.room_gap):
                        put(door_r, rx + rw + g, "»", th["accent2"], self._hull_bg)
                else:
                    put(door_r, rx + rw - 1, "╢", bcol, self._hull_bg)
                    for g in range(self.room_gap):
                        put(door_r, rx + rw + g, "═", th["accent2"] if rm["o2"] > 50 else th["warn"], self._hull_bg)
            if idx > 0:
                put(door_r, rx, "»" if self.venting else "╟", th["accent2"] if self.venting else bcol, self._hull_bg)

            # Protected Interior Telemetry Bars (Rows ry0+1, ry0+2)
            in_w = max(6, rw - 2)
            o2_i = int(round(rm["o2"]))
            tmp_i = int(round(rm["temp"]))
            o2_col = th["bad"] if o2_i < 30 else (th["warn"] if o2_i < 65 else th["good"])
            t_col = th["bad"] if tmp_i >= 120 else (th["warn"] if tmp_i >= 70 else th["accent2"])

            bw_in = max(4, min(12, in_w - 10))
            o2_f = int(round((rm["o2"] / 100.0) * bw_in))
            o2_s = f"O2 {o2_i:3d}% {'█'*o2_f}{'░'*(bw_in-o2_f)}" if in_w >= 14 else f"O2 {o2_i:3d}%"
            put_str(ry0 + 1, rx + 1, o2_s[:in_w].ljust(in_w), o2_col, room_bg)

            tf = min(bw_in, int((rm["temp"] / 300.0) * bw_in))
            tmp_s = f"T {tmp_i:3d}C {'▓'*tf}{'·'*(bw_in-tf)}" if in_w >= 14 else f"T {tmp_i:3d}C"
            put_str(ry0 + 2, rx + 1, tmp_s[:in_w].ljust(in_w), t_col, room_bg)

            # Protected Multi-Row Handcrafted Compartment Equipment Cutaway (centered!)
            art_y0 = ry0 + 3
            art_y1 = ry1 - 1
            art_h = art_y1 - art_y0 + 1
            mid_a = art_y0 + art_h // 2

            def put_center(rr_c, txt_c, col_c, bg_c=room_bg):
                if art_y0 <= rr_c <= art_y1:
                    s = txt_c[:in_w]
                    cx0 = rx + 1 + max(0, (in_w - len(s)) // 2)
                    put_str(rr_c, cx0, s, col_c, bg_c)

            # Industrial deckhead pipework & floor grating on tall blueprints (eliminates tall room void!)
            if art_h >= 9 and not on_fire and not breached:
                rib_c = _lerp_rgb(th["border"], th["muted"], 0.35)
                pipe_top = ("┬" + "─" * max(0, in_w - 2) + "┬")[:in_w]
                grate_bot = ("┴" + ("═" if idx % 2 == 0 else "─") * max(0, in_w - 2) + "┴")[:in_w]
                put_str(art_y0, rx + 1, pipe_top, rib_c, room_bg)
                put_str(art_y1, rx + 1, grate_bot, rib_c, room_bg)
                if art_h >= 13:
                    st_lbl = ("PRESSURE NOMINAL" if rm["o2"] >= 70 else ("O2 DROPPING!" if rm["o2"] >= 35 else "VACUUM ALERT!"))
                    put_center(art_y1 - 1, f"── {st_lbl} ──", o2_col)

            if on_fire:
                put_center(mid_a - 1, "▲▲ THERMAL FIRE ▲▲", th["warn"])
                put_center(mid_a, f"!! FIRE {int(rm['fire']*100):3d}% !!", th["text"], (140, 32, 16))
                put_center(mid_a + 1, "[Space] Extinguish", th["gold"])
            elif breached:
                put_center(mid_a - 1, "╳╳ HULL RUPTURE ╳╳", (215, 155, 255))
                put_center(mid_a, f"!! BREACH {int(rm['breach']*100):3d}% !!", th["text"], (95, 24, 130))
                put_center(mid_a + 1, "[Space] Weld Seal", th["gold"])
            elif warning:
                put_center(mid_a, f"!! WARN: {rm['warn_kind']} ({rm['warn']:.1f}s) !!", th["gold"] if pulse > 0.4 else th["bad"], (78, 52, 14))
                put_center(mid_a + 1, "[Space] Prevent +35", th["good"])
            elif self.venting:
                put_center(mid_a, "»» VACUUM VENTING »»" if idx == 3 else "»» DEPRESSURIZING »»", th["accent2"], (14, 42, 58))
                if idx == 3:
                    put_center(mid_a + 1, "[Space] Seal Airlock", th["good"])
            else:
                # Rich Multi-Row Equipment Cutaway per Compartment!
                if idx == 0:  # REACTOR
                    c_sym = "◈" if pulse > 0.5 else "◇"
                    if art_h >= 5:
                        put_center(mid_a - 2, "╭───[ CORE ]───╮", th["accent"])
                        put_center(mid_a - 1, "│  ║▓║  ║▓║  │", th["gold"])
                        put_center(mid_a,     f"│ ═╣ {c_sym} PWR {c_sym} ╠═ │", th["gold"])
                        put_center(mid_a + 1, "│  ║▓║  ║▓║  │", th["accent"])
                        put_center(mid_a + 2, "╰══╩═══════╩══╯", th["border"])
                    else:
                        put_center(mid_a, f"═╣ {c_sym} CORE {c_sym} ╠═", th["gold"])
                elif idx == 1:  # CARGO BAY (6 visual cargo crate containers!)
                    tag = _GOOD_SHORT.get(self.cargo_good, "···") if self.cargo_qty > 0 else "···"
                    row1 = " ".join(f"[{tag}]" if k < self.cargo_qty else "[···]" for k in range(3))
                    row2 = " ".join(f"[{tag}]" if k < self.cargo_qty else "[···]" for k in range(3, 6))
                    if art_h >= 5:
                        put_center(mid_a - 2, "╤═══ GANTRY ═══╤", th["muted"])
                        put_center(mid_a - 1, row1, th["good"] if self.cargo_qty > 0 else th["muted"])
                        put_center(mid_a,     row2, th["good"] if self.cargo_qty > 3 else th["muted"])
                        put_center(mid_a + 1, f"BAY: {self.cargo_qty}/{self.cargo_cap} {self.cargo_good or 'EMPTY'}", th["gold"] if self.cargo_qty > 0 else th["muted"])
                    else:
                        put_center(mid_a, f"{self.cargo_good or 'EMPTY'} {self.cargo_qty}/{self.cargo_cap}", th["good"] if self.cargo_qty > 0 else th["muted"])
                elif idx == 2:  # ENGINE
                    thr = "≡≡◉»" if self.warp_t > 0 else ("═◉▸" if pulse > 0.5 else "─◎▸")
                    if art_h >= 5:
                        put_center(mid_a - 2, "╭══ WARP COILS ══╮", th["accent2"])
                        put_center(mid_a - 1, f"║  ═══ {thr} ═══  ║", th["accent2"])
                        put_center(mid_a,     f"║  ═══ {thr} ═══  ║", th["accent"])
                        put_center(mid_a + 1, "╰═ DRIVE READY ══╯", th["good"])
                    else:
                        put_center(mid_a, f"WARP {thr}", th["accent2"])
                else:  # AIRLOCK
                    if art_h >= 5:
                        put_center(mid_a - 2, "╭══ BLAST VALVE ══╮", th["accent2"])
                        put_center(mid_a - 1, "│  ┃┃  [▣]  ┃┃  │", th["good"])
                        put_center(mid_a,     "│  SEALED · OK  │", th["good"])
                        put_center(mid_a + 1, "╰═[Space] VENT══╯", th["muted"])
                    else:
                        put_center(mid_a, "┃┃ SEALED ┃┃", th["good"])

        # === 4. LOWER-LEFT DECK: CARGO MARKET & RELATIVISTIC ARBITRAGE ===
        mx0 = 2
        mw_in = self.mkt_w - 4
        m_max = self.mkt_w - 1
        my = self.lower_y + 1
        m_end = h - 2

        put_str(my, mx0, f"NOW: {self.sector_name:<8s}  ───►  NEXT [↓]: {self.next_name:<8s}  (JUMPS: {self.jumps})", th["accent2"], max_c=m_max)
        my += 1
        if my < m_end:
            put_str(my, mx0, "KEY  GOOD   HERE    NEXT   SPREAD      ACTION"[:mw_in], th["muted"], max_c=m_max)
            my += 1

        best_sp_g = max(_GOODS, key=lambda gg: self.next_prices[gg] - self.prices[gg])
        for gi, g in enumerate(_GOODS):
            if my >= m_end - 2:
                break
            p_now = self.prices[g]
            p_nxt = self.next_prices[g]
            sp = p_nxt - p_now
            sel_g = (gi == self.sel_good_idx)
            if self.cargo_good == g and self.cargo_qty > 0:
                act_tag = f"BAY:{self.cargo_qty} ({'PROFIT' if p_now >= self.cargo_avg else 'HOLD'})"
            elif g == best_sp_g and sp > 0:
                act_tag = "★ BEST ARBITRAGE"
            elif sp > 0:
                act_tag = "PROFITABLE"
            else:
                act_tag = "LOSS"
            sp_s = f"▲ +{sp:3d}c" if sp > 0 else f"▼ {sp:4d}c"
            row_s = f"{'▸' if sel_g else ' '}[{5 + gi}] {g:<4s}  {p_now:4d}c  {p_nxt:4d}c   {sp_s:<8s}  {act_tag}"
            col_g = th["good"] if sp >= 40 else (th["gold"] if sel_g else (th["bad"] if sp < 0 else th["text"]))
            bg_g = _lerp_rgb(th["panel"], th["accent"], 0.16) if sel_g else None
            put_str(my, mx0, row_s[:mw_in], col_g, bg_g, max_c=m_max)
            my += 1

        if my < m_end:
            put_str(my, mx0, "─" * mw_in, th["border"], max_c=m_max)
            my += 1
        if my < m_end:
            if self.cargo_qty > 0:
                cur_v = self.prices[self.cargo_good]
                net = (cur_v - self.cargo_avg) * self.cargo_qty
                if net >= 0:
                    hold_s = f"HOLD {self.cargo_qty}/{self.cargo_cap} {self.cargo_good} (avg {self.cargo_avg}c) -> [↑] SELL +{net} CR!"
                    h_col = th["good"]
                else:
                    hold_s = f"HOLD {self.cargo_qty}/{self.cargo_cap} {self.cargo_good} (avg {self.cargo_avg}c) -> {net} CR! [↓] JUMP ([z] dump)"
                    h_col = th["warn"]
            else:
                sg = _GOODS[self.sel_good_idx]
                hold_s = f"HOLD EMPTY (0/{self.cargo_cap}) · [↑] BUY {sg} @{self.prices[sg]}c · [5-8] Pick Good"
                h_col = th["accent2"]
            put_str(my, mx0, hold_s[:mw_in], h_col, max_c=m_max)
            my += 1
        if my < m_end:
            p_st = "READY" if self.patch_cd <= 0.05 else f"CD {self.patch_cd:.1f}s"
            put_str(my, mx0, f"DOCK REPAIR [0]: 100 CR -> +25% HULL ({p_st})  │  PROFIT: +{self.profit_total} CR"[:mw_in], th["gold"], max_c=m_max)
            my += 1
        if my + 1 < m_end:
            put_str(my, mx0, "─" * mw_in, th["border"], max_c=m_max)
            my += 1
            route_parts = []
            for si, (sn, sg_exp, _, _) in enumerate(_SECTORS):
                if si == self.sector_idx:
                    route_parts.append(f"[{sn}*]")
                elif si == self.next_idx:
                    route_parts.append(f"►{sn}")
                else:
                    route_parts.append(sn)
            put_str(my, mx0, ("ROUTE: " + " ─ ".join(route_parts))[:mw_in], th["accent2"], max_c=m_max)
            my += 1
        if my < m_end:
            put_str(my, mx0, "[1-4] Отсек · [Space] Починить/Шлюз · [↑] Торг · [↓] Прыжок · [c] Хладагент"[:mw_in], th["muted"], max_c=m_max)

        # === 5. LOWER-RIGHT DECK: SHIP SYSTEMS & PERSISTENT SHIP LOG ===
        sx0 = self.sys_x + 2
        sw_in = self.sys_w - 4
        s_max = w - 1
        sy = self.lower_y + 1

        def bar(val, bw_b=10):
            f = int(round((max(0.0, min(100.0, val)) / 100.0) * bw_b))
            return ("█" * f) + ("░" * (bw_b - f))

        def d_tag(key):
            d = self.deltas.get(key)
            return f" {d[0]}" if d else ""

        bw_s = max(6, min(14, sw_in - 22))
        hcol = th["bad"] if self.hull < 35 else (th["warn"] if self.hull < 68 else th["good"])
        put_str(sy, sx0, f"HULL {bar(self.hull, bw_s)} {int(self.hull):3d}%{d_tag('hull')}", hcol, max_c=s_max)
        sy += 1
        if sy < m_end:
            if avg_o2 < 15.0:
                o_col = th["bad"] if int(self.t * 8) % 2 == 0 else th["gold"]
                put_str(sy, sx0, f"!! HYPOXIA O2:{int(avg_o2):2d}% -> -5.5 HULL/s !!"[:sw_in], o_col, (62, 14, 22), max_c=s_max)
            else:
                put_str(sy, sx0, f"O2   {bar(avg_o2, bw_s)} {int(avg_o2):3d}% {'VENT!' if self.venting else 'SEAL'}", th["accent2"] if self.venting else th["good"], max_c=s_max)
            sy += 1
        if sy < m_end:
            put_str(sy, sx0, f"CREDITS: {self.credits} CR{d_tag('cr')}  │  STREAK: x{max(1, self.streak)}", th["gold"], max_c=s_max)
            sy += 1
        if sy < m_end:
            put_str(sy, sx0, "─" * sw_in, th["border"], max_c=s_max)
            sy += 1
        if sy < m_end:
            put_str(sy, sx0, "SHIP LOG:", th["accent"], max_c=s_max)
            sy += 1
        rem_l = max(1, m_end - sy)
        for msg, kind in self.log_lines[-min(8, rem_l):]:
            if sy >= m_end:
                break
            put_str(sy, sx0, f"▸ {msg}"[:sw_in], th.get(kind, th["text"]), max_c=s_max)
            sy += 1

        # === TOP HUD BAR (Row 0) ===
        left_h = f" CARGO & RUST · {self.sector_name} · HULL {int(self.hull):3d}% · {self.credits} CR · BAY {self.cargo_qty}/{self.cargo_cap}"
        right_h = f"x{max(1, self.streak)} · SCR {int(self.score)} · BEST {self.best} · [?] Help "
        put_str(0, 0, left_h[: max(1, w - len(right_h) - 1)], th["accent"], th["bg2"])
        rx_h = max(len(left_h) + 1, w - len(right_h))
        put_str(0, rx_h, right_h[: max(0, w - rx_h)], th["gold"], th["bg2"])

        # === BOTTOM INTEGRATED HULL & O2 RAIL (Row h - 1, strictly rows == h!) ===
        bar_w = max(8, min(26, w // 4))
        hf = int(round((self.hull / 100.0) * bar_w))
        rail_l = f" HULL [{'━'*hf}{'─'*(bar_w-hf)}] O2:{int(avg_o2):3d}% "
        put_str(h - 1, 0, rail_l, hcol, th["bg2"])
        last_msg, last_kind = self.log_lines[-1] if self.log_lines else ("", "muted")
        hint_r = " [1-4] Отсек · [r] Рестарт · [?] Схема "
        mid_av = max(0, w - len(rail_l) - len(hint_r))
        if mid_av > 4:
            put_str(h - 1, len(rail_l), last_msg[:mid_av], th.get(last_kind, th["text"]), th["bg2"])
        put_str(h - 1, max(len(rail_l), w - len(hint_r)), hint_r[:w], th["muted"], th["bg2"])

        # === SHIP LOST SUMMARY OVERLAY ===
        if self.dead:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "HULL BREACHED — FREIGHTER LOST",
                [
                    (self.death_cause, th["bad"]),
                    ("", th["text"]),
                    (f"Прыжков совершено: {self.jumps}   Торговая прибыль: +{self.profit_total} CR", th["accent2"]),
                    (f"Итоговый счёт: {int(self.score)}   Рекорд: {self.best}", th["gold"]),
                    ("", th["text"]),
                    ("[Space / Enter / r] — Выйти в новый рейс", th["good"]),
                ],
                border_col=th["bad"],
            )

        # === [?] HELP & DECKPLAN LEGEND OVERLAY ===
        if self.show_help:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "CARGO & RUST — ЧЕРТЁЖ ГРУЗОВОЗА И УПРАВЛЕНИЕ",
                [
                    ("Цель: зарабатывайте кредиты на арбитраже между секторами, спасая корабль от ЧП!", th["accent"]),
                    ("", th["text"]),
                    ("[1] REACTOR  [2] CARGO BAY (6 контейнеров)  [3] ENGINE (нужен для прыжка)  [4] AIRLOCK", th["accent2"]),
                    ("Фон отсека = давление O2 (бирюза -> янтарь -> вакуум). При O2 < 15% корпус теряет HP!", th["good"]),
                    ("Огонь выше 275°C перекидывается в ОБЕ стороны! Шлюз [4] тушит ВСЕ пожары вакуумом!", th["bad"]),
                    ("", th["text"]),
                    ("[1-4 / ←→] Выбор отсека     [Space/Enter] Тушить / Заварить / Открыть шлюз", th["text"]),
                    ("[5-8] Выбор товара (ORE/MED/FUEL/CELL)    [↑] Безопасная покупка/выгодная продажа", th["text"]),
                    ("[z/e] Сменить товар (или продать в убыток)  [↓] Варп-прыжок  [c] Хладагент", th["text"]),
                    ("[0] Платный ремонт корпуса (100 CR -> +25% HULL)   [r] Рестарт   [?] Закрыть", th["muted"]),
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
