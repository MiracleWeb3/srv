import copy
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


_DEFAULT_THEME = {
    "key": "temporal",
    "name": "TEMPORAL CITADEL",
    "bg": (8, 10, 19),
    "bg2": (12, 16, 29),
    "panel": (15, 20, 35),
    "border": (56, 84, 128),
    "text": (236, 244, 255),
    "muted": (122, 146, 182),
    "accent": (78, 234, 255),
    "accent2": (246, 98, 236),
    "good": (102, 245, 168),
    "warn": (252, 202, 78),
    "bad": (248, 84, 106),
    "gold": (255, 224, 96),
}

_BRANCH_COLORS = (
    (82, 232, 255),   # b1 cyan
    (168, 138, 255),  # b2 violet
    (255, 196, 88),   # b3 amber
    (110, 245, 205),  # b4 mint
)

_SENTINEL = object()

# 7 handcrafted 13x5 Git-DAG Temporal Citadel chambers (all verified solvable!)
# '#' wall, '.' floor, 'S' spawn, 'P' plate 1 (->G), 'G' gate 1, 'Q' plate 2 (->H), 'H' gate 2, 'V' vault gem
LEVELS = [
    {
        "name": "DUAL PLATE",
        "ram": 1,
        "par": 12,
        "hint": "Встаньте на плиту P1 -> [Space] checkout -> пройдите ворота G1!",
        "grid": [
            "#############",
            "#S....#.....#",
            "#..P..G..V..#",
            "#.....#.....#",
            "#############",
        ],
        "drones": [],
    },
    {
        "name": "MERGE CONFLICT",
        "ram": 2,
        "par": 14,
        "hint": "Встретьте клона [◈] рядом с дроном [◉] -> взрыв CONFLICT (радиус 3)!",
        "grid": [
            "#############",
            "#.....#.....#",
            "#S....#..V..#",
            "#.....#.....#",
            "#############",
        ],
        "open_cells": [(2, 6)],
        "drones": [[(2, 7), (2, 6), (2, 7), (2, 8)]],
    },
    {
        "name": "TWIN LOCKS",
        "ram": 2,
        "par": 18,
        "hint": "Два клона держат P1 и P2 -> пройдите обе двери G1 и G2 к [◆]!",
        "grid": [
            "#############",
            "#..P#..Q#...#",
            "#S..G...H.V.#",
            "#...#...#...#",
            "#############",
        ],
        "drones": [],
    },
    {
        "name": "SENTINEL HALL",
        "ram": 2,
        "par": 17,
        "hint": "Клон 1 держит P1 -> Клон 2 подрывает дрона-патрульного парадоксом!",
        "grid": [
            "#############",
            "#S..#.......#",
            "#.P.G....V..#",
            "#...#.......#",
            "#############",
        ],
        "drones": [[(1, 7), (2, 7), (3, 7), (2, 7)]],
    },
    {
        "name": "PARADOX VAULT",
        "ram": 2,
        "par": 19,
        "hint": "Клон 1 открывает G1, Клон 2 создаёт пространственный разлом у [◉]!",
        "grid": [
            "#############",
            "#S..#..#....#",
            "#.P.G.....V.#",
            "#...#..#....#",
            "#############",
        ],
        "drones": [[(2, 7), (2, 8), (2, 7), (2, 8)]],
    },
    {
        "name": "CROSSFIRE LOCK",
        "ram": 2,
        "par": 22,
        "hint": "Синхронизируйте обход патруля по таймлайну и откройте ворота G1!",
        "grid": [
            "#############",
            "#S...#P.....#",
            "#....#...#G##",
            "#.......#V..#",
            "#############",
        ],
        "drones": [[(3, 5), (3, 6), (3, 7), (3, 6)]],
    },
    {
        "name": "QUANTUM GAUNTLET",
        "ram": 3,
        "par": 24,
        "hint": "3 слота RAM: два замка P1/P2 и страж у Хранилища [◆]!",
        "grid": [
            "#############",
            "#S.P#..Q#...#",
            "#...G...H.V.#",
            "#...#...#...#",
            "#############",
        ],
        "drones": [[(1, 9), (2, 9), (3, 9), (2, 9)]],
    },
]


