import collections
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


def _blend_rgb(base, tint, alpha):
    return _lerp_rgb(base, tint, alpha)


# Braille dot bit-map for 2x4 acoustic sonar arcs (U+2800..U+28FF)
_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)

_DEFAULT_THEME = {
    "key": "abyssal",
    "name": "ABYSSAL BATHYSPHERE",
    "bg": (7, 10, 16),
    "bg2": (11, 16, 26),
    "panel": (13, 19, 30),
    "border": (46, 76, 108),
    "text": (232, 240, 248),
    "muted": (118, 140, 166),
    "accent": (84, 224, 248),
    "accent2": (255, 174, 74),
    "good": (95, 236, 168),
    "warn": (250, 198, 76),
    "bad": (246, 84, 106),
    "gold": (255, 224, 96),
}

_SENTINEL = object()


class Game:
    V2_KEYS = True
    TITLE = "DEPTH://000"
    CONTROLS = "[←→↑↓/WASD] Шаг/Бур · [Space/Enter] Факел · [c/1] Сонар · [r] Рестарт · [?] Легенда"

    MAP_W = 168
    MAP_H = 46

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
        self.dead = False
        self.death_cause = ""
        self.deltas = {}  # key -> [text, ttl, rgb]

        self._rebuild_palette()
        self._rebuild_bg()
        self._reset_run()

    def _rebuild_palette(self):
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        acc = th["accent"]
        acc2 = th["accent2"]
        self._esc_cache.clear()

        # Precompute 6 quantized rock & floor torchlight ramps for high RLE compression
        self._rock_lit_fg = tuple(_lerp_rgb((38, 46, 64), _lerp_rgb((158, 128, 96), acc2, 0.25), i / 5.0) for i in range(6))
        self._rock_lit_bg = tuple(_lerp_rgb(bg, _lerp_rgb((46, 32, 20), acc2, 0.16), i / 5.0) for i in range(6))
        self._floor_lit_bg = tuple(_lerp_rgb(bg, _lerp_rgb((66, 42, 20), acc2, 0.20), i / 5.0) for i in range(6))
        self._floor_lit_fg = tuple(_lerp_rgb((28, 36, 52), (124, 96, 66), i / 5.0) for i in range(6))
        self._mem_rock_fg = _lerp_rgb(bg2, acc, 0.30)
        self._mem_rock_bg = _lerp_rgb(bg, bg2, 0.65)
        self._mem_floor_bg = _lerp_rgb(bg, acc, 0.05)
        self._unexp_bg = bg
        self._unexp_fg = _lerp_rgb(bg, th["border"], 0.24)
        self._rubble_fg = tuple(_lerp_rgb((66, 54, 42), (218, 174, 114), i / 5.0) for i in range(6))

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
        if self.wide:
            self.panel_w = max(30, min(58, int(w * 0.27)))
            self.stage_x = 0
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        else:
            self.panel_w = 0
            self.stage_x = 0
            self.stage_w = w
            self.panel_x = w
        self.stage_y = 1
        self.stage_h = max(6, h - 2)
        # Inner viewport inside the stage border
        self.vx = self.stage_x + 1
        self.vy = self.stage_y + 1
        self.vw = max(10, self.stage_w - 2)
        self.vh = max(4, self.stage_h - 2)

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

        # Row 0 header backdrop & Row h-1 bottom rail backdrop
        for c in range(w):
            bg_m[0][c] = bg2
            bg_m[h - 1][c] = bg2

        # Main Stage Box Border (rows 1 .. h-2, cols 0 .. stage_w-1)
        sx0, sx1 = self.stage_x, self.stage_x + self.stage_w - 1
        sy0, sy1 = self.stage_y, self.stage_y + self.stage_h - 1
        ch[sy0][sx0], fg[sy0][sx0] = "╭", border
        ch[sy0][sx1], fg[sy0][sx1] = "╮", border
        ch[sy1][sx0], fg[sy1][sx0] = "╰", border
        ch[sy1][sx1], fg[sy1][sx1] = "╯", border
        for c in range(sx0 + 1, sx1):
            ch[sy0][c], fg[sy0][c] = "─", border
            ch[sy1][c], fg[sy1][c] = "─", border
        for r in range(sy0 + 1, sy1):
            ch[r][sx0], fg[r][sx0] = "│", border
            ch[r][sx1], fg[r][sx1] = "│", border

        # Subtle title badge embedded in top frame of Main Stage
        stage_lbl = " ABYSSAL EXCAVATION DECK "
        if len(stage_lbl) + 4 < self.stage_w:
            lx = sx0 + 2
            for i, c_ch in enumerate(stage_lbl):
                ch[sy0][lx + i] = c_ch
                fg[sy0][lx + i] = accent
                bg_m[sy0][lx + i] = bg2

        # Right Telemetry Panel Box (when wide)
        if self.wide:
            px0, px1 = self.panel_x, w - 1
            for r in range(sy0, sy1 + 1):
                for c in range(px0, px1 + 1):
                    bg_m[r][c] = panel
            ch[sy0][px0], fg[sy0][px0] = "╭", border
            ch[sy0][px1], fg[sy0][px1] = "╮", border
            ch[sy1][px0], fg[sy1][px0] = "╰", border
            ch[sy1][px1], fg[sy1][px1] = "╯", border
            for c in range(px0 + 1, px1):
                ch[sy0][c], fg[sy0][c] = "─", border
                ch[sy1][c], fg[sy1][c] = "─", border
            for r in range(sy0 + 1, sy1):
                ch[r][px0], fg[r][px0] = "│", border
                ch[r][px1], fg[r][px1] = "│", border
            plbl = " BATHYSPHERE TELEMETRY "
            if len(plbl) + 3 < self.panel_w:
                for i, c_ch in enumerate(plbl):
                    ch[sy0][px0 + 2 + i] = c_ch
                    fg[sy0][px0 + 2 + i] = accent
                    bg_m[sy0][px0 + 2 + i] = bg2
            # Subtle panel depth scale ticks on right border
            for r in range(sy0 + 3, sy1 - 2, 4):
                ch[r][px1] = "┤"
                fg[r][px1] = muted

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _add_log(self, msg, kind="text"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _set_delta(self, key, txt, kind="gold"):
        self.deltas[key] = [txt, 1.35, kind]

    def _sight_radii(self):
        return 27.0, 11.0

    def _reset_run(self):
        self.depth = 1
        self.hp = 3
        self.max_hp = 3
        self.invuln_t = 0.0
        self.score = 0
        self.ore_count = 0
        self.kills = 0
        self.torches = 6
        self.max_torches = 12
        self.face = (1, 0)
        self.phys_t = 0.0
        self.bfs_t = 0.0
        self.sonar_boost_t = 0.0
        self.sonar_cd = 0.0
        self.dead = False
        self.death_cause = ""
        self.crash_timer = 0.0
        self.particles = []
        self.deltas = {}
        self.log_lines = []
        self._gen_cavern()
        self._add_log("Спуск -001m. Цель: люк [▼] справа!", "accent")
        self._add_log("В шаг на врага = бур; [Space] факел", "muted")

    def _update_rock_glyph(self, r, c):
        gh, gw = self.MAP_H, self.MAP_W
        if self.mat[r][c] != "#":
            self.rock_ch[r][c] = " "
            return
        above_open = r > 0 and self.mat[r - 1][c] != "#"
        below_open = r + 1 < gh and self.mat[r + 1][c] != "#"
        if below_open and not above_open:
            self.rock_ch[r][c] = "▀"
        elif above_open and not below_open:
            self.rock_ch[r][c] = "▄"
        else:
            # Stratified basalt bands
            self.rock_ch[r][c] = "▓" if ((r + (c // 7)) % 5 == 0) else "█"

    def _bfs_reachable(self, sr, sc):
        gh, gw = self.MAP_H, self.MAP_W
        mat = self.mat
        seen = set()
        seen.add((sr, sc))
        q = collections.deque([(sr, sc)])
        while q:
            r, c = q.popleft()
            for dr, dc in ((0, 1), (0, -1), (1, 0), (-1, 0)):
                nr, nc = r + dr, c + dc
                if 1 <= nr < gh - 1 and 1 <= nc < gw - 1 and (nr, nc) not in seen:
                    if mat[nr][nc] != "#":
                        seen.add((nr, nc))
                        q.append((nr, nc))
        return seen

    def _carve_disk(self, cy, cx, ry, rx):
        gh, gw = self.MAP_H, self.MAP_W
        mat = self.mat
        r0 = max(2, cy - ry)
        r1 = min(gh - 3, cy + ry)
        c0 = max(2, cx - rx)
        c1 = min(gw - 3, cx + rx)
        inv_rx = 1.0 / max(1.0, float(rx))
        inv_ry = 1.0 / max(1.0, float(ry))
        for rr in range(r0, r1 + 1):
            dy = (rr - cy) * inv_ry
            dy2 = dy * dy
            for cc in range(c0, c1 + 1):
                dx = (cc - cx) * inv_rx
                if dx * dx + dy2 <= 1.05:
                    mat[rr][cc] = "."

    def _carve_corridor(self, r0, c0, r1, c1, half_h=1):
        gh, gw = self.MAP_H, self.MAP_W
        r, c = r0, c0
        steps = 0
        while (r != r1 or c != c1) and steps < gw * 3:
            steps += 1
            for dr in range(-half_h, half_h + 1):
                nr = max(2, min(gh - 3, r + dr))
                self.mat[nr][c] = "."
                if c + 1 < gw - 2:
                    self.mat[nr][c + 1] = "."
            if c != c1 and (r == r1 or random.random() < 0.68):
                c += 1 if c1 > c else -1
            elif r != r1:
                r += 1 if r1 > r else -1
        for dr in range(-1, 2):
            for dc in range(-1, 2):
                nr = max(2, min(gh - 3, r1 + dr))
                nc = max(2, min(gw - 3, c1 + dc))
                self.mat[nr][nc] = "."

    def _gen_cavern(self):
        gh, gw = self.MAP_H, self.MAP_W
        self.mat = [["#"] * gw for _ in range(gh)]
        self.explored = [[False] * gw for _ in range(gh)]
        self.water = [[0.0] * gw for _ in range(gh)]
        self.methane = [[0.0] * gw for _ in range(gh)]
        self.fire = [[0.0] * gw for _ in range(gh)]
        self.steam = [[0.0] * gw for _ in range(gh)]
        self.fire_cells = set()
        self.steam_cells = set()
        self.water_cells = set()
        self.methane_cells = set()
        self.ores = set()
        self.crates = set()
        self.gas_vents = []
        self.water_drips = []

        # 1. Organic winding main, upper, and lower tunnels (NO barcode vertical cuts!)
        mid_r = gh // 2 + random.randint(-3, 3)
        up_r = max(5, gh // 4 + random.randint(-2, 2))
        lo_r = min(gh - 6, (gh * 3) // 4 + random.randint(-2, 2))
        for c in range(3, gw - 4):
            if c % 4 == 0:
                mid_r = max(8, min(gh - 9, mid_r + random.choice((-1, 0, 0, 1))))
            if c % 5 == 0:
                up_r = max(4, min(gh // 2 - 4, up_r + random.choice((-1, 0, 1))))
                lo_r = max(gh // 2 + 4, min(gh - 5, lo_r + random.choice((-1, 0, 1))))
            # Carve main winding cavern spine
            for dr in (-1, 0, 1):
                if 2 <= mid_r + dr < gh - 2:
                    self.mat[mid_r + dr][c] = "."
            # Carve upper & lower galleries over organic spans
            if 12 <= c <= gw - 12:
                self.mat[up_r][c] = "."
                self.mat[up_r + 1][c] = "."
                self.mat[lo_r][c] = "."
                self.mat[lo_r - 1][c] = "."

        # 2. Carve 10 organic domes & diagonal gallery connectors
        num_domes = 10
        dome_centers = []
        for di in range(num_domes):
            cx = int(gw * (0.10 + (di / float(num_domes)) * 0.80)) + random.randint(-4, 4)
            cx = max(9, min(gw - 10, cx))
            cy = random.randint(6, gh - 7)
            rx = random.randint(6, 11)
            ry = random.randint(3, 6)
            self._carve_disk(cy, cx, ry, rx)
            dome_centers.append((cy, cx))

        # Diagonal/curved organic links between neighboring domes and galleries
        for di in range(len(dome_centers) - 1):
            r0, c0 = dome_centers[di]
            r1, c1 = dome_centers[di + 1]
            self._carve_corridor(r0, c0, r1, c1, half_h=1)
        for di in range(0, len(dome_centers), 2):
            r0, c0 = dome_centers[di]
            target_r = up_r if r0 > gh // 2 else lo_r
            self._carve_corridor(r0, c0, target_r, min(gw - 8, c0 + random.randint(-6, 6)), half_h=1)

        # 3. Spawn chamber (left) & Descent Exit Shaft (right)
        self.pr = gh // 2
        self.pc = 5
        self._carve_disk(self.pr, self.pc + 1, 3, 5)

        self.exit_r = random.randint(gh // 4, (gh * 3) // 4)
        self.exit_c = gw - 7
        self._carve_disk(self.exit_r, self.exit_c, 3, 5)

        # Connect spawn & exit cleanly to nearest dome + GUARANTEE 100% BFS solvability!
        self._carve_corridor(self.pr, self.pc, dome_centers[0][0], dome_centers[0][1], half_h=1)
        self._carve_corridor(dome_centers[-1][0], dome_centers[-1][1], self.exit_r, self.exit_c, half_h=1)

        reachable = self._bfs_reachable(self.pr, self.pc)
        if (self.exit_r, self.exit_c) not in reachable:
            # Find closest reachable cell to exit and carve a guaranteed tunnel
            closest = min(reachable, key=lambda rc: abs(rc[0] - self.exit_r) + abs(rc[1] - self.exit_c))
            self._carve_corridor(closest[0], closest[1], self.exit_r, self.exit_c, half_h=1)
            reachable = self._bfs_reachable(self.pr, self.pc)

        # 4. Destructible rubble pockets (only on reachable cells, keeping spawn & exit clear)
        open_list = [
            (r, c) for (r, c) in reachable
            if abs(c - self.pc) + abs(r - self.pr) > 5 and abs(c - self.exit_c) + abs(r - self.exit_r) > 4
        ]
        random.shuffle(open_list)
        rubble_budget = 65
        for r, c in open_list:
            if rubble_budget <= 0:
                break
            # Prefer narrow choke walls for dramatic blasting/drilling
            wall_n = sum(1 for dr, dc in ((-1, 0), (1, 0), (0, -1), (0, 1)) if self.mat[r + dr][c + dc] == "#")
            if wall_n >= 1 and random.random() < 0.08:
                self.mat[r][c] = "▒"
                rubble_budget -= 1

        # Precompute rock face glyphs once!
        self.rock_ch = [[" "] * gw for _ in range(gh)]
        for r in range(gh):
            for c in range(gw):
                if self.mat[r][c] == "#":
                    self._update_rock_glyph(r, c)

        # 5. Seed Flowing Water Basins in lower depressions
        num_water = 5
        for wi in range(num_water):
            wc = int(gw * (0.18 + (wi / float(num_water)) * 0.66)) + random.randint(-4, 4)
            wc = max(12, min(gw - 12, wc))
            for dc in range(-5, 6):
                cc = wc + dc
                if 2 <= cc < gw - 2:
                    placed = 0
                    for rr in range(gh - 3, 2, -1):
                        if self.mat[rr][cc] == ".":
                            self.water[rr][cc] = random.uniform(0.62, 0.96)
                            self.water_cells.add((rr, cc))
                            placed += 1
                            if placed >= 2:
                                break
            top_open = next((rr for rr in range(2, gh - 2) if self.mat[rr][wc] == "."), None)
            if top_open is not None:
                self.water_drips.append((top_open, wc))

        # 6. Seed Rising Green Methane Pockets near cavern ceilings
        num_gas = 6 + min(4, self.depth // 2)
        for gi in range(num_gas):
            gc = int(gw * (0.14 + (gi / float(num_gas)) * 0.74)) + random.randint(-4, 4)
            gc = max(14, min(gw - 12, gc))
            for dc in range(-5, 6):
                cc = gc + dc
                if 2 <= cc < gw - 2:
                    placed = 0
                    for rr in range(2, gh - 2):
                        if self.mat[rr][cc] == ".":
                            self.methane[rr][cc] = random.uniform(0.58, 0.96)
                            self.methane_cells.add((rr, cc))
                            placed += 1
                            if placed >= 3:
                                break
            vent_r = next((rr for rr in range(gh - 3, 2, -1) if self.mat[rr][gc] == "."), None)
            if vent_r is not None:
                self.gas_vents.append((vent_r, gc))

        # 7. Seed Golden Ore Veins (◆) & Torch Supply Crates (▣) on reachable floor cells
        clean_open = [(r, c) for (r, c) in open_list if self.mat[r][c] == "."]
        ore_n = min(18, 12 + self.depth * 2)
        crate_n = 5
        idx = 0
        while len(self.ores) < ore_n and idx < len(clean_open):
            pos = clean_open[idx]
            idx += 1
            if pos not in self.water_cells:
                self.ores.add(pos)
        while len(self.crates) < crate_n and idx < len(clean_open):
            pos = clean_open[idx]
            idx += 1
            if pos not in self.ores and pos not in self.water_cells:
                self.crates.add(pos)

        # 8. Monsters prowling beyond spawn sightline: [r, c, hp, kind, step_cd]
        self.monsters = []
        mon_count = min(12, 5 + self.depth)
        mon_cands = [(r, c) for (r, c) in clean_open if c > 24 and (r, c) != (self.exit_r, self.exit_c)]
        random.shuffle(mon_cands)
        for mi in range(min(mon_count, len(mon_cands))):
            mr, mc = mon_cands[mi]
            kind = "stalker" if mi % 2 == 0 else "crawler"
            self.monsters.append([mr, mc, 2 if kind == "stalker" else 1, kind, random.uniform(0.5, 1.1)])

        self.torches_fly = []   # [x, y, vx, vy, ttl, prev_r, prev_c]
        self.torch_spots = []   # [r, c, ttl]
        self.bfs_queue = []
        self.shockwaves = []    # [mc, mr, rad, ttl, mttl, is_sonar]
        self.echoes = []        # [mr, mc, inten, ttl, mttl]
        # Initial bathysphere seismic scan maps surrounding geology on descent
        self._mark_explored(self.pr, self.pc, 56.0, 22.0)
        # Ensure at least one visible ore vein & gas/water feature near entry chamber!
        for r in range(max(2, self.pr - 6), min(gh - 2, self.pr + 7)):
            for c in range(self.pc + 6, min(gw - 4, self.pc + 20)):
                if self.mat[r][c] == "." and (r, c) not in self.ores and (r, c) not in self.crates:
                    if len(self.ores) < 20:
                        self.ores.add((r, c))
                        break
            else:
                continue
            break

    def _mark_explored(self, cr, cc, rx, ry):
        gh, gw = self.MAP_H, self.MAP_W
        r0 = max(0, int(cr - ry - 1))
        r1 = min(gh - 1, int(cr + ry + 1))
        c0 = max(0, int(cc - rx - 1))
        c1 = min(gw - 1, int(cc + rx + 1))
        inv_rx2 = 1.0 / (rx * rx)
        inv_ry2 = 1.0 / (ry * ry)
        exp = self.explored
        for rr in range(r0, r1 + 1):
            dy2 = (rr - cr) * (rr - cr) * inv_ry2
            er = exp[rr]
            for cc_i in range(c0, c1 + 1):
                dx2 = (cc_i - cc) * (cc_i - cc) * inv_rx2
                if dx2 + dy2 <= 1.05:
                    er[cc_i] = True

    def _sparks(self, mc, mr, count, rgb0, rgb1=(125, 45, 25)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.44)
            self.particles.append([
                float(mc) + random.uniform(-0.6, 0.6),
                float(mr) + random.uniform(-0.4, 0.4),
                random.uniform(-14.0, 14.0),
                random.uniform(-6.0, 6.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _in_sight(self, r, c):
        rx, ry = self._sight_radii()
        dx = (c - self.pc) / rx
        dy = (r - self.pr) / ry
        return (dx * dx + dy * dy) <= 1.0

    def _ignite_cell(self, r, c, from_blast=False):
        if not (0 <= r < self.MAP_H and 0 <= c < self.MAP_W):
            return
        if self.mat[r][c] == "#":
            return
        if self.mat[r][c] == "▒":
            self.mat[r][c] = "."
            self._sparks(c, r, 6, (255, 200, 110), (145, 75, 35))
        # Water dampens ignition and produces steam
        if self.water[r][c] > 0.35 and not from_blast:
            self.steam[r][c] = min(1.0, self.steam[r][c] + 0.75)
            self.steam_cells.add((r, c))
            self.water[r][c] *= 0.65
            return
        if self.methane[r][c] > 0.10 or from_blast:
            gas = self.methane[r][c]
            self.methane[r][c] = 0.0
            self.methane_cells.discard((r, c))
            self.fire[r][c] = max(self.fire[r][c], 0.90 + min(0.45, gas))
            self.fire_cells.add((r, c))
            if self.water[r][c] > 0.05:
                self.steam[r][c] = min(1.0, self.steam[r][c] + self.water[r][c])
                self.steam_cells.add((r, c))
                self.water[r][c] *= 0.25
            if gas > 0.12:
                self.bfs_queue.append((r, c))

    def _trigger_gas_explosion(self, r, c):
        self._ignite_cell(r, c, from_blast=True)
        for dr in (-1, 0, 1):
            for dc in (-1, 0, 1):
                nr, nc = r + dr, c + dc
                if 0 <= nr < self.MAP_H and 0 <= nc < self.MAP_W and self.methane[nr][nc] > 0.10:
                    self.bfs_queue.append((nr, nc))
        self.shockwaves.append([float(c), float(r), 1.0, 0.38, 0.38, False])
        self.hitstop_t = 0.045
        self._shake(0.24, 1.35)
        self.border_flash = 0.24
        self.border_flash_col = 208
        self._sparks(c, r, 16, (255, 245, 165), (255, 75, 25))
        self.sfx.play("boost")
        self._add_log("ВЗРЫВ МЕТАНА! Цепное воспламенение свода!", "warn")

    def _throw_torch(self):
        if self.torches <= 0:
            self.sfx.play("deflect")
            self.border_flash = 0.16
            self.border_flash_col = 196
            self._set_delta("torch", "ПУСТО!", "bad")
            self._add_log("Нет факелов! Найдите ящик [▣] или бейте буром!", "bad")
            return
        self.torches -= 1
        self._set_delta("torch", "-1", "warn")
        fx, fy = self.face
        if fx == 0 and fy == 0:
            fx = 1
        self.torches_fly.append([float(self.pc), float(self.pr), fx * 26.0, fy * 14.0, 0.44, self.pr, self.pc])
        self._sparks(self.pc, self.pr, 5, (255, 230, 120), (255, 95, 35))
        self.sfx.play("laser")
        for dr, dc in ((0, 0), (fy, fx), (-1, 0), (0, fx)):
            nr, nc = self.pr + dr, self.pc + dc
            if 0 <= nr < self.MAP_H and 0 <= nc < self.MAP_W and self.methane[nr][nc] > 0.16:
                self._trigger_gas_explosion(nr, nc)
                break

    def _ping_sonar(self):
        if self.sonar_cd > 0.05:
            self.sfx.play("deflect")
            self._add_log(f"Сонар перезаряжается ({self.sonar_cd:.1f}с)...", "muted")
            return
        self.sonar_boost_t = 2.2
        self.sonar_cd = 3.2
        self.shockwaves.append([float(self.pc), float(self.pr), 1.5, 0.50, 0.50, True])
        # Permanently map a wide sonar sweep radius into explored memory!
        self._mark_explored(self.pr, self.pc, 42.0, 19.0)
        for m in self.monsters:
            self.echoes.append([m[0], m[1], 1.0 if m[3] == "stalker" else 0.7, 2.2, 2.2])
        self.sfx.play("slowmo")
        self._add_log(f"СОНАР: обнаружено контактов: {len(self.monsters)}.", "accent")

    def _hurt_player(self, cause):
        self.hp -= 1
        self.invuln_t = 1.05
        self.hitstop_t = 0.050
        self._shake(0.24, 1.3)
        self.border_flash = 0.26
        self.border_flash_col = 196
        self._set_delta("hp", "-1 HP", "bad")
        self._sparks(self.pc, self.pr, 12, (255, 220, 165), (255, 45, 75))
        if self.hp <= 0:
            self.hp = 0
            self.dead = True
            self.death_cause = cause
            self.best = max(self.best, int(self.score))
            self.sfx.play("crash")
            self._add_log(f"КРУШЕНИЕ: {cause} ([r] Рестарт)", "bad")
        else:
            self.sfx.play("deflect")
            self._add_log(f"УДАР: {cause}! Осталось HP: {self.hp}", "bad")

    def _try_move(self, dr, dc):
        self.face = (dc, dr)
        nr, nc = self.pr + dr, self.pc + dc
        if not (0 <= nr < self.MAP_H and 0 <= nc < self.MAP_W):
            return False

        # Drill Melee Attack if stepping directly onto a monster!
        for m in self.monsters:
            if m[0] == nr and m[1] == nc:
                m[2] -= 1
                self.hitstop_t = 0.032
                self._shake(0.12, 0.7)
                self._sparks(nc, nr, 9, (255, 235, 130), (255, 95, 65))
                self.sfx.play("slash")
                # Knockback 1 tile if open
                kr, kc = nr + dr, nc + dc
                if 1 <= kr < self.MAP_H - 1 and 1 <= kc < self.MAP_W - 1 and self.mat[kr][kc] == ".":
                    if not any(om is not m and om[0] == kr and om[1] == kc for om in self.monsters):
                        m[0], m[1] = kr, kc
                m_name = "Сталкера" if m[3] == "stalker" else "Ползуна"
                if m[2] <= 0:
                    pts = 110 if m[3] == "stalker" else 80
                    self.score += pts
                    self.kills += 1
                    self.best = max(self.best, int(self.score))
                    self._set_delta("score", f"+{pts}", "gold")
                    self._add_log(f"БУР уничтожил {m_name}! +{pts} очк.", "good")
                    self.monsters.remove(m)
                else:
                    self._add_log(f"Удар буром по {m_name}! (HP: {m[2]})", "warn")
                return True

        if self.mat[nr][nc] == "#":
            return False
        if self.mat[nr][nc] == "▒":
            self.mat[nr][nc] = "."
            self._sparks(nc, nr, 7, (225, 195, 140), (105, 80, 52))
            self.sfx.play("slash")
            self._add_log("Завал [▒] пробит буром.", "muted")
            return True

        self.pr, self.pc = nr, nc
        rx, ry = self._sight_radii()
        self._mark_explored(nr, nc, rx, ry)

        if (nr, nc) in self.ores:
            self.ores.remove((nr, nc))
            self.ore_count += 1
            self.score += 65
            self.best = max(self.best, int(self.score))
            self._sparks(nc, nr, 8, (255, 238, 120), (215, 135, 35))
            self.sfx.play("coin")
            self._set_delta("ore", "+1 ◆", "gold")
            self._set_delta("score", "+65", "gold")
            self._add_log(f"Добыта золотая жила [◆]! +65 очк. (всего {self.ore_count})", "gold")

        if (nr, nc) in self.crates:
            self.crates.remove((nr, nc))
            gain = min(3, self.max_torches - self.torches)
            self.torches = min(self.max_torches, self.torches + 3)
            self.score += 30
            self.best = max(self.best, int(self.score))
            self._sparks(nc, nr, 9, (255, 215, 105), (95, 235, 255))
            self.sfx.play("coin")
            self._set_delta("torch", f"+{max(1, gain)}", "good")
            self._add_log(f"Ящик снабжения [▣]: +{max(0, gain)} факела (запас {self.torches}/{self.max_torches}).", "good")

        if (nr, nc) == (self.exit_r, self.exit_c):
            self.depth += 1
            pts = 180 + self.depth * 45
            self.score += pts
            self.best = max(self.best, int(self.score))
            if self.hp < self.max_hp:
                self.hp += 1
                self._set_delta("hp", "+1 HP", "good")
            self.torches = min(self.max_torches, self.torches + 3)
            self._set_delta("torch", "+3", "good")
            self._set_delta("score", f"+{pts}", "gold")
            self.border_flash = 0.24
            self.border_flash_col = 51
            self.sfx.play("win")
            self._gen_cavern()
            self._add_log(f"СПУСК НА -{self.depth:03d}m! +{pts} очк., +3 факела.", "accent")
            return True

        return True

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

        if action == "left":
            self._try_move(0, -1)
        elif action == "right":
            self._try_move(0, 1)
        elif action in ("up", "jump"):
            self._try_move(-1, 0)
        elif action == "down":
            self._try_move(1, 0)
        elif action in ("space", "enter", "action"):
            self._throw_torch()
        elif action in ("slow", "1"):
            self._ping_sonar()

    def _step_physics(self):
        gh, gw = self.MAP_H, self.MAP_W
        mat = self.mat
        water = self.water
        methane = self.methane
        fire = self.fire

        for dr, dc in self.water_drips:
            if mat[dr][dc] == ".":
                water[dr][dc] = min(1.0, water[dr][dc] + 0.05)
                self.water_cells.add((dr, dc))
        for gr, gc in self.gas_vents:
            if mat[gr][gc] == "." and fire[gr][gc] <= 0.05:
                methane[gr][gc] = min(0.96, methane[gr][gc] + 0.05)
                self.methane_cells.add((gr, gc))

        # Sparse flowing Blue Water (gravity down, then lateral equalize) + fire extinguishing!
        next_w = set()
        for r, c in sorted(self.water_cells, reverse=True):
            amt = water[r][c]
            if amt < 0.04 or mat[r][c] != ".":
                water[r][c] = 0.0
                continue
            # Water extinguishes adjacent/local fire & creates steam!
            if fire[r][c] > 0.05:
                fire[r][c] = max(0.0, fire[r][c] - 0.55)
                self.steam[r][c] = min(1.0, self.steam[r][c] + 0.65)
                self.steam_cells.add((r, c))
                amt *= 0.65
                water[r][c] = amt
            if r + 1 < gh - 1 and mat[r + 1][c] == "." and water[r + 1][c] < 0.96:
                flow = min(amt, (1.0 - water[r + 1][c]) * 0.72)
                water[r][c] -= flow
                water[r + 1][c] += flow
                next_w.add((r + 1, c))
            else:
                for dc in (-1, 1):
                    nc = c + dc
                    if 1 <= nc < gw - 1 and mat[r][nc] == "." and water[r][nc] + 0.05 < water[r][c]:
                        flow = (water[r][c] - water[r][nc]) * 0.28
                        water[r][c] -= flow
                        water[r][nc] += flow
                        next_w.add((r, nc))
            if water[r][c] >= 0.04:
                next_w.add((r, c))
        self.water_cells = next_w

        # Sparse rising Green Methane (buoyancy upward, ceiling spread)
        next_m = set()
        for r, c in sorted(self.methane_cells):
            amt = methane[r][c]
            if amt < 0.04 or mat[r][c] != ".":
                methane[r][c] = 0.0
                continue
            if r - 1 >= 1 and mat[r - 1][c] == "." and methane[r - 1][c] < 0.94:
                rise = min(amt * 0.55, (0.96 - methane[r - 1][c]) * 0.65)
                methane[r][c] -= rise
                methane[r - 1][c] += rise
                next_m.add((r - 1, c))
            else:
                for dc in (-1, 1):
                    nc = c + dc
                    if 1 <= nc < gw - 1 and mat[r][nc] == "." and methane[r][nc] + 0.06 < methane[r][c]:
                        diff = (methane[r][c] - methane[r][nc]) * 0.22
                        methane[r][c] -= diff
                        methane[r][nc] += diff
                        next_m.add((r, nc))
            if methane[r][c] >= 0.04:
                next_m.add((r, c))
        self.methane_cells = next_m

    def _step_bfs_fire(self):
        if not self.bfs_queue:
            return
        next_q = []
        gh, gw = self.MAP_H, self.MAP_W
        seen = set()
        for r, c in self.bfs_queue:
            for dr, dc in ((-1, 0), (1, 0), (0, -1), (0, 1)):
                nr, nc = r + dr, c + dc
                if not (1 <= nr < gh - 1 and 1 <= nc < gw - 1) or (nr, nc) in seen:
                    continue
                seen.add((nr, nc))
                if self.mat[nr][nc] == "▒":
                    self.mat[nr][nc] = "."
                    self._sparks(nc, nr, 5, (255, 215, 120), (165, 75, 25))
                elif self.mat[nr][nc] == "." and self.methane[nr][nc] > 0.10:
                    self.methane[nr][nc] = 0.0
                    self.methane_cells.discard((nr, nc))
                    if self.water[nr][nc] > 0.45:
                        self.steam[nr][nc] = min(1.0, self.steam[nr][nc] + 0.85)
                        self.steam_cells.add((nr, nc))
                        self.water[nr][nc] *= 0.40
                        continue
                    self.fire[nr][nc] = 1.0
                    self.fire_cells.add((nr, nc))
                    next_q.append((nr, nc))
                    self._sparks(nc, nr, 2, (255, 235, 135), (255, 65, 20))
        self.bfs_queue = next_q

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        # Decay stat delta tags
        for k in list(self.deltas.keys()):
            self.deltas[k][1] -= dt
            if self.deltas[k][1] <= 0.0:
                del self.deltas[k]

        if self.show_help or self.dead:
            return

        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.sonar_boost_t = max(0.0, self.sonar_boost_t - dt)
        self.sonar_cd = max(0.0, self.sonar_cd - dt)

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.shockwaves = [
            [s[0], s[1], s[2] + dt * (34.0 if s[5] else 26.0), s[3] - dt, s[4], s[5]]
            for s in self.shockwaves if s[3] - dt > 0.0
        ]
        self.echoes = [
            [e[0], e[1], e[2], e[3] - dt, e[4]]
            for e in self.echoes if e[3] - dt > 0.0
        ]
        self.torch_spots = [
            [ts[0], ts[1], ts[2] - dt]
            for ts in self.torch_spots if ts[2] - dt > 0.0
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0 and 0 <= p[0] < self.MAP_W and 0 <= p[1] < self.MAP_H
        ]

        # Decay sparse fire & steam sets
        if self.fire_cells:
            rem_f = set()
            for r, c in self.fire_cells:
                nv = self.fire[r][c] - dt * 1.35
                if nv > 0.04:
                    self.fire[r][c] = nv
                    rem_f.add((r, c))
                else:
                    self.fire[r][c] = 0.0
            self.fire_cells = rem_f
        if self.steam_cells:
            rem_s = set()
            for r, c in self.steam_cells:
                nv = self.steam[r][c] - dt * 0.90
                if nv > 0.05:
                    self.steam[r][c] = nv
                    rem_s.add((r, c))
                else:
                    self.steam[r][c] = 0.0
            self.steam_cells = rem_s

        self.phys_t += dt
        if self.phys_t >= 0.16:
            self.phys_t = 0.0
            self._step_physics()

        self.bfs_t += dt
        if self.bfs_t >= 0.055:
            self.bfs_t = 0.0
            self._step_bfs_fire()

        # Flying torches: drop into PREVIOUS open cell if hitting solid rock!
        kept_tf = []
        for tf in self.torches_fly:
            prev_r, prev_c = tf[5], tf[6]
            tf[0] += tf[2] * dt
            tf[1] += tf[3] * dt
            tf[4] -= dt
            tc, tr = int(round(tf[0])), int(round(tf[1]))
            if not (0 <= tr < self.MAP_H and 0 <= tc < self.MAP_W) or self.mat[tr][tc] == "#":
                # Land cleanly in last open tile instead of embedding in wall!
                if self.water[prev_r][prev_c] > 0.45:
                    self.steam[prev_r][prev_c] = 1.0
                    self.steam_cells.add((prev_r, prev_c))
                    self._add_log("Факел погас в воде с облаком пара!", "accent")
                else:
                    self.torch_spots.append([prev_r, prev_c, 6.0])
                    self._mark_explored(prev_r, prev_c, 10.5, 4.2)
                continue
            tf[5], tf[6] = tr, tc

            ignited = False
            for dr, dc in ((0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)):
                nr, nc = tr + dr, tc + dc
                if 0 <= nr < self.MAP_H and 0 <= nc < self.MAP_W and self.methane[nr][nc] > 0.14:
                    self._trigger_gas_explosion(nr, nc)
                    ignited = True
                    break
            if ignited:
                continue

            hit_m = False
            for m in self.monsters:
                if abs(m[1] - tc) <= 1 and abs(m[0] - tr) <= 1:
                    m[2] -= 1
                    self._sparks(m[1], m[0], 8, (255, 225, 115), (255, 65, 35))
                    self.sfx.play("slash")
                    self._add_log("Факел поджёг тварь в темноте!", "warn")
                    hit_m = True
                    break
            if hit_m or tf[4] <= 0.0:
                if self.water[tr][tc] > 0.45:
                    self.steam[tr][tc] = 1.0
                    self.steam_cells.add((tr, tc))
                    self._add_log("Факел упал в воду и зашипел!", "accent")
                else:
                    self.torch_spots.append([tr, tc, 6.0])
                    self._mark_explored(tr, tc, 10.5, 4.2)
                continue
            kept_tf.append(tf)
        self.torches_fly = kept_tf

        # Monsters: fire kills, water slowdown, STRICTLY orthogonal moves!
        alive_m = []
        blast_kills = 0
        for m in self.monsters:
            mr, mc = m[0], m[1]
            if self.fire[mr][mc] > 0.22:
                m[2] -= 2
            if m[2] <= 0:
                blast_kills += 1
                pts = 125 if m[3] == "stalker" else 90
                self.score += pts
                self.kills += 1
                self.best = max(self.best, int(self.score))
                self._sparks(mc, mr, 12, (255, 240, 140), (255, 75, 45))
                self.sfx.play("win")
                self._set_delta("score", f"+{pts}", "gold")
                self._add_log(f"Тварь сожжена взрывом! +{pts} очк.", "gold")
                continue

            m[4] -= dt
            if m[4] <= 0.0:
                in_water = self.water[mr][mc] > 0.25
                base_cd = 0.72 if m[3] == "stalker" else 0.96
                m[4] = base_cd * (1.80 if in_water else 1.0)
                if not self._in_sight(mr, mc):
                    self.echoes.append([mr, mc, 1.0 if m[3] == "stalker" else 0.65, 1.4, 1.4])

                dist_p = abs(mc - self.pc) + abs(mr - self.pr) * 2
                if dist_p < 24:
                    dr = 0 if mr == self.pr else (1 if self.pr > mr else -1)
                    dc = 0 if mc == self.pc else (1 if self.pc > mc else -1)
                    # Strictly ORTHOGONAL candidates only!
                    if abs(mc - self.pc) >= abs(mr - self.pr) * 2:
                        cands = [(0, dc), (dr, 0)]
                    else:
                        cands = [(dr, 0), (0, dc)]
                    cands = [x for x in cands if x != (0, 0)]
                else:
                    cands = [random.choice(((0, -1), (0, 1), (-1, 0), (1, 0)))]

                for dr, dc in cands:
                    nr, nc = mr + dr, mc + dc
                    if 1 <= nr < self.MAP_H - 1 and 1 <= nc < self.MAP_W - 1:
                        if self.mat[nr][nc] == "." and self.fire[nr][nc] < 0.20:
                            m[0], m[1] = nr, nc
                            break

            if m[0] == self.pr and m[1] == self.pc and self.invuln_t <= 0.0:
                m_lbl = "Сталкер [Ψ]" if m[3] == "stalker" else "Ползун [M]"
                self._hurt_player(f"Атака {m_lbl} на -{self.depth:03d}m")
                if self.dead:
                    return
            alive_m.append(m)

        if blast_kills >= 2:
            self.score += 150
            self.best = max(self.best, int(self.score))
            self._set_delta("score", "+150 CHAIN!", "gold")
            self._add_log("ЦЕПНОЙ ВЗРЫВ! Бонус +150 очк.!", "gold")
        self.monsters = alive_m

        # Standing in active fire damages player slightly
        if self.fire[self.pr][self.pc] > 0.55 and self.invuln_t <= 0.0:
            self._hurt_player(f"Ожог в метановом пожаре на -{self.depth:03d}m")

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

        vx, vy, vw, vh = self.vx, self.vy, self.vw, self.vh

        # Smooth camera viewport clamping inside logical cavern MAP_W x MAP_H
        if vw >= self.MAP_W:
            cam_c = 0
            off_c = (vw - self.MAP_W) // 2
            draw_w = self.MAP_W
        else:
            cam_c = max(0, min(self.MAP_W - vw, self.pc - vw // 2))
            off_c = 0
            draw_w = vw

        if vh >= self.MAP_H:
            cam_r = 0
            off_r = (vh - self.MAP_H) // 2
            draw_h = self.MAP_H
        else:
            cam_r = max(0, min(self.MAP_H - vh, self.pr - vh // 2))
            off_r = 0
            draw_h = vh

        def put_ui(r, c, ch, fg_c, bg_c=None):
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

        # Fast bounded light-level map ONLY around active light emitters (NO O(w*h) sqrt!)
        rx, ry = self._sight_radii()
        flicker = 0.91 + 0.09 * math.sin(self.t * 14.0)
        light = {}  # (mr, mc) -> int level 1..5

        def stamp_light(cr, cc, lrx, lry, boost=1.0):
            r0 = max(cam_r, int(cr - lry))
            r1 = min(cam_r + draw_h - 1, int(cr + lry))
            c0 = max(cam_c, int(cc - lrx))
            c1 = min(cam_c + draw_w - 1, int(cc + lrx))
            if r0 > r1 or c0 > c1:
                return
            inv_rx2 = 1.0 / max(1.0, lrx * lrx)
            inv_ry2 = 1.0 / max(1.0, lry * lry)
            for rr in range(r0, r1 + 1):
                dy2 = (rr - cr) * (rr - cr) * inv_ry2
                for cc_i in range(c0, c1 + 1):
                    d2 = dy2 + (cc_i - cc) * (cc_i - cc) * inv_rx2
                    if d2 < 1.0:
                        lv = int((1.0 - d2) * 5.4 * boost)
                        if lv > 5:
                            lv = 5
                        if lv > 0:
                            prev = light.get((rr, cc_i), 0)
                            if lv > prev:
                                light[(rr, cc_i)] = lv

        stamp_light(self.pr, self.pc, rx, ry, flicker)
        # Directional Bathysphere headlamp beam extending along facing vector!
        fx_b, fy_b = self.face
        stamp_light(self.pr + fy_b * 5, self.pc + fx_b * 12, 16.0, 6.2, 0.78 * flicker)
        for tr, tc, ttl in self.torch_spots:
            stamp_light(tr, tc, 10.0, 4.4, min(1.0, ttl * 0.6))
        for tf in self.torches_fly:
            stamp_light(int(round(tf[1])), int(round(tf[0])), 6.5, 3.0, 1.0)
        for fr, fc in self.fire_cells:
            stamp_light(fr, fc, 5.5, 2.6, 1.0)
        stamp_light(self.exit_r, self.exit_c, 6.0, 3.0, 0.85)

        # Render Cavern Viewport
        mat = self.mat
        rock_ch = self.rock_ch
        explored = self.explored
        water = self.water
        methane = self.methane
        fire = self.fire
        steam = self.steam
        rock_l_fg = self._rock_lit_fg
        rock_l_bg = self._rock_lit_bg
        flr_l_bg = self._floor_lit_bg
        flr_l_fg = self._floor_lit_fg
        rub_fg = self._rubble_fg
        mem_r_fg = self._mem_rock_fg
        mem_r_bg = self._mem_rock_bg
        mem_f_bg = self._mem_floor_bg
        unexp_bg = self._unexp_bg
        unexp_fg = self._unexp_fg
        sonar_on = self.sonar_boost_t > 0.0
        wave_tick = int(self.t * 5.0)
        pulse = 0.5 + 0.5 * math.sin(self.t * 7.0)

        fire_hi = (255, 240, 165)
        fire_lo = (255, 95, 32)
        fire_bg = (72, 24, 10)
        gas_hi = (115, 255, 152)
        gas_lo = (36, 145, 72)
        gas_bg = (10, 36, 20)
        wat_hi = (102, 226, 255)
        wat_lo = (32, 106, 185)
        wat_bg = (9, 26, 48)
        stm_fg = (202, 224, 242)
        ore_hi = th["gold"]
        ore_lo = (145, 110, 38)
        crate_hi = (118, 246, 214)
        exit_fg = (128, 255, 232) if pulse > 0.4 else th["accent"]
        exit_bg = (12, 46, 52)

        for dr in range(draw_h):
            mr = cam_r + dr
            sr = vy + off_r + dr + sh_y
            if not (vy <= sr < vy + vh):
                continue
            cr = chars[sr]
            fr_row = fgs[sr]
            br_row = bgs[sr]
            mat_r = mat[mr]
            rch_r = rock_ch[mr]
            exp_r = explored[mr]
            wat_r = water[mr]
            met_r = methane[mr]
            fir_r = fire[mr]
            stm_r = steam[mr]

            for dc in range(draw_w):
                mc = cam_c + dc
                sc = vx + off_c + dc + sh_x
                if not (vx <= sc < vx + vw):
                    continue
                lv = light.get((mr, mc), 0)
                if sonar_on and lv < 2:
                    lv = 2
                cell = mat_r[mc]

                if lv > 0:
                    if cell == "#":
                        cr[sc] = rch_r[mc]
                        fr_row[sc] = rock_l_fg[lv]
                        br_row[sc] = rock_l_bg[lv]
                    elif cell == "▒":
                        cr[sc] = "▒"
                        fr_row[sc] = rub_fg[lv]
                        br_row[sc] = flr_l_bg[lv]
                    else:
                        fv = fir_r[mc]
                        if fv > 0.08:
                            cr[sc] = "▓" if fv > 0.6 else ("✦" if (mc + wave_tick) % 2 == 0 else "░")
                            fr_row[sc] = fire_hi if fv > 0.55 else fire_lo
                            br_row[sc] = fire_bg
                        elif met_r[mc] > 0.14:
                            mv = met_r[mc]
                            cr[sc] = "░" if mv > 0.55 else ("°" if (mc + wave_tick) % 2 == 0 else "·")
                            fr_row[sc] = gas_hi if mv > 0.50 else gas_lo
                            br_row[sc] = gas_bg
                        elif wat_r[mc] > 0.10:
                            wv = wat_r[mc]
                            cr[sc] = "▄" if wv > 0.62 else ("≈" if (mc + wave_tick) % 2 == 0 else "~")
                            fr_row[sc] = wat_hi if wv > 0.45 else wat_lo
                            br_row[sc] = wat_bg
                        elif stm_r[mc] > 0.12:
                            cr[sc] = "⠐" if (mc + wave_tick) % 2 == 0 else "⠂"
                            fr_row[sc] = stm_fg
                            br_row[sc] = flr_l_bg[lv]
                        else:
                            cr[sc] = "·" if ((mr + mc) % 5 == 0 and lv >= 2) else " "
                            fr_row[sc] = flr_l_fg[lv]
                            br_row[sc] = flr_l_bg[lv]
                elif exp_r[mc]:
                    # Explored Fog-of-War Memory (cool sonar terrain silhouette!)
                    if cell == "#":
                        cr[sc] = rch_r[mc]
                        fr_row[sc] = mem_r_fg
                        br_row[sc] = mem_r_bg
                    elif cell == "▒":
                        cr[sc] = "▒"
                        fr_row[sc] = (72, 68, 86)
                        br_row[sc] = mem_f_bg
                    else:
                        cr[sc] = " "
                        br_row[sc] = mem_f_bg
                else:
                    # Deep unexplored abyssal basalt strata (quiet atmospheric darkness, NOT loud ░ wall!)
                    if (mr % 6 == 0 and (mc + mr * 3) % 11 == 0):
                        cr[sc] = "·"
                        fr_row[sc] = unexp_fg
                    br_row[sc] = unexp_bg

        def map_to_screen(mr, mc):
            sc = vx + off_c + (mc - cam_c) + sh_x
            sr = vy + off_r + (mr - cam_r) + sh_y
            return sr, sc

        # Ores, Torch Crates & Descent Exit Hatch
        for or_r, or_c in self.ores:
            lv = light.get((or_r, or_c), 0)
            if lv > 0 or self.explored[or_r][or_c] or sonar_on:
                sr, sc = map_to_screen(or_r, or_c)
                if vy <= sr < vy + vh and vx <= sc < vx + vw:
                    chars[sr][sc] = "◆"
                    fgs[sr][sc] = ore_hi if (lv > 0 or sonar_on) else ore_lo

        for cr_r, cr_c in self.crates:
            lv = light.get((cr_r, cr_c), 0)
            if lv > 0 or self.explored[cr_r][cr_c] or sonar_on:
                sr, sc = map_to_screen(cr_r, cr_c)
                if vy <= sr < vy + vh and vx <= sc < vx + vw:
                    chars[sr][sc] = "▣"
                    fgs[sr][sc] = crate_hi if (lv > 0 or sonar_on) else (56, 118, 110)

        # Exit Hatch ▼ (always visible as a faint sonar beacon once close or mapped, glowing when lit!)
        esr, esc = map_to_screen(self.exit_r, self.exit_c)
        if vy <= esr < vy + vh and vx <= esc < vx + vw:
            chars[esr][esc] = "▼"
            fgs[esr][esc] = exit_fg
            bgs[esr][esc] = exit_bg

        # Lit Landed Torches
        for tr, tc, ttl in self.torch_spots:
            sr, sc = map_to_screen(tr, tc)
            if vy <= sr < vy + vh and vx <= sc < vx + vw:
                chars[sr][sc] = "✦" if int(self.t * 10) % 2 == 0 else "✧"
                fgs[sr][sc] = (255, 224, 110)

        # Expanding Shockwave & Sonar Rings (never overwrite solid rock or player!)
        for ox, oy, rad, ttl, mttl, is_sonar in self.shockwaves:
            sf = ttl / max(0.01, mttl)
            scol = _lerp_rgb(th["accent"], (220, 250, 255), sf) if is_sonar else _lerp_rgb((255, 110, 45), (255, 245, 175), sf)
            steps = 34
            for ai in range(steps):
                a = 2.0 * math.pi * ai / steps
                mc = int(round(ox + rad * math.cos(a)))
                mr = int(round(oy + rad * 0.45 * math.sin(a)))
                if 0 <= mr < self.MAP_H and 0 <= mc < self.MAP_W and self.mat[mr][mc] != "#":
                    if (mr, mc) != (self.pr, self.pc):
                        sr, sc = map_to_screen(mr, mc)
                        if vy <= sr < vy + vh and vx <= sc < vx + vw:
                            chars[sr][sc] = "○" if sf > 0.45 else "·"
                            fgs[sr][sc] = scol

        # Clean Braille Acoustic Sonar Arcs on OUTER perimeter halo (NEVER overlapping @ or walls!)
        ring_c = rx * 0.88
        ring_r = ry * 0.86
        braille_mask = {}
        for mr, mc, inten, ttl, mttl in self.echoes:
            ef = ttl / max(0.01, mttl)
            ang = math.atan2((mr - self.pr) * 2.1, (mc - self.pc))
            arc_col = _lerp_rgb((62, 108, 195), (175, 245, 255) if inten < 0.85 else (255, 138, 228), ef)
            for da in (-0.34, -0.17, 0.0, 0.17, 0.34):
                a = ang + da
                ac = int(round(self.pc + ring_c * math.cos(a)))
                ar = int(round(self.pr + ring_r * math.sin(a)))
                if 0 <= ar < self.MAP_H and 0 <= ac < self.MAP_W and (ar, ac) != (self.pr, self.pc):
                    sr, sc = map_to_screen(ar, ac)
                    if vy <= sr < vy + vh and vx <= sc < vx + vw:
                        if abs(da) < 0.04:
                            chars[sr][sc] = "≈" if inten >= 0.85 else "~"
                            fgs[sr][sc] = arc_col
                        else:
                            ca, sa = abs(math.cos(a)), abs(math.sin(a))
                            if sa > ca * 1.15:
                                by = 0 if math.sin(a) < 0 else 3
                                mask = _BRAILLE_BITS[by][0] | _BRAILLE_BITS[by][1]
                            elif ca > sa * 1.15:
                                bx = 1 if math.cos(a) >= 0 else 0
                                mask = _BRAILLE_BITS[0][bx] | _BRAILLE_BITS[1][bx] | _BRAILLE_BITS[2][bx] | _BRAILLE_BITS[3][bx]
                            else:
                                bx = 1 if math.cos(a) >= 0 else 0
                                by = 0 if math.sin(a) < 0 else 2
                                mask = _BRAILLE_BITS[by][bx] | _BRAILLE_BITS[by + 1][bx] | _BRAILLE_BITS[by][1 - bx]
                            prev = braille_mask.get((sr, sc))
                            braille_mask[(sr, sc)] = ((prev[0] | mask) if prev else mask, arc_col)
        for (sr, sc), (mask, acol) in braille_mask.items():
            chars[sr][sc] = chr(0x2800 + mask)
            fgs[sr][sc] = acol

        # Visible Monsters
        for mr, mc, mhp, kind, _ in self.monsters:
            if (mr, mc) in light or sonar_on or self.fire[mr][mc] > 0.1:
                sr, sc = map_to_screen(mr, mc)
                if vy <= sr < vy + vh and vx <= sc < vx + vw:
                    chars[sr][sc] = "Ψ" if kind == "stalker" else "M"
                    fgs[sr][sc] = (255, 102, 148) if kind == "stalker" else (255, 152, 92)
                    bgs[sr][sc] = (54, 14, 28)

        # Flying Torches & Sparks
        for tf in self.torches_fly:
            sr, sc = map_to_screen(int(round(tf[1])), int(round(tf[0])))
            if vy <= sr < vy + vh and vx <= sc < vx + vw:
                chars[sr][sc] = "✦"
                fgs[sr][sc] = (255, 250, 185)
        for px, py, _, _, ch_p, ttl, mttl, rgb0, rgb1 in self.particles:
            sr, sc = map_to_screen(int(round(py)), int(round(px)))
            if vy <= sr < vy + vh and vx <= sc < vx + vw:
                chars[sr][sc] = ch_p
                fgs[sr][sc] = _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # Visible Facing Indicator adjacent to Player @ (solves blind torch throw!)
        fx, fy = self.face
        aim_r, aim_c = self.pr + fy, self.pc + fx
        aim_ch = {(1, 0): "▸", (-1, 0): "◂", (0, -1): "▴", (0, 1): "▾"}.get((fx, fy), "▸")
        if 0 <= aim_r < self.MAP_H and 0 <= aim_c < self.MAP_W and self.mat[aim_r][aim_c] != "#":
            asr, asc = map_to_screen(aim_r, aim_c)
            if vy <= asr < vy + vh and vx <= asc < vx + vw and chars[asr][asc] in (" ", "·"):
                chars[asr][asc] = aim_ch
                fgs[asr][asc] = th["accent2"] if self.torches > 0 else th["bad"]

        # Player @
        psr, psc = map_to_screen(self.pr, self.pc)
        if vy <= psr < vy + vh and vx <= psc < vx + vw:
            p_col = (255, 248, 212) if (self.invuln_t <= 0 or int(self.t * 16) % 2 == 0) else th["bad"]
            chars[psr][psc] = "@" if not self.dead else "✕"
            fgs[psr][psc] = p_col
            bgs[psr][psc] = (64, 42, 18) if not self.dead else (85, 16, 26)

        # === RIGHT BATHYSPHERE TELEMETRY PANEL & LIVE DEPTH RADAR (when wide) ===
        gas_pct = min(99, int((len(self.methane_cells) / max(1.0, self.MAP_W * self.MAP_H * 0.06)) * 100.0))
        if self.wide:
            px0 = self.panel_x + 2
            pw_in = self.panel_w - 4
            p_max = self.panel_x + self.panel_w - 1
            ry_cur = self.stage_y + 1

            # 1. LIVE DEPTH RADAR (scaled minimap of the entire cavern!)
            radar_h = min(11, max(5, (self.stage_h - 18) // 2 + 5))
            radar_w = max(14, pw_in)
            put_str(ry_cur, px0, f"DEPTH RADAR [-{self.depth:03d}m]", th["accent"], max_c=p_max)
            ry_cur += 1
            radar_bg = th["bg"]
            for rr in range(radar_h):
                if ry_cur + rr >= h - 2:
                    break
                mr_lo = int((rr * self.MAP_H) / radar_h)
                mr_hi = max(mr_lo + 1, int(((rr + 1) * self.MAP_H) / radar_h))
                for cc in range(radar_w):
                    mc_lo = int((cc * self.MAP_W) / radar_w)
                    mc_hi = max(mc_lo + 1, int(((cc + 1) * self.MAP_W) / radar_w))
                    # Sample center cell for speed
                    mr_s = (mr_lo + mr_hi) // 2
                    mc_s = (mc_lo + mc_hi) // 2
                    if self.explored[mr_s][mc_s] or sonar_on:
                        if self.mat[mr_s][mc_s] == "#":
                            put_ui(ry_cur + rr, px0 + cc, "░", th["border"], radar_bg)
                        else:
                            put_ui(ry_cur + rr, px0 + cc, "·", th["muted"], radar_bg)
                    else:
                        put_ui(ry_cur + rr, px0 + cc, " ", th["muted"], radar_bg)

            # Overlay methane, exit, monsters (if sonar), and player on Radar
            for gr, gc in self.gas_vents:
                if self.explored[gr][gc] or sonar_on:
                    rc = int((gc * radar_w) / self.MAP_W)
                    rr = int((gr * radar_h) / self.MAP_H)
                    put_ui(ry_cur + min(radar_h - 1, rr), px0 + min(radar_w - 1, rc), "°", (75, 225, 115), radar_bg)
            for mr, mc, _, _, _ in self.monsters:
                if sonar_on or self._in_sight(mr, mc):
                    rc = int((mc * radar_w) / self.MAP_W)
                    rr = int((mr * radar_h) / self.MAP_H)
                    put_ui(ry_cur + min(radar_h - 1, rr), px0 + min(radar_w - 1, rc), "!", th["bad"], radar_bg)
            er_m = int((self.exit_r * radar_h) / self.MAP_H)
            ec_m = int((self.exit_c * radar_w) / self.MAP_W)
            put_ui(ry_cur + min(radar_h - 1, er_m), px0 + min(radar_w - 1, ec_m), "▼", exit_fg, radar_bg)
            pr_m = int((self.pr * radar_h) / self.MAP_H)
            pc_m = int((self.pc * radar_w) / self.MAP_W)
            put_ui(ry_cur + min(radar_h - 1, pr_m), px0 + min(radar_w - 1, pc_m), "@", th["gold"], radar_bg)

            ry_cur += radar_h
            put_str(ry_cur, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry_cur += 1

            # 2. INSTRUMENTS & LIVE DELTA FLASHES
            def d_tag(key):
                d = self.deltas.get(key)
                return f" {d[0]}" if d else ""

            hearts = ("♥" * self.hp) + ("·" * (self.max_hp - self.hp))
            put_str(ry_cur, px0, f"HULL   {hearts}{d_tag('hp')}", th["bad"] if self.hp <= 1 else th["good"], max_c=p_max)
            ry_cur += 1
            t_bars = int(round((self.torches / float(self.max_torches)) * 8))
            t_col = th["bad"] if self.torches == 0 else (th["warn"] if self.torches <= 2 else th["accent2"])
            put_str(ry_cur, px0, f"TORCH  {'█' * t_bars}{'░' * (8 - t_bars)} {self.torches:2d}/{self.max_torches}{d_tag('torch')}", t_col, max_c=p_max)
            ry_cur += 1
            put_str(ry_cur, px0, f"ORE    ◆ {self.ore_count:2d}  KILLS {self.kills:2d}{d_tag('ore')}", th["gold"], max_c=p_max)
            ry_cur += 1
            put_str(ry_cur, px0, f"SCORE  {int(self.score):05d} (BEST {self.best}){d_tag('score')}", th["text"], max_c=p_max)
            ry_cur += 1
            s_lbl = "ACTIVE!" if self.sonar_boost_t > 0 else ("READY [c]" if self.sonar_cd <= 0.05 else f"CD {self.sonar_cd:.1f}s")
            put_str(ry_cur, px0, f"SONAR  {s_lbl:<11s} CH4:{gas_pct:2d}%", th["accent"] if self.sonar_cd <= 0.05 else th["muted"], max_c=p_max)
            ry_cur += 1
            put_str(ry_cur, px0, f"AIM    {aim_ch}  EXIT dist:{abs(self.exit_c - self.pc):3d}m", th["accent2"], max_c=p_max)
            ry_cur += 1
            put_str(ry_cur, px0, "─" * pw_in, th["border"], max_c=p_max)
            ry_cur += 1

            # 3. PERSISTENT DIVE LOG (up to 8 color-coded lines)
            put_str(ry_cur, px0, "DIVE LOG:", th["accent"], max_c=p_max)
            ry_cur += 1
            legend_reserve = 6 if (h - 3 - ry_cur) >= 12 else 0
            avail_log = max(1, (h - 3 - legend_reserve) - ry_cur)
            for msg, kind in self.log_lines[-min(8, avail_log):]:
                if ry_cur >= h - 2 - legend_reserve:
                    break
                lcol = th.get(kind, th["text"])
                put_str(ry_cur, px0, f"▸ {msg}"[:pw_in], lcol, max_c=p_max)
                ry_cur += 1
            if legend_reserve > 0:
                ly0 = h - 2 - legend_reserve
                put_str(ly0, px0, "─" * pw_in, th["border"], max_c=p_max)
                put_str(ly0 + 1, px0, "SYMBOLS ([?] full):", th["accent"], max_c=p_max)
                put_str(ly0 + 2, px0, "@▸ Бур/Прицел  ▼ Спуск  ▒ Завал"[:pw_in], th["text"], max_c=p_max)
                put_str(ly0 + 3, px0, "◆ Руда (+65)   ▣ Ящик (+3 факела)"[:pw_in], th["gold"], max_c=p_max)
                put_str(ly0 + 4, px0, "°░ Метан (БУМ) ≈▄ Вода (тушит)"[:pw_in], th["good"], max_c=p_max)
                put_str(ly0 + 5, px0, "Ψ Сталкер      M Ползун"[:pw_in], th["bad"], max_c=p_max)

        # === TOP HUD BAR (Row 0) ===
        hearts = ("♥" * self.hp) + ("·" * (self.max_hp - self.hp))
        left_h = f" DEPTH://000  {hearts}  -{self.depth:03d}m  ✦{self.torches}/{self.max_torches}  ◆{self.ore_count}  CH4:{gas_pct:2d}%"
        right_h = f"SCORE {int(self.score):05d} · BEST {self.best} · [?] Help "
        put_str(0, 0, left_h[: max(1, w - len(right_h) - 1)], th["accent"], th["bg2"])
        rx_h = max(len(left_h) + 1, w - len(right_h))
        put_str(0, rx_h, right_h[: max(0, w - rx_h)], th["gold"], th["bg2"])

        # === BOTTOM INTEGRATED STATUS & DEPTH PROGRESS RAIL (Row h - 1, strictly rows == h!) ===
        last_msg, last_kind = self.log_lines[-1] if self.log_lines else ("Готов к спуску.", "muted")
        prog_w = max(8, min(26, w // 5))
        pos_f = int(round((self.pc / max(1, self.MAP_W - 1)) * prog_w))
        p_bar = ("━" * min(prog_w, pos_f + 1)) + ("─" * max(0, prog_w - pos_f - 1))
        rail_l = f" {p_bar}▼ "
        put_str(h - 1, 0, rail_l, th["accent2"], th["bg2"])
        hint_r = " [r] Рестарт · [?] Легенда "
        mid_avail = max(0, w - len(rail_l) - len(hint_r))
        if mid_avail > 4:
            put_str(h - 1, len(rail_l), last_msg[:mid_avail], th.get(last_kind, th["text"]), th["bg2"])
        put_str(h - 1, max(len(rail_l), w - len(hint_r)), hint_r[:w], th["muted"], th["bg2"])

        # === DEATH OVERLAY (clean non-silent summary, NO forced auto-reset!) ===
        if self.dead:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "BATHYSPHERE CRUSHED",
                [
                    (self.death_cause, th["bad"]),
                    ("", th["text"]),
                    (f"Глубина: -{self.depth:03d}m   Руда: ◆{self.ore_count}   Убито: {self.kills}", th["gold"]),
                    (f"Счёт: {int(self.score)}   Рекорд: {self.best}", th["accent"]),
                    ("", th["text"]),
                    ("[Space / Enter / r] — Новое погружение", th["good"]),
                ],
                border_col=th["bad"],
            )

        # === [?] HELP & SYMBOL LEGEND OVERLAY ===
        if self.show_help:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "DEPTH://000 — ЛЕГЕНДА И УПРАВЛЕНИЕ",
                [
                    ("Цель: доберитесь до спуска [▼], добывая руду [◆] и подрывая метан!", th["accent"]),
                    ("", th["text"]),
                    ("@  Батискаф   ▸◂▴▾ Прицел броска   ▼  Спуск глубже (+HP, +3 факела)", th["gold"]),
                    ("◆  Золотая жила (+65)   ▣  Ящик с факелами (+3)   ▒  Хрупкий завал", th["good"]),
                    ("°░ Метан (взрывается от факела!)   ≈▄ Вода (тушит огонь, тормозит врагов)", th["accent2"]),
                    ("Ψ  Сталкер (2 HP)   M  Ползун (1 HP)   ≈⣿ Брайль-эхо врагов за светом", th["bad"]),
                    ("", th["text"]),
                    ("[←→↑↓/WASD] Шаг / удар буром по врагу или завалу [▒]", th["text"]),
                    ("[Space/Enter] Бросить факел по прицелу   [c/1] Акустический сонар", th["text"]),
                    ("[r] Мгновенный рестарт   [?] / [Esc] Закрыть справку", th["muted"]),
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