class Game:
    V2_KEYS = True
    TITLE = "CHRONO-DIFF"
    CONTROLS = "[←→↑↓/WASD] Ход · [Space/Enter] Checkout · [z] Отмена · [c] Ждать · [0] Reset · [1-7] Комн. · [r] Рестарт · [?]"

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

        self.lvl_idx = 0
        self.clears = 0
        self.streak = 0
        self.integrity = 3
        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []
        self.deltas = {}

        self._rebuild_palette()
        self._rebuild_bg()
        self._load_level(0)

    def _rebuild_palette(self):
        th = self.theme
        self._esc_cache.clear()
        self._wall_bg = _lerp_rgb(th["bg2"], th["border"], 0.22)
        self._wall_fg = _lerp_rgb(th["border"], th["text"], 0.22)
        self._floor_bg = th["bg"]
        self._floor_alt = _lerp_rgb(th["bg"], th["bg2"], 0.55)
        self._floor_dot = _lerp_rgb(th["bg"], th["border"], 0.35)
        self._gate1_open_bg = _lerp_rgb(th["bg"], th["good"], 0.16)
        self._gate1_lock_bg = _lerp_rgb(th["bg"], th["bad"], 0.22)
        self._gate2_lock_bg = _lerp_rgb(th["bg"], th["warn"], 0.22)
        self._plate_on_bg = _lerp_rgb(th["bg"], th["good"], 0.22)
        self._plate_off_bg = _lerp_rgb(th["bg"], th["gold"], 0.16)
        self._rift_bg = _lerp_rgb(th["bg"], th["accent2"], 0.30)
        self._patrol_bg = _lerp_rgb(th["bg"], th["bad"], 0.12)
        self._next_drone_bg = _lerp_rgb(th["bg"], th["bad"], 0.26)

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

        # Bottom timeline height scales gracefully with screen height
        if h >= 44:
            self.tl_h = 12
        elif h >= 30:
            self.tl_h = 9
        elif h >= 19:
            self.tl_h = 5
        else:
            self.tl_h = 0

        self.top_h = max(8, (h - 2) - self.tl_h)
        if self.wide:
            self.panel_w = max(36, min(72, int(w * 0.32)))
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        elif w >= 72:
            self.panel_w = 24
            self.stage_w = w - self.panel_w
            self.panel_x = self.stage_w
        else:
            self.panel_w = 0
            self.stage_w = w
            self.panel_x = w

        self.stage_x = 0
        self.stage_y = 1
        self.tl_y = 1 + self.top_h

        # Dynamically compute cell_w & cell_h to genuinely FILL the Tactical Citadel stage!
        inner_w = max(13, self.stage_w - 6)
        inner_h = max(5, self.top_h - 4)
        self.cell_w = max(2, min(11, inner_w // 13))
        self.cell_h = max(1, min(6, inner_h // 5))
        self.grid_px_w = 13 * self.cell_w
        self.grid_px_h = 5 * self.cell_h
        # Center the Citadel inside the stage cleanly
        self.gx0 = self.stage_x + max(2, (self.stage_w - self.grid_px_w) // 2)
        self.gy0 = self.stage_y + max(1, (self.top_h - self.grid_px_h) // 2)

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

        # Zone 1: Top-Left Tactical Citadel Box
        draw_box(self.stage_x, self.stage_y, self.stage_w, self.top_h, " TEMPORAL CITADEL · TACTICAL GRID ", bg)

        # Subtle coordinate axis headers around centered Citadel (when space permits)
        if self.gy0 > self.stage_y + 1:
            for c in range(13):
                cx = self.gx0 + c * self.cell_w + self.cell_w // 2
                if self.stage_x + 1 < cx < self.stage_x + self.stage_w - 1:
                    ch[self.gy0 - 1][cx] = chr(ord("A") + c)
                    fg[self.gy0 - 1][cx] = muted
        if self.gx0 > self.stage_x + 2:
            for r in range(5):
                ry = self.gy0 + r * self.cell_h + self.cell_h // 2
                if self.stage_y < ry < self.stage_y + self.top_h - 1:
                    ch[ry][self.gx0 - 2] = str(r + 1)
                    fg[ry][self.gx0 - 2] = muted

        # Zone 2: Top-Right Git-DAG & Inspector Box
        if self.panel_w > 0:
            plbl = " GIT-DAG INSPECTOR & LOG " if self.panel_w >= 30 else " GIT INSPECTOR "
            draw_box(self.panel_x, self.stage_y, self.panel_w, self.top_h, plbl, panel)

        # Zone 3: Full-Width Bottom Multi-Track Timeline Box
        if self.tl_h >= 4:
            draw_box(0, self.tl_y, w, self.tl_h, " SYNCHRONIZED TIMELINE & BRANCH SCRUBBER ", panel)

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _add_log(self, msg, kind="text"):
        self.log_lines.append((msg, kind))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _set_delta(self, key, txt, kind="gold"):
        self.deltas[key] = [txt, 1.4, kind]

    def _cell_center(self, r, c):
        return (self.gx0 + c * self.cell_w + self.cell_w // 2, self.gy0 + r * self.cell_h + self.cell_h // 2)

    def _load_level(self, idx):
        self.lvl_idx = idx % len(LEVELS)
        spec = LEVELS[self.lvl_idx]
        self.lvl_name = spec["name"]
        self.ram_max = spec["ram"]
        self.par_turns = spec["par"]
        self.lvl_hint = spec["hint"]

        self.grid = [list(row) for row in spec["grid"]]
        for r, c in spec.get("open_cells", []):
            self.grid[r][c] = "."

        self.spawn = (1, 1)
        self.plates1 = set()
        self.plates2 = set()
        self.gates1 = set()
        self.gates2 = set()
        self.vault = (2, 10)
        for r in range(5):
            for c in range(13):
                ch = self.grid[r][c]
                if ch == "S":
                    self.spawn = (r, c)
                    self.grid[r][c] = "."
                elif ch == "P":
                    self.plates1.add((r, c))
                elif ch == "Q":
                    self.plates2.add((r, c))
                elif ch == "G":
                    self.gates1.add((r, c))
                elif ch == "H":
                    self.gates2.add((r, c))
                elif ch == "V":
                    self.vault = (r, c)

        self.drone_paths = [list(p) for p in spec.get("drones", [])]
        self.drones_alive = [True] * len(self.drone_paths)
        self.conflicts = set()

        # Unique sequential commit hashes starting from c00 (fixes duplicate c01 bug!)
        self.branch_id = 1
        self.commit_seq = 0
        self.turn = 0
        self.total_moves = 0
        self.player = self.spawn
        self.cur_path = [self.spawn]
        self.phantoms = []
        self.commits_log = [("c00", "b1", "init chamber")]
        self.commit_seq = 1
        self.undo_stack = []
        self.state = "PLAYING"  # PLAYING | CLEAR | PARADOX_FAIL
        self.state_t = 0.0
        self.fail_reason = ""
        self.particles = []
        self._update_gates()
        self._add_log(f"Камера {self.lvl_idx + 1}: {self.lvl_name} (PAR {self.par_turns}T)", "accent")
        self._add_log(self.lvl_hint, "muted")

    def _save_undo(self):
        snap = (
            self.turn,
            self.total_moves,
            self.player,
            list(self.cur_path),
            copy.deepcopy(self.phantoms),
            list(self.drones_alive),
            set(self.conflicts),
            self.branch_id,
            self.commit_seq,
            list(self.commits_log),
            self.state,
            self.fail_reason,
        )
        self.undo_stack.append(snap)
        if len(self.undo_stack) > 80:
            self.undo_stack.pop(0)

    def _undo(self):
        if not self.undo_stack:
            self.sfx.play("deflect")
            self._add_log("Нечего отменять (начало ветки T=00).", "muted")
            return
        (
            self.turn,
            self.total_moves,
            self.player,
            self.cur_path,
            self.phantoms,
            self.drones_alive,
            self.conflicts,
            self.branch_id,
            self.commit_seq,
            self.commits_log,
            self.state,
            self.fail_reason,
        ) = self.undo_stack.pop()
        self.state = "PLAYING"
        self.fail_reason = ""
        self._update_gates()
        self.sfx.play("select")
        self._add_log(f"Undo -> T={self.turn:02d} (ветка b{self.branch_id})", "accent")

    def _phantom_pos(self, ph, tick):
        if not ph["alive"]:
            return None
        path = ph["path"]
        if not path:
            return None
        return path[min(tick, len(path) - 1)]

    def _drone_pos(self, di, tick):
        if not self.drones_alive[di]:
            return None
        p = self.drone_paths[di]
        return p[tick % len(p)]

    def _update_gates(self):
        occ = {self.player}
        for ph in self.phantoms:
            pos = self._phantom_pos(ph, self.turn)
            if pos is not None:
                occ.add(pos)
        self.gate1_open = bool(self.plates1 & occ) if self.plates1 else True
        self.gate2_open = bool(self.plates2 & occ) if self.plates2 else True

    def _sparks(self, r, c, count, rgb0, rgb1=(75, 115, 240)):
        cx, cy = self._cell_center(r, c)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.44)
            self.particles.append([
                float(cx) + random.uniform(-1.0, 1.0),
                float(cy) + random.uniform(-0.5, 0.5),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.0, 5.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _git_reset_hard(self):
        if not self.phantoms and self.turn == 0 and not self.conflicts:
            self.sfx.play("deflect")
            self._add_log("Ветка уже чиста (T=00).", "muted")
            return
        self._save_undo()
        self.phantoms.clear()
        self.conflicts.clear()
        self.drones_alive = [True] * len(self.drone_paths)
        self.turn = 0
        self.player = self.spawn
        self.cur_path = [self.spawn]
        self.state = "PLAYING"
        self._update_gates()
        h_id = f"r{self.commit_seq:02x}"
        self.commit_seq += 1
        self.commits_log.append((h_id, f"b{self.branch_id}", "reset --hard"))
        if len(self.commits_log) > 10:
            self.commits_log.pop(0)
        self.sfx.play("slowmo")
        self._add_log("git reset --hard: клоны очищены ([z] отмена).", "warn")

    def _git_checkout(self):
        # FIX: Double-Space on spawn NEVER silently wipes all branches!
        if len(self.cur_path) <= 1:
            self.sfx.play("deflect")
            self._add_log("Вы на старте! Сделайте шаг перед checkout ([0] reset).", "warn")
            return

        self._save_undo()
        h_id = f"c{self.commit_seq:02x}"
        self.commit_seq += 1
        end_pos = self.cur_path[-1]
        if end_pos in self.plates1:
            note = "hold P1 -> G1"
        elif end_pos in self.plates2:
            note = "hold P2 -> G2"
        else:
            note = f"park {chr(65 + end_pos[1])}{end_pos[0] + 1}"

        ph = {
            "branch": self.branch_id,
            "hash": h_id,
            "path": list(self.cur_path),
            "alive": True,
            "conflict_t": None,
        }
        self.phantoms.append(ph)
        evicted = None
        if len(self.phantoms) > self.ram_max:
            evicted = self.phantoms.pop(0)

        self.branch_id += 1
        self.turn = 0
        self.player = self.spawn
        self.cur_path = [self.spawn]
        self.commits_log.append((h_id, f"b{ph['branch']}", note))
        if len(self.commits_log) > 10:
            self.commits_log.pop(0)

        self._update_gates()
        self._sparks(*self.spawn, 12, (120, 250, 255), (55, 115, 240))
        self.border_flash = 0.22
        self.border_flash_col = 51
        self.sfx.play("slowmo")
        ev_s = f" (вытеснен b{evicted['branch']})" if evicted else ""
        self._add_log(f"checkout -b b{self.branch_id} | клон ◈{h_id} ({len(self.phantoms)}/{self.ram_max}){ev_s}", "accent")

    def _trigger_conflict(self, r, c, ph):
        ph["alive"] = False
        ph["conflict_t"] = self.turn
        self.conflicts.add((r, c))
        self.hitstop_t = 0.050
        self.shake_t = 0.26
        self.shake_mag = 1.35
        self.border_flash = 0.30
        self.border_flash_col = 201
        self._sparks(r, c, 20, (255, 235, 140), (245, 65, 230))
        killed = 0
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos is not None and (abs(dpos[0] - r) + abs(dpos[1] - c)) <= 3:
                self.drones_alive[di] = False
                killed += 1
                self._sparks(*dpos, 16, (255, 165, 95), (255, 45, 85))
        h_id = f"x{self.commit_seq:02x}"
        self.commit_seq += 1
        self.commits_log.append((h_id, f"b{self.branch_id}", "CONFLICT blast!" if killed else "CONFLICT rift"))
        if len(self.commits_log) > 10:
            self.commits_log.pop(0)
        if killed > 0:
            self.score += 150
            self.best = max(self.best, int(self.score))
            self._set_delta("score", "+150 BLAST!", "accent2")
            self._add_log("<<<< CONFLICT >>>> ДРОН УНИЧТОЖЕН (+150)!", "accent2")
        else:
            self.score += 40
            self.best = max(self.best, int(self.score))
            self._set_delta("score", "+40 RIFT", "accent2")
            self._add_log("<<<< CONFLICT >>>> Создан пространственный разлом!", "accent2")
        self.sfx.play("laser")

    def _step_turn(self, action):
        dr, dc = 0, 0
        if action == "left":
            dc = -1
        elif action == "right":
            dc = 1
        elif action in ("up", "jump"):
            dr = -1
        elif action == "down":
            dr = 1

        next_turn = self.turn + 1
        ph_occ = set()
        for ph in self.phantoms:
            pos = self._phantom_pos(ph, next_turn)
            if pos is not None:
                ph_occ.add(pos)
        g1_open = bool(self.plates1 & (ph_occ | {self.player})) if self.plates1 else True
        g2_open = bool(self.plates2 & (ph_occ | {self.player})) if self.plates2 else True

        nr = self.player[0] + dr
        nc = self.player[1] + dc
        if action == "slow":
            nr, nc = self.player
        elif 0 <= nr < 5 and 0 <= nc < 13:
            cell = self.grid[nr][nc]
            if cell == "#":
                self.sfx.play("deflect")
                return
            if cell == "G" and not g1_open:
                self.sfx.play("deflect")
                self._add_log("Ворота G1 заперты! Поставьте клона [◈] на плиту P1!", "warn")
                return
            if cell == "H" and not g2_open:
                self.sfx.play("deflect")
                self._add_log("Ворота G2 заперты! Поставьте клона [◈] на плиту P2!", "warn")
                return
        else:
            return

        self._save_undo()
        self.turn = next_turn
        self.total_moves += 1
        self.player = (nr, nc)
        self.cur_path.append(self.player)
        self._update_gates()
        self.sfx.play("select")

        # Phantom collision -> MERGE CONFLICT explosion!
        if self.turn >= 1 and self.player != self.spawn:
            for ph in self.phantoms:
                ppos = self._phantom_pos(ph, self.turn)
                if ppos == self.player:
                    self._trigger_conflict(nr, nc, ph)
                    break

        # Permanent conflict rifts zap any drone entering or adjacent
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos is not None:
                for cr, cc in self.conflicts:
                    if abs(dpos[0] - cr) + abs(dpos[1] - cc) <= 1:
                        self.drones_alive[di] = False
                        self._sparks(*dpos, 14, (255, 180, 120), (245, 40, 120))
                        self.sfx.play("slash")
                        self._add_log("Разлом [✕] испепелил патрульного дрона!", "accent2")
                        break

        # Drone contact check
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos == self.player:
                self.hitstop_t = 0.050
                self.shake_t = 0.25
                self.shake_mag = 1.3
                self.border_flash = 0.30
                self.border_flash_col = 196
                self._sparks(*self.player, 16, (255, 225, 145), (255, 35, 70))
                self.streak = 0
                self.integrity = max(0, self.integrity - 1)
                self._set_delta("hp", "-1 HP", "bad")
                self.sfx.play("crash")
                self.state = "PARADOX_FAIL"
                self.state_t = 0.0
                if self.integrity <= 0:
                    self.fail_reason = "Целостность времени 0/3! [Space] Новая попытка или [z] Отмена"
                else:
                    self.fail_reason = f"Перехват дроном в {chr(65 + nc)}{nr + 1} на T={self.turn:02d}! [z] Отмена · [Space] Заново"
                self._add_log(f"ПЕРЕХВАТ ДРОНОМ ({chr(65 + nc)}{nr + 1})! [z] Undo или [Space] Retry", "bad")
                return

        # Vault Gem reached -> Chamber Clear!
        if self.player == self.vault:
            self.state = "CLEAR"
            self.state_t = 0.0
            self.clears += 1
            under_par = self.total_moves <= self.par_turns + 6
            self.streak = min(5, self.streak + 1) if under_par else 1
            base_bonus = max(120, 320 - self.turn * 8)
            bonus = base_bonus * self.streak
            self.score += bonus
            self.best = max(self.best, int(self.score))
            self._set_delta("score", f"+{bonus} x{self.streak}", "good")
            self.sfx.play("win")
            self._sparks(*self.vault, 22, (255, 245, 145), (75, 250, 175))
            self.border_flash = 0.30
            self.border_flash_col = 82
            h_id = f"m{self.commit_seq:02x}"
            self.commit_seq += 1
            self.commits_log.append((h_id, "main", f"MERGE +{bonus}"))
            if len(self.commits_log) > 10:
                self.commits_log.pop(0)
            self._add_log(f"MERGE COMPLETE! +{bonus} очк. (x{self.streak}) · [Space] Далее", "good")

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
            if self.integrity <= 0:
                self.integrity = 3
            self._load_level(self.lvl_idx)
            self.sfx.play("select")
            return
        if action in ("1", "2", "3", "4", "5", "6", "7"):
            idx = int(action) - 1
            if idx < len(LEVELS):
                self._load_level(idx)
                self.sfx.play("select")
            return

        # Allow Undo even from PARADOX_FAIL!
        if action == "action":
            self._undo()
            return
        if action == "0":
            self._git_reset_hard()
            return

        if self.state != "PLAYING":
            if action in ("space", "enter"):
                if self.state == "CLEAR":
                    self._load_level(self.lvl_idx + 1)
                else:
                    if self.integrity <= 0:
                        self.integrity = 3
                        self.score = 0
                        self.clears = 0
                    self._load_level(self.lvl_idx)
                self.sfx.play("select")
            return

        if action in ("space", "enter"):
            self._git_checkout()
        elif action in ("left", "right", "up", "jump", "down", "slow"):
            self._step_turn(action)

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

        if self.show_help:
            return
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0
        ]
        # NO forced auto-clear at 1.35s! Player advances on [Space]/[Enter] or undoes with [z]!
        if self.state != "PLAYING":
            self.state_t += dt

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

        pulse = 0.5 + 0.5 * math.sin(self.t * 7.5)
        cw, ch_h = self.cell_w, self.cell_h

        # Build directional ghost-clone replay trail map: pos -> (arrow_ch, branch_col, tick)
        ghost_trails = {}
        phantom_positions = {}
        for ph in self.phantoms:
            if not ph["alive"]:
                continue
            bcol = _BRANCH_COLORS[(ph["branch"] - 1) % len(_BRANCH_COLORS)]
            path = ph["path"]
            for ti, pos in enumerate(path):
                if ti + 1 < len(path):
                    nr, nc = path[ti + 1]
                    dr, dc = nr - pos[0], nc - pos[1]
                    arr = {(0, 1): "→", (0, -1): "←", (-1, 0): "↑", (1, 0): "↓"}.get((dr, dc), "·")
                else:
                    arr = "╧" if (pos in self.plates1 or pos in self.plates2) else "◎"
                ghost_trails[pos] = (arr, bcol, ti)
            ppos = self._phantom_pos(ph, self.turn)
            if ppos is not None:
                phantom_positions[ppos] = ph

        # Drone patrol paths, current positions, AND T+1 next-tick preview!
        patrol_cells = set()
        drone_now = {}
        drone_next = {}
        for di, dpath in enumerate(self.drone_paths):
            if not self.drones_alive[di]:
                continue
            for pt in dpath:
                patrol_cells.add(pt)
            cur_p = self._drone_pos(di, self.turn)
            nxt_p = self._drone_pos(di, self.turn + 1)
            if cur_p is not None:
                drone_now[cur_p] = (di, nxt_p)
            if nxt_p is not None:
                drone_next[nxt_p] = di

        # Paradox Conflict Blast Preview: highlight 3-cell radius when approaching any ghost clone!
        conflict_preview = set()
        for ppos, ph in phantom_positions.items():
            if ppos != self.spawn and (abs(ppos[0] - self.player[0]) + abs(ppos[1] - self.player[1])) <= 2:
                for rr in range(5):
                    for cc in range(13):
                        if self.grid[rr][cc] != "#" and (abs(rr - ppos[0]) + abs(cc - ppos[1])) <= 3:
                            conflict_preview.add((rr, cc))

        # === ZONE 1: TACTICAL CITADEL GRID ===
        for r in range(5):
            for c in range(13):
                sx = self.gx0 + c * cw + sh_x
                sy = self.gy0 + r * ch_h + sh_y
                cell = self.grid[r][c]
                pos = (r, c)
                cx = sx + cw // 2
                cy = sy + ch_h // 2

                if cell == "#":
                    # Clean architectural citadel masonry walls
                    for dy in range(ch_h):
                        for dx in range(cw):
                            is_edge = (dy == 0 or dy == ch_h - 1 or dx == 0 or dx == cw - 1)
                            wch = "▓" if is_edge else "▒"
                            put(sy + dy, sx + dx, wch, self._wall_fg, self._wall_bg)
                    continue

                # Determine tile background
                if pos in self.conflicts:
                    tile_bg = self._rift_bg
                elif cell == "G":
                    tile_bg = self._gate1_open_bg if self.gate1_open else self._gate1_lock_bg
                elif cell == "H":
                    tile_bg = self._gate1_open_bg if self.gate2_open else self._gate2_lock_bg
                elif cell in ("P", "Q"):
                    act = self.gate1_open if cell == "P" else self.gate2_open
                    tile_bg = self._plate_on_bg if act else self._plate_off_bg
                elif pos in drone_next:
                    tile_bg = self._next_drone_bg
                elif pos in patrol_cells:
                    tile_bg = self._patrol_bg
                else:
                    tile_bg = self._floor_bg if (r + c) % 2 == 0 else self._floor_alt

                # Fill floor tile cleanly
                for dy in range(ch_h):
                    for dx in range(cw):
                        put(sy + dy, sx + dx, " ", self._floor_dot, tile_bg)

                # Subtle tile floor reticle + Spawn tag
                if pos == self.spawn:
                    put(sy, sx, "S", th["muted"], tile_bg)
                elif ch_h >= 2 and cw >= 3:
                    put(sy, sx, "·", self._floor_dot, tile_bg)

                # Paradox 3-cell blast radius corner brackets when approaching a clone!
                if pos in conflict_preview and cw >= 3:
                    pcol = th["accent2"] if pulse > 0.35 else th["gold"]
                    put(sy, sx, "⌜", pcol, tile_bg)
                    put(sy, sx + cw - 1, "⌝", pcol, tile_bg)

                # Drone patrol route dashes & T+1 landing preview!
                if pos in patrol_cells and pos not in drone_now:
                    if pos in drone_next:
                        t_col = th["bad"] if pulse > 0.35 else th["warn"]
                        lbl = "T+1" if cw >= 5 else "◎"
                        put_str(cy, cx - len(lbl) // 2, lbl, t_col, tile_bg)
                    else:
                        put(cy, cx, "╌", _lerp_rgb(th["bad"], th["muted"], 0.45), tile_bg)

                # Ghost-clone directional replay trail!
                if pos in ghost_trails:
                    arr, bcol, t_idx = ghost_trails[pos]
                    if cw >= 5 and ch_h >= 2:
                        put_str(sy + ch_h - 1, sx + 1, f"{arr}t{t_idx}"[: cw - 1], bcol, tile_bg)
                    else:
                        put(sy, sx + cw - 1, arr, bcol, tile_bg)

                # Gates G1 / G2
                if cell in ("G", "H"):
                    is_open = self.gate1_open if cell == "G" else self.gate2_open
                    gid = "G1" if cell == "G" else "G2"
                    if is_open:
                        for dy in range(ch_h):
                            put(sy + dy, sx, "░", th["good"], tile_bg)
                            put(sy + dy, sx + cw - 1, "░", th["good"], tile_bg)
                        if cw >= 4:
                            put_str(cy, cx - 1, gid, th["good"], tile_bg)
                    else:
                        gcol = th["bad"] if cell == "G" else th["warn"]
                        for dy in range(ch_h):
                            for dx in range(cw):
                                put(sy + dy, sx + dx, "║" if dx % 2 == 0 else "═", gcol, tile_bg)
                        if cw >= 4:
                            put_str(cy, cx - 1, gid, th["text"], tile_bg)

                # Pressure Plates P1 / P2
                elif cell in ("P", "Q"):
                    act = self.gate1_open if cell == "P" else self.gate2_open
                    pid = "P1" if cell == "P" else "P2"
                    pcol = th["good"] if act else (th["gold"] if cell == "P" else th["warn"])
                    for dx in range(cw):
                        put(sy + ch_h - 1, sx + dx, "╧" if dx == cw // 2 else "═", pcol, tile_bg)
                    if ch_h >= 2 and cw >= 4:
                        lbl = f"{pid}:ON" if (act and cw >= 6) else pid
                        put_str(sy, cx - len(lbl) // 2, lbl, pcol, tile_bg)

                # Vault Gem ◆
                elif cell == "V":
                    vcol = _lerp_rgb(th["gold"], (255, 255, 220), pulse)
                    if cw >= 5 and ch_h >= 3:
                        put_str(cy - 1, cx - 1, "✧◆✧", vcol, tile_bg)
                        put_str(cy, cx - 2, "VAULT", th["gold"], tile_bg)
                        put_str(cy + 1, cx - 1, "═╩═", th["warn"], tile_bg)
                    else:
                        put(cy, cx, "◆", vcol, tile_bg)
                        if cw >= 3:
                            put(cy, cx - 1, "✧", th["warn"], tile_bg)

                # Spatial CONFLICT Rift ✕
                if pos in self.conflicts:
                    ccol = th["accent2"] if pulse > 0.4 else th["gold"]
                    for dy in range(ch_h):
                        for dx in range(cw):
                            if (dx + dy) % 2 == 0:
                                put(sy + dy, sx + dx, "✕", ccol, tile_bg)
                    if cw >= 5:
                        put_str(cy, cx - 2, "RIFT!", th["text"], tile_bg)

                # Patrolling Drone ◉ (with direction arrow to T+1!)
                if pos in drone_now:
                    _, nxt_p = drone_now[pos]
                    dcol = th["bad"] if pulse > 0.4 else th["warn"]
                    d_arr = ""
                    if nxt_p is not None:
                        d_arr = {(0, 1): "▸", (0, -1): "◂", (-1, 0): "▴", (1, 0): "▾"}.get(
                            (nxt_p[0] - r, nxt_p[1] - c), ""
                        )
                    if cw >= 5 and ch_h >= 3:
                        put_str(cy - 1, cx - 1, "╭◉╮", dcol, tile_bg)
                        put_str(cy, cx - 2, f"◂BOT▸", th["text"], tile_bg)
                        put_str(cy + 1, cx - 1, f"┴{d_arr}┴" if d_arr else "┴─┴", th["bad"], tile_bg)
                    elif cw >= 3:
                        put_str(cy, cx - 1, f"◂◉{d_arr or '▸'}", dcol, tile_bg)
                    else:
                        put(cy, cx, "◉", dcol, tile_bg)

                # Glowing Phantom Clone ◈ bN
                if pos in phantom_positions:
                    ph = phantom_positions[pos]
                    bcol = _BRANCH_COLORS[(ph["branch"] - 1) % len(_BRANCH_COLORS)]
                    ph_hi = _lerp_rgb(bcol, (255, 255, 255), pulse * 0.45)
                    if cw >= 5 and ch_h >= 3:
                        put_str(cy - 1, cx - 1, "°◈°", ph_hi, tile_bg)
                        put_str(cy, cx - 1, f"b{ph['branch']:<2d}", bcol, tile_bg)
                        put_str(cy + 1, cx - 1, "░┴░", bcol, tile_bg)
                    elif cw >= 3:
                        put_str(cy, cx - 1, f"°◈{ph['branch']}", ph_hi, tile_bg)
                    else:
                        put(cy, cx, "◈", ph_hi, tile_bg)

                # Active Player @
                if pos == self.player:
                    p_hi = _lerp_rgb(th["good"], (255, 255, 255), pulse * 0.45)
                    p_bg = _lerp_rgb(tile_bg, th["good"], 0.22)
                    if cw >= 5 and ch_h >= 3:
                        put_str(cy - 1, cx - 1, "[@]", p_hi, p_bg)
                        put_str(cy, cx - 2, "HEAD ", th["text"], p_bg)
                        put_str(cy + 1, cx - 1, "═╩═", th["good"], p_bg)
                    elif cw >= 3:
                        put_str(cy, cx - 1, "[@]", p_hi, p_bg)
                    else:
                        put(cy, cx, "@", p_hi, p_bg)

        # Sparks clipped STRICTLY inside floor bounds (NEVER corrupting chamber outer walls!)
        g_xmin, g_xmax = self.gx0 + cw, self.gx0 + 12 * cw - 1
        g_ymin, g_ymax = self.gy0 + ch_h, self.gy0 + 4 * ch_h - 1
        for px, py, _, _, ch_p, ttl, mttl, rgb0, rgb1 in self.particles:
            ri, ci = int(round(py)), int(round(px))
            if g_ymin <= ri <= g_ymax and g_xmin <= ci <= g_xmax:
                put(ri, ci, ch_p, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Chamber subtitle & hint cleanly under the grid inside Stage (if vertical room)
        sub_y = self.gy0 + self.grid_px_h + 1
        if sub_y < self.stage_y + self.top_h - 1:
            sub_s = f"CHAMBER {self.lvl_idx + 1}/{len(LEVELS)}: {self.lvl_name}  ·  PAR {self.par_turns}T  ·  MOVES {self.total_moves}"
            put_str(sub_y, self.stage_x + 2, sub_s[: self.stage_w - 4], th["gold"], max_c=self.stage_x + self.stage_w - 1)
        if sub_y + 1 < self.stage_y + self.top_h - 1:
            put_str(sub_y + 1, self.stage_x + 2, self.lvl_hint[: self.stage_w - 4], th["muted"], max_c=self.stage_x + self.stage_w - 1)

        # === ZONE 2: TOP-RIGHT GIT-DAG INSPECTOR & PERSISTENT LOG ===
        if self.panel_w > 0:
            px0 = self.panel_x + 2
            pw_in = self.panel_w - 4
            p_max = self.panel_x + self.panel_w - 1
            p_end_y = self.stage_y + self.top_h - 1
            ry = self.stage_y + 1

            def d_tag(key):
                d = self.deltas.get(key)
                return f" {d[0]}" if d else ""

            g1_s = "OPEN" if self.gate1_open else "LOCK"
            g2_s = "OPEN" if self.gate2_open else "LOCK"
            d_alive = sum(1 for a in self.drones_alive if a)

            put_str(ry, px0, f"HEAD: b{self.branch_id}  TURN: {self.turn:02d}  RAM: {len(self.phantoms)}/{self.ram_max}", th["accent"], max_c=p_max)
            ry += 1
            pips = ("●" * self.integrity) + ("○" * max(0, 3 - self.integrity))
            put_str(ry, px0, f"HP: {pips}{d_tag('hp')}  SCORE: {int(self.score)}{d_tag('score')}", th["gold"], max_c=p_max)
            ry += 1
            if ry < p_end_y:
                circ = f"P1→G1:{g1_s}" + (f"  P2→G2:{g2_s}" if self.plates2 else "")
                put_str(ry, px0, circ[:pw_in], th["good"] if (self.gate1_open and self.gate2_open) else th["warn"], max_c=p_max)
                ry += 1
            if ry < p_end_y:
                # Entity inspector: drones + exact T+1 next cell!
                d_info = []
                for di in range(len(self.drone_paths)):
                    if self.drones_alive[di]:
                        np = self._drone_pos(di, self.turn + 1)
                        d_info.append(f"◉{di+1}→{chr(65+np[1])}{np[0]+1}")
                bot_s = f"BOTS({d_alive}): " + (" ".join(d_info) if d_info else "CLEAR") + f"  RIFT:{len(self.conflicts)}"
                put_str(ry, px0, bot_s[:pw_in], th["bad"] if d_alive > 0 else th["good"], max_c=p_max)
                ry += 1

            # Active Clone RAM slots
            if ry < p_end_y:
                put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
                ry += 1
            if ry < p_end_y:
                put_str(ry, px0, "CLONE BRANCHES (RAM):", th["accent"], max_c=p_max)
                ry += 1
            if not self.phantoms:
                if ry < p_end_y:
                    put_str(ry, px0, "  (нет клонов · [Space] checkout)", th["muted"], max_c=p_max)
                    ry += 1
            else:
                for ph in self.phantoms:
                    if ry >= p_end_y - 4:
                        break
                    bcol = _BRANCH_COLORS[(ph["branch"] - 1) % len(_BRANCH_COLORS)] if ph["alive"] else th["accent2"]
                    st = "ALIVE" if ph["alive"] else f"CONFLICT@T{ph['conflict_t']:02d}"
                    end_p = ph["path"][-1]
                    put_str(ry, px0, f"◈ b{ph['branch']} ({ph['hash']}) {chr(65+end_p[1])}{end_p[0]+1} [{st}]"[:pw_in], bcol, max_c=p_max)
                    ry += 1

            # Git Commit DAG Graph (unique hashes c00, c01, c02...)
            if ry + 4 < p_end_y:
                put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
                ry += 1
                put_str(ry, px0, "GIT COMMIT DAG:", th["accent"], max_c=p_max)
                ry += 1
                log_room = max(2, min(6, (p_end_y - ry) // 2))
                for h_id, br, note in reversed(self.commits_log[-log_room:]):
                    if ry >= p_end_y - 3:
                        break
                    ccol = th["accent2"] if "CONFLICT" in note else (th["good"] if "MERGE" in note else th["accent"])
                    prefix = "├─* " if br != "b1" else "● "
                    put_str(ry, px0, f"{prefix}{h_id} ({br}) {note}"[:pw_in], ccol, max_c=p_max)
                    ry += 1

            # Persistent Tactical Event Log (fills remainder cleanly!)
            if ry + 2 < p_end_y:
                put_str(ry, px0, "─" * pw_in, th["border"], max_c=p_max)
                ry += 1
                put_str(ry, px0, "TACTICAL LOG:", th["gold"], max_c=p_max)
                ry += 1
                rem_rows = max(1, p_end_y - ry)
                for msg, kind in self.log_lines[-min(8, rem_rows):]:
                    if ry >= p_end_y:
                        break
                    put_str(ry, px0, f"▸ {msg}"[:pw_in], th.get(kind, th["text"]), max_c=p_max)
                    ry += 1

        # === ZONE 3: FULL-WIDTH SCROLLABLE MULTI-TRACK TIMELINE & SCRUBBER ===
        if self.tl_h >= 4:
            ty = self.tl_y + 1
            tl_end = self.tl_y + self.tl_h - 1
            lbl_w = 18 if w >= 96 else 13
            lx0 = 2 + lbl_w + 1
            step_cols = 3 if w >= 120 else 2
            t_slots = max(8, (w - lx0 - 3) // step_cols)
            # Sliding window so turn cursor NEVER disappears past T=28!
            win_start = max(0, self.turn - t_slots + 6)

            # Scrubber pointer row + Tick ruler row
            put_str(ty, 2, f"SCRUBBER T={self.turn:02d}".ljust(lbl_w) + "│", th["gold"])
            for si in range(t_slots):
                ti = win_start + si
                cx = lx0 + si * step_cols
                if cx >= w - 2:
                    break
                if ti == self.turn:
                    put(ty, cx, "▼", th["gold"])
                    if step_cols >= 3 and cx + 1 < w - 2:
                        put(ty, cx + 1, "T", th["gold"])
                else:
                    lbl_t = f"{ti % 100:02d}" if step_cols >= 3 else f"{ti % 10}"
                    put_str(ty, cx, lbl_t, th["muted"], max_c=w - 2)
            row_ptr = ty + 1

            # Drone Patrol Phase Track (when drones exist!)
            if self.drone_paths and row_ptr < tl_end:
                put_str(row_ptr, 2, "◉ DRONE PATROL".ljust(lbl_w) + "│", th["bad"])
                for si in range(t_slots):
                    ti = win_start + si
                    cx = lx0 + si * step_cols
                    if cx >= w - 2:
                        break
                    alive_any = any(self.drones_alive)
                    if not alive_any:
                        put(row_ptr, cx, "×", th["muted"])
                    else:
                        d0 = self._drone_pos(0, ti)
                        ch_d = "◉" if ti == self.turn else ("◎" if ti == self.turn + 1 else "·")
                        col_d = th["bad"] if ti == self.turn else (th["warn"] if ti == self.turn + 1 else th["muted"])
                        put(row_ptr, cx, ch_d, col_d)
                        if step_cols >= 3 and d0 is not None and cx + 1 < w - 2:
                            put(row_ptr, cx + 1, chr(65 + d0[1]), col_d)
                row_ptr += 1

            # Branch Tracks: each Phantom + Active HEAD
            tracks = []
            for ph in self.phantoms:
                bcol = _BRANCH_COLORS[(ph["branch"] - 1) % len(_BRANCH_COLORS)] if ph["alive"] else th["accent2"]
                tracks.append((f"◈ b{ph['branch']} ({ph['hash']})", ph["path"], ph["alive"], ph["conflict_t"], False, bcol))
            tracks.append((f"@ b{self.branch_id} (HEAD)", self.cur_path, True, None, True, th["good"]))

            for label, path, alive, c_tick, is_head, tcol in tracks:
                if row_ptr >= tl_end:
                    break
                put_str(row_ptr, 2, label[:lbl_w].ljust(lbl_w) + "│", tcol)
                for si in range(t_slots):
                    ti = win_start + si
                    cx = lx0 + si * step_cols
                    if cx >= w - 2:
                        break
                    if c_tick is not None and ti == c_tick:
                        put(row_ptr, cx, "✕", th["accent2"])
                    elif ti < len(path):
                        p = path[ti]
                        if p in self.plates1 or p in self.plates2:
                            ch_n, col_n = "╧", th["gold"]
                        elif p == self.vault:
                            ch_n, col_n = "◆", th["gold"]
                        elif is_head and ti == self.turn:
                            ch_n, col_n = "@", th["text"]
                        else:
                            ch_n, col_n = "●", tcol
                        put(row_ptr, cx, ch_n, col_n)
                        if ti + 1 < len(path):
                            for k in range(1, step_cols):
                                if cx + k < w - 2:
                                    put(row_ptr, cx + k, "─", tcol)
                    elif not is_head and alive and path:
                        p = path[-1]
                        is_pl = (p in self.plates1 or p in self.plates2)
                        ch_n = "═" if is_pl else "·"
                        col_n = th["good"] if is_pl else th["muted"]
                        put(row_ptr, cx, ch_n, col_n)
                        if is_pl:
                            for k in range(1, step_cols):
                                if cx + k < w - 2:
                                    put(row_ptr, cx + k, "═", col_n)
                    elif ti == self.turn:
                        put(row_ptr, cx, "│", th["border"])
                row_ptr += 1

            # Compact timeline key at bottom inside Timeline Box (zero wasted space!)
            if row_ptr < tl_end:
                leg_tl = "● ход  ─ связь  ╧ плита  ═══ удержание  ✕ CONFLICT  ◆ финиш  ◎ T+1 дрон   │ [Space] checkout  [z] undo  [c] ждать  [0] reset"
                put_str(tl_end - 1, 2, leg_tl[: w - 4], th["muted"])

        # === TOP HUD BAR (Row 0) ===
        pips = ("●" * self.integrity) + ("○" * max(0, 3 - self.integrity))
        st_s = f" x{self.streak}" if self.streak > 1 else ""
        left_h = f" CHRONO-DIFF · L{self.lvl_idx + 1}/{len(LEVELS)} {self.lvl_name}{st_s} · HEAD:b{self.branch_id} T={self.turn:02d}"
        right_h = f"HP {pips} · SCR {int(self.score)} · BEST {self.best} · [?] Help "
        put_str(0, 0, left_h[: max(1, w - len(right_h) - 1)], th["accent"], th["bg2"])
        rx_h = max(len(left_h) + 1, w - len(right_h))
        put_str(0, rx_h, right_h[: max(0, w - rx_h)], th["gold"], th["bg2"])

        # === BOTTOM INTEGRATED SCRUBBER & CONTEXT BAR (Row h - 1, strictly rows == h!) ===
        par_max = max(self.par_turns, self.turn, 1)
        sc_w = max(8, min(28, w // 4))
        fill = min(sc_w, int(round((self.turn / float(par_max)) * sc_w)))
        sc_bar = ("━" * fill) + ("─" * (sc_w - fill))
        sc_lbl = f" T={self.turn:02d}/{self.par_turns:02d} [{sc_bar}] "
        put_str(h - 1, 0, sc_lbl, th["accent2"] if self.conflicts else th["accent"], th["bg2"])
        last_msg, last_kind = self.log_lines[-1] if self.log_lines else ("Готов.", "muted")
        hint_r = " [z] Undo · [r] Retry · [?] Help "
        mid_av = max(0, w - len(sc_lbl) - len(hint_r))
        if mid_av > 4:
            put_str(h - 1, len(sc_lbl), last_msg[:mid_av], th.get(last_kind, th["text"]), th["bg2"])
        put_str(h - 1, max(len(sc_lbl), w - len(hint_r)), hint_r[:w], th["muted"], th["bg2"])

        # === CLEAR / PARADOX_FAIL RESULT OVERLAY (waits for explicit Space/Enter/z/r!) ===
        if self.state == "CLEAR":
            self._draw_box_overlay(
                chars, fgs, bgs,
                f"MERGE COMPLETE — {self.lvl_name}",
                [
                    (f"Хранилище [◆] взломано за {self.turn} тиков (всего ходов: {self.total_moves}, PAR {self.par_turns})!", th["good"]),
                    (f"Счёт: {int(self.score)}   Серия: x{self.streak}   Рекорд: {self.best}", th["gold"]),
                    ("", th["text"]),
                    ("[Space / Enter] — Следующая камера   [r] Переиграть   [1-7] Выбор", th["accent"]),
                ],
                border_col=th["good"],
            )
        elif self.state == "PARADOX_FAIL":
            self._draw_box_overlay(
                chars, fgs, bgs,
                "DRONE INTERCEPT — TIMELINE PARADOX",
                [
                    (self.fail_reason, th["bad"]),
                    ("Подсказка: следите за маркером [T+1] и бейте дрона парадоксом с клоном [◈]!", th["warn"]),
                    ("", th["text"]),
                    ("[z] Отменить последний шаг   [Space / Enter / r] Заново", th["accent"]),
                ],
                border_col=th["bad"],
            )

        # === [?] HELP & SYMBOL LEGEND OVERLAY ===
        if self.show_help:
            self._draw_box_overlay(
                chars, fgs, bgs,
                "CHRONO-DIFF — ЛЕГЕНДА ЦИТАДЕЛИ",
                [
                    ("Цель: доберитесь до Хранилища [◆], создавая временных клонов (git checkout)!", th["accent"]),
                    ("", th["text"]),
                    ("[@] Игрок (HEAD)   [◈] Клон прошлой ветки   [◆] Хранилище (Финиш)", th["good"]),
                    ("P1/P2 [╧] Плиты    G1/G2 [║] Ворота (открываются, пока кто-то на плите)", th["gold"]),
                    ("[◉] Дрон-патруль   [T+1] Следующая клетка дрона   [✕] Разлом CONFLICT", th["bad"]),
                    ("Столкнитесь со своим клоном [◈] (не на старте) -> взрыв радиусом 3 убивает [◉]!", th["accent2"]),
                    ("", th["text"]),
                    ("[←→↑↓/WASD] Шаг (+1 тик)     [c/x] Ждать на месте (+1 тик)", th["text"]),
                    ("[Space/Enter] git checkout -b (создать клона и вернуться в T=00)", th["text"]),
                    ("[z/e] Undo 1 шаг   [0] git reset --hard   [r] Рестарт   [1-7] Камеры", th["muted"]),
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
