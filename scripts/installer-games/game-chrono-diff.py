import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        int(c1[0] + (c2[0] - c1[0]) * t),
        int(c1[1] + (c2[1] - c1[1]) * t),
        int(c1[2] + (c2[2] - c1[2]) * t),
    )


# 13x5 handcrafted Git-DAG time-loop chambers (all verified solvable)
# Legend: '#' wall, '.' floor, 'S' spawn, 'P' plate 1, 'G' gate 1, 'Q' plate 2, 'H' gate 2, 'V' vault gem
LEVELS = [
    {
        "name": "DUAL PLATE",
        "ram": 1,
        "par": 12,
        "hint": "Stand on plate [╧] -> [Space] checkout -> cross gate [║]",
        "grid": [
            "#############",
            "#S....#.....#",
            "#..P..G..V..#",
            "#.....#.....#",
            "#############",
        ],
        "drones": [],
        "demo": [
            ["down", "right", "right", "action"],
            ["right", "right", "right", "right", "down", "right", "right", "right", "right"],
        ],
    },
    {
        "name": "MERGE CONFLICT",
        "ram": 2,
        "par": 14,
        "hint": "Intersect Phantom [◈] near drone [◉] -> CONFLICT blast!",
        "grid": [
            "#############",
            "#.....#.....#",
            "#S....#..V..#",
            "#.....#.....#",
            "#############",
        ],
        "open_cells": [(2, 6)],
        "drones": [[(2, 7), (2, 6), (2, 7), (2, 8)]],
        "demo": [
            ["jump", "right", "right", "right", "right", "down", "action"],
            ["down", "right", "right", "right", "right", "jump", "right", "right", "right", "right"],
        ],
    },
    {
        "name": "TWIN LOCKS",
        "ram": 2,
        "par": 16,
        "hint": "2 Phantoms hold both plates [╧] -> walk through both gates",
        "grid": [
            "#############",
            "#..P#..Q#...#",
            "#S..G...H.V.#",
            "#...#...#...#",
            "#############",
        ],
        "drones": [],
        "demo": [
            ["jump", "right", "right", "action"],
            ["right", "right", "right", "right", "right", "right", "jump", "action"],
            ["down", "right", "right", "jump", "right", "right", "right", "right", "right", "right", "right"],
        ],
    },
    {
        "name": "SENTINEL HALL",
        "ram": 2,
        "par": 16,
        "hint": "Phantom holds plate -> CONFLICT blasts patrol sentinel",
        "grid": [
            "#############",
            "#S..#.......#",
            "#.P.G....V..#",
            "#...#.......#",
            "#############",
        ],
        "drones": [[(1, 7), (2, 7), (3, 7), (2, 7)]],
        "demo": [
            ["down", "right", "action"],
            ["right", "right", "down", "right", "right", "right", "action"],
            ["slow", "right", "right", "down", "right", "right", "right", "right", "right", "right"],
        ],
    },
    {
        "name": "PARADOX VAULT",
        "ram": 2,
        "par": 18,
        "hint": "Clone 1 holds gate [║], Clone 2 triggers CONFLICT blast!",
        "grid": [
            "#############",
            "#S..#..#....#",
            "#.P.G.....V.#",
            "#...#..#....#",
            "#############",
        ],
        "drones": [[(2, 7), (2, 8), (2, 7), (2, 8)]],
        "demo": [
            ["down", "right", "action"],
            ["right", "right", "down", "right", "right", "right", "action"],
            ["slow", "right", "right", "down", "right", "right", "right", "right", "right", "right", "right"],
        ],
    },
]


class Game:
    TITLE = "CHRONO-DIFF"
    CONTROLS = "[←→↑↓] Ход · [Space] Checkout/Клон · [c] Ждать · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamically scales 7..22 rows, 52..112 cols
        self.sfx = sfx

        self.lvl_idx = 0
        self.clears = 0
        self.streak = 0
        self.score = 0.0
        self.best = 0
        self.integrity = 3

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.state = "PLAYING"  # PLAYING | CLEAR | PARADOX_FAIL
        self.state_t = 0.0
        self.auto_step_t = 0.26
        self.demo_branch = 0
        self.demo_step = 0

        self.particles = []
        self.popups = []
        self.log_msg = "git init chrono-chamber"
        self.log_rgb = (115, 225, 250)

        self._compute_layout()
        self._load_level(0)

    def _compute_layout(self):
        # Dynamic scaling for chamber cell dimensions and DAG timeline strip
        self.cell_h = 2 if self.h >= 15 else 1
        self.cell_w = 3 if self.w >= 84 else 2
        self.gx0 = 2
        self.gy0 = 2 if self.h >= 12 else 1
        self.grid_px_w = 13 * self.cell_w
        self.grid_px_h = 5 * self.cell_h
        self.px0 = self.gx0 + self.grid_px_w + 2
        self.timeline_y = self.gy0 + self.grid_px_h + 1

    def _cell_screen(self, r, c):
        return (self.gx0 + c * self.cell_w, self.gy0 + r * self.cell_h)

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
        self.conflicts = set()  # permanent spatial paradox rifts (r, c)

        # Git DAG state
        self.branch_id = 1
        self.commit_seq = 1
        self.turn = 0
        self.total_moves = 0
        self.player = self.spawn
        self.cur_path = [self.spawn]
        self.phantoms = []  # {"branch": int, "hash": str, "path": [(r,c),...], "alive": bool, "conflict_t": int|None}
        self.commits_log = [(f"c{self.commit_seq:02x}", "b1", "init chamber")]
        self.state = "PLAYING"
        self.state_t = 0.0
        self.demo_branch = 0
        self.demo_step = 0
        self.log_msg = f"LVL {self.lvl_idx + 1}: {self.lvl_name} | {self.lvl_hint}"
        self.log_rgb = (120, 230, 250)
        self._update_gates()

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

    def _sparks(self, x, y, count, rgb0, rgb1=(45, 95, 220)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-0.8, 1.2),
                y + random.uniform(-0.4, 0.5),
                random.uniform(-15.0, 15.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 1.0, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.clears = 0
            self.streak = 0
            self.score = 0.0
            self.integrity = 3
            self.crash_timer = 0.0
            self._load_level(0)

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if self.state != "PLAYING":
            if action in ("action", "slow"):
                nxt = self.lvl_idx + 1 if self.state == "CLEAR" else self.lvl_idx
                self._load_level(nxt)
                self.sfx.play("select")
            return
        if action == "action":
            self._git_checkout(from_user=True)
        elif action in ("left", "right", "jump", "down", "slow"):
            self._step_turn(action, from_user=True)

    def _git_checkout(self, from_user=False):
        if len(self.cur_path) <= 1:
            if self.phantoms:
                self.phantoms.clear()
                self.conflicts.clear()
                self.drones_alive = [True] * len(self.drone_paths)
                self.turn = 0
                self.player = self.spawn
                self.cur_path = [self.spawn]
                self._update_gates()
                self.commits_log.append((f"r{self.commit_seq:02x}", f"b{self.branch_id}", "reset --hard"))
                self.log_msg = "git reset --hard HEAD~ (timeline purged)"
                self.log_rgb = (255, 195, 95)
                if from_user:
                    self.sfx.play("slowmo")
            return

        h_id = f"c{self.commit_seq:02x}"
        self.commit_seq += 1
        end_pos = self.cur_path[-1]
        note = "hold plate" if (end_pos in self.plates1 or end_pos in self.plates2) else f"park ({end_pos[0]},{end_pos[1]})"
        ph = {
            "branch": self.branch_id,
            "hash": h_id,
            "path": list(self.cur_path),
            "alive": True,
            "conflict_t": None,
        }
        self.phantoms.append(ph)
        if len(self.phantoms) > self.ram_max:
            self.phantoms.pop(0)

        self.branch_id += 1
        self.turn = 0
        self.player = self.spawn
        self.cur_path = [self.spawn]
        self.commits_log.append((h_id, f"b{ph['branch']}", note))
        if len(self.commits_log) > 8:
            self.commits_log.pop(0)

        self._update_gates()
        sx, sy = self._cell_screen(*self.spawn)
        self._sparks(sx, sy, 14, (125, 255, 255), (45, 115, 245))
        self.border_flash = 0.22
        self.border_flash_col = 51
        self.log_msg = f"git checkout -b b{self.branch_id} | Phantom ◈{h_id} ({len(self.phantoms)}/{self.ram_max} RAM)"
        self.log_rgb = (95, 240, 255)
        if from_user:
            self.sfx.play("slowmo")
            self._popup(sx + 2, max(1.0, sy - 0.5), f"CHECKOUT b{self.branch_id}!", (115, 245, 255))

    def _trigger_conflict(self, r, c, ph, from_user=False):
        ph["alive"] = False
        ph["conflict_t"] = self.turn
        self.conflicts.add((r, c))
        sx, sy = self._cell_screen(r, c)
        self.hitstop_t = 0.055
        self.shake_t = 0.30
        self.shake_mag = 1.5
        self.border_flash = 0.32
        self.border_flash_col = 201
        self._sparks(sx, sy, 22, (255, 235, 140), (240, 55, 225))
        killed = 0
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos is not None and (abs(dpos[0] - r) + abs(dpos[1] - c)) <= 3:
                self.drones_alive[di] = False
                killed += 1
                dx, dy = self._cell_screen(*dpos)
                self._sparks(dx, dy, 18, (255, 165, 95), (255, 35, 85))
        self.commits_log.append((f"x{self.commit_seq:02x}", f"b{self.branch_id}", "CONFLICT blast!" if killed else "CONFLICT rift"))
        if len(self.commits_log) > 8:
            self.commits_log.pop(0)
        if killed > 0:
            self.score += 150
            self.log_msg = "<<<< CONFLICT >>>> DRONE OBLITERATED (+150)!"
            self.log_rgb = (255, 130, 245)
        else:
            self.score += 40
            self.log_msg = "<<<< CONFLICT >>>> SPATIAL RIFT CREATED!"
            self.log_rgb = (255, 130, 245)
        if from_user:
            self.sfx.play("laser")
            self._popup(sx + 1, max(1.0, sy - 0.5), "<<<< CONFLICT >>>>", (255, 115, 245))

    def _step_turn(self, action, from_user=False, download_done=False):
        dr, dc = 0, 0
        if action == "left":
            dc = -1
        elif action == "right":
            dc = 1
        elif action == "jump":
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
        moved = False
        if action == "slow":
            nr, nc = self.player
            moved = True
        elif 0 <= nr < 5 and 0 <= nc < 13:
            cell = self.grid[nr][nc]
            blocked = (
                cell == "#"
                or (cell == "G" and not g1_open)
                or (cell == "H" and not g2_open)
            )
            if not blocked:
                moved = True
            else:
                if from_user:
                    self.sfx.play("deflect")
                    if cell in ("G", "H"):
                        self.log_msg = "GATE LOCKED! Park Phantom clone [◈] on plate [╧]"
                        self.log_rgb = (255, 185, 95)
                return

        if not moved:
            return

        self.turn = next_turn
        self.total_moves += 1
        self.player = (nr, nc)
        self.cur_path.append(self.player)
        self._update_gates()

        if from_user:
            self.sfx.play("select")

        # Check Phantom collision -> MERGE CONFLICT explosion!
        if self.turn >= 1 and self.player != self.spawn:
            for ph in self.phantoms:
                ppos = self._phantom_pos(ph, self.turn)
                if ppos == self.player:
                    self._trigger_conflict(nr, nc, ph, from_user=from_user)
                    break

        # Permanent conflict rifts zap any drone entering or adjacent
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos is not None:
                for cr, cc in self.conflicts:
                    if abs(dpos[0] - cr) + abs(dpos[1] - cc) <= 1:
                        self.drones_alive[di] = False
                        dx, dy = self._cell_screen(*dpos)
                        self._sparks(dx, dy, 16, (255, 180, 120), (245, 40, 120))
                        if from_user:
                            self.sfx.play("slash")
                        break

        # Check drone contact with player
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos == self.player:
                sx, sy = self._cell_screen(*self.player)
                self.hitstop_t = 0.055
                self.shake_t = 0.28
                self.shake_mag = 1.4
                self.border_flash = 0.30
                self.border_flash_col = 196
                self._sparks(sx, sy, 18, (255, 225, 145), (255, 35, 70))
                self.streak = 0
                if not self.auto_mode:
                    self.integrity -= 1
                    self.sfx.play("crash")
                    if self.integrity <= 0:
                        self.integrity = 3
                        self.crash_timer = 0.45
                        self.score = 0.0
                        self.clears = 0
                        if download_done:
                            self.crashed_after_done = True
                        self._popup(sx + 2, max(1.0, sy - 0.5), "TIMELINE LOST!", (255, 75, 105))
                    else:
                        self._popup(sx + 2, max(1.0, sy - 0.5), "DRONE HIT!", (255, 85, 105))
                self.state = "PARADOX_FAIL"
                self.state_t = 0.0
                self.log_msg = "DRONE INTERCEPT! Intersect Phantom [◈] near [◉] for CONFLICT!"
                self.log_rgb = (255, 90, 110)
                return

        # Check Vault Gem pickup -> Level Clear!
        if self.player == self.vault:
            self.state = "CLEAR"
            self.state_t = 0.0
            self.clears += 1
            under_par = self.total_moves <= self.par_turns + 6
            self.streak = min(5, self.streak + 1) if under_par else 1
            base_bonus = max(120, 320 - self.turn * 8)
            bonus = base_bonus * self.streak
            self.score += bonus
            if not self.auto_mode:
                self.best = max(self.best, int(self.score))
                self.sfx.play("win")
            sx, sy = self._cell_screen(*self.vault)
            self._sparks(sx, sy, 24, (255, 245, 145), (75, 250, 175))
            self.border_flash = 0.30
            self.border_flash_col = 82
            self.commits_log.append((f"m{self.commit_seq:02x}", "main", f"MERGE +{bonus} x{self.streak}"))
            self.log_msg = f"MERGE COMPLETE! +{bonus} PTS (STREAK x{self.streak}) · [Space] NEXT"
            self.log_rgb = (120, 255, 175)
            if from_user:
                self._popup(max(2.0, sx - 6), max(1.0, sy - 0.6), f"MERGED +{bonus} x{self.streak}!", (130, 255, 180))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.9, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.state != "PLAYING":
            self.state_t += dt
            if self.state_t >= 1.35:
                nxt = self.lvl_idx + 1 if self.state == "CLEAR" else self.lvl_idx
                self._load_level(nxt)
            return

        if self.auto_mode:
            self.auto_step_t -= dt
            if self.auto_step_t <= 0:
                self.auto_step_t = 0.22
                demo = LEVELS[self.lvl_idx]["demo"]
                if self.demo_branch < len(demo):
                    seq = demo[self.demo_branch]
                    if self.demo_step < len(seq):
                        act = seq[self.demo_step]
                        self.demo_step += 1
                        if act == "action":
                            self._git_checkout(from_user=False)
                            self.demo_branch += 1
                            self.demo_step = 0
                        else:
                            self._step_turn(act, from_user=False, download_done=download_done)
                    else:
                        self.demo_branch += 1
                        self.demo_step = 0
                else:
                    self._load_level(self.lvl_idx + 1)

    def render(self, use_color):
        w, h = self.w, self.h
        self._compute_layout()
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[8, 10, 20] if r == 0 else [6, 8, 15 + min(12, r)] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min, r_max = max(1, r0 - rad_r), min(h - 2, r0 + rad_r)
            c_min, c_max = max(0, c0 - rad_c), min(w - 1, c0 + rad_c)
            rr_s, rc_s = max(1.0, float(rad_r)), max(1.0, float(rad_c))
            for rr in range(r_min, r_max + 1):
                dr = (rr - r0) / rr_s
                for cc in range(c_min, c_max + 1):
                    dc = (cc - c0) / rc_s
                    d = math.sqrt(dr * dr + dc * dc)
                    if d < 1.0:
                        f = (1.0 - d) * (1.0 - d) * strength
                        bg = bgs[rr][cc]
                        bg[0] = _clamp(bg[0] + rgb[0] * f)
                        bg[1] = _clamp(bg[1] + rgb[1] * f)
                        bg[2] = _clamp(bg[2] + rgb[2] * f)

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        def put_str(r, c, txt, fg, shake=False, bg_override=None):
            for i, ch in enumerate(txt):
                if c + i < w - 1:
                    put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)

        # Optional subtle section header above chamber when h >= 12
        if self.gy0 >= 2:
            put_str(
                1,
                self.gx0,
                f"CHAMBER {self.lvl_idx + 1}/{len(LEVELS)}: {self.lvl_name}  ·  PAR {self.par_turns}T",
                (95, 170, 215),
            )

        # Gather phantom trails & current positions
        phantom_trails = {}
        phantom_positions = {}
        for ph in self.phantoms:
            if ph["alive"]:
                for ti, p in enumerate(ph["path"]):
                    phantom_trails[p] = ti
                pos = self._phantom_pos(ph, self.turn)
                if pos is not None:
                    phantom_positions[pos] = ph

        drone_positions = set()
        for di in range(len(self.drone_paths)):
            dpos = self._drone_pos(di, self.turn)
            if dpos is not None:
                drone_positions.add(dpos)

        cw, ch_h = self.cell_w, self.cell_h

        # Render 13x5 chamber dynamically scaled to (cw x ch_h) per tile!
        for r in range(5):
            for c in range(13):
                sx, sy = self._cell_screen(r, c)
                cell = self.grid[r][c]
                pos = (r, c)
                if cell == "#":
                    for dy in range(ch_h):
                        for dx in range(cw):
                            gch = "▓" if (dx + dy) % 2 == 0 else "▒"
                            put(sy + dy, sx + dx, gch, (50, 66, 98), bg_override=(16, 22, 36))
                elif cell in ("G", "H"):
                    is_open = self.gate1_open if cell == "G" else self.gate2_open
                    if is_open:
                        add_glow(sy, sx + cw // 2, (65, 240, 155), ch_h, cw + 1, 0.24)
                        for dy in range(ch_h):
                            for dx in range(cw):
                                put(sy + dy, sx + dx, "·", (75, 220, 145), bg_override=(12, 34, 26))
                    else:
                        g_rgb = (245, 75, 85) if cell == "G" else (255, 145, 65)
                        bg_c = (44, 16, 24) if cell == "G" else (46, 26, 14)
                        add_glow(sy, sx + cw // 2, g_rgb, ch_h, cw + 1, 0.26)
                        for dy in range(ch_h):
                            for dx in range(cw):
                                put(sy + dy, sx + dx, "║", (255, 130, 120) if cell == "G" else (255, 175, 85), bg_override=bg_c)
                elif cell in ("P", "Q"):
                    active = (self.gate1_open if cell == "P" else self.gate2_open)
                    pcol = (115, 255, 175) if active else (255, 215, 95)
                    bg_c = (14, 40, 28) if active else (32, 26, 14)
                    add_glow(sy, sx + cw // 2, pcol, ch_h, cw + 2, 0.36 if active else 0.20)
                    for dy in range(ch_h):
                        for dx in range(cw):
                            if dy == ch_h - 1:
                                ch_p = "╧" if dx == cw // 2 else "─"
                            else:
                                ch_p = "▪" if (active and dx == cw // 2) else " "
                            put(sy + dy, sx + dx, ch_p, pcol, bg_override=bg_c)
                elif cell == "V":
                    vcol = _lerp_rgb((255, 215, 75), (255, 255, 195), pulse)
                    add_glow(sy, sx + cw // 2, (255, 210, 70), ch_h + 1, cw + 2, 0.44)
                    vx = sx if cw == 2 else sx + 1
                    for dy in range(ch_h):
                        for dx in range(cw):
                            if dy == 0 and (sx + dx) == vx:
                                put(sy + dy, sx + dx, "◆", vcol)
                            elif dy == 0 and (sx + dx) == (vx + 1 if cw == 2 else vx - 1):
                                put(sy + dy, sx + dx, "✧" if pulse > 0.5 else "·", (255, 235, 140))
                            elif dy == 1 and (sx + dx) == vx:
                                put(sy + dy, sx + dx, "┴", (225, 175, 75))
                            else:
                                put(sy + dy, sx + dx, " ", (255, 225, 120))
                else:
                    for dy in range(ch_h):
                        for dx in range(cw):
                            if pos in phantom_trails and dy == 0 and dx == (0 if cw == 2 else 1):
                                put(sy + dy, sx + dx, "·", (52, 165, 205))
                            elif dy == 0 and dx == 0:
                                put(sy + dy, sx + dx, "·", (24, 34, 54))

                # Overlay spatial CONFLICT anomalies
                if pos in self.conflicts:
                    ccol = _lerp_rgb((255, 75, 235), (255, 235, 115), pulse)
                    add_glow(sy, sx + cw // 2, (240, 55, 225), ch_h + 1, cw + 3, 0.48)
                    for dy in range(ch_h):
                        for dx in range(cw):
                            put(sy + dy, sx + dx, "✕" if (dx + dy) % 2 == 0 else "×", ccol, bg_override=(55, 14, 52))

                # Overlay patrolling Drones
                if pos in drone_positions:
                    dcol = _lerp_rgb((255, 65, 85), (255, 175, 115), pulse)
                    add_glow(sy, sx + cw // 2, (255, 45, 75), ch_h + 1, cw + 3, 0.48)
                    if cw >= 3:
                        put(sy, sx, "◂", (255, 105, 115))
                        put(sy, sx + 1, "◉", dcol)
                        put(sy, sx + 2, "▸", (255, 105, 115))
                    else:
                        put(sy, sx, "◉", dcol)
                        put(sy, sx + 1, "▪", (255, 115, 125))
                    if ch_h >= 2:
                        put(sy + 1, sx + (0 if cw == 2 else 1), "┴", (200, 55, 75))

                # Overlay glowing cyan Phantom clones
                if pos in phantom_positions:
                    ph_c = _lerp_rgb((70, 225, 255), (185, 255, 255), pulse)
                    add_glow(sy, sx + cw // 2, (55, 225, 255), ch_h + 1, cw + 3, 0.44)
                    if cw >= 3:
                        put(sy, sx, "°", (115, 235, 255))
                        put(sy, sx + 1, "◈", ph_c)
                        put(sy, sx + 2, "°", (115, 235, 255))
                    else:
                        put(sy, sx, "◈", ph_c)
                        put(sy, sx + 1, "°", (115, 235, 255))
                    if ch_h >= 2:
                        put(sy + 1, sx + (0 if cw == 2 else 1), "░", (65, 195, 230))

                # Overlay Player '@'
                if pos == self.player:
                    p_c = _lerp_rgb((150, 255, 170), (255, 255, 255), pulse * 0.5)
                    add_glow(sy, sx + cw // 2, (105, 255, 165), ch_h + 1, cw + 3, 0.48)
                    if cw >= 3:
                        put(sy, sx, "[", (75, 205, 135))
                        put(sy, sx + 1, "@", p_c)
                        put(sy, sx + 2, "]", (75, 205, 135))
                    else:
                        put(sy, sx, "@", p_c)
                        put(sy, sx + 1, "▸", (95, 235, 155))
                    if ch_h >= 2:
                        put(sy + 1, sx + (0 if cw == 2 else 1), "┴", (95, 225, 145))

        # Right Git-DAG Inspector Panel (cols self.px0 .. w-2)
        if self.px0 < w - 12:
            avail = w - 1 - self.px0
            g_stat = "OPEN" if (self.gate1_open and self.gate2_open) else "LOCK"
            d_alive = sum(1 for a in self.drones_alive if a)
            nodes = min(max(3, (avail - 10) // 2), max(1, self.turn + 1))
            dag_str = "o" + ("-o" * (nodes - 1)) + f" @b{self.branch_id}"
            p_tags = (
                " ".join(f"◈{p['hash']}" + ("" if p["alive"] else "[✕]") for p in self.phantoms)
                if self.phantoms else "(none) [Space]=clone"
            )
            status_line = (
                f"G:{g_stat} BOT:{d_alive} RIFT:{len(self.conflicts)}"
                if avail < 27
                else f"GATE:{g_stat} · BOT:{d_alive} · RIFT:{len(self.conflicts)}"
            )
            panel = [
                (f"HEAD:b{self.branch_id} T:{self.turn:02d} RAM:{len(self.phantoms)}/{self.ram_max}", (120, 235, 255)),
                (dag_str, (135, 255, 180)),
                (f"└─{p_tags}", (80, 220, 255)),
                (
                    status_line,
                    (125, 255, 170) if g_stat == "OPEN" and d_alive == 0 else (255, 195, 105),
                ),
                ("╧Plate ║Gate ◆Vault ◉Bot", (135, 160, 200)),
            ]
            # On taller windows, add full Git Commit History log in right panel!
            max_panel_rows = max(5, self.grid_px_h)
            if max_panel_rows >= 7:
                panel.append(("─" * min(avail, 28), (45, 62, 95)))
                panel.append(("GIT COMMIT LOG:", (175, 205, 240)))
                for h_id, br, note in reversed(self.commits_log[-max(1, max_panel_rows - 7):]):
                    col_l = (255, 125, 240) if "CONFLICT" in note else ((125, 255, 170) if "MERGE" in note else (115, 195, 230))
                    panel.append((f"* {h_id} ({br}) {note}", col_l))

            for li, (txt, col) in enumerate(panel):
                rr = self.gy0 + li
                if rr < min(h - 1, self.timeline_y):
                    put_str(rr, self.px0, txt[:avail], col)

        # Dedicated Multi-Branch Horizontal Git-DAG Timeline Strip (when height >= 9!)
        if self.timeline_y < h - 1:
            ty = self.timeline_y
            avail_t = max(12, w - 4)
            put_str(ty, 2, "─" * avail_t, (40, 56, 86))
            if ty + 1 < h - 1:
                lx0 = 17
                t_slots = min(28, max(8, (w - lx0 - 2) // 2))
                put_str(ty + 1, 2, f"{'GIT DAG T=' + f'{self.turn:02d}':<14s}│", (120, 215, 250))
                for ti in range(t_slots):
                    if lx0 + ti * 2 < w - 2:
                        lbl = f"{ti % 10}"
                        c_t = (255, 235, 120) if ti == self.turn else (65, 85, 120)
                        put(ty + 1, lx0 + ti * 2, lbl, c_t, shake=False)

                # Draw each Phantom branch + active HEAD branch synchronized by tick!
                row_ptr = ty + 2
                branches_to_draw = []
                for ph in self.phantoms:
                    branches_to_draw.append((f"◈ b{ph['branch']} ({ph['hash']})", ph["path"], ph["alive"], ph["conflict_t"], False))
                branches_to_draw.append((f"@ b{self.branch_id} (HEAD)", self.cur_path, True, None, True))

                for label, path, alive, c_tick, is_head in branches_to_draw:
                    if row_ptr >= h - 1:
                        break
                    lbl_col = (140, 255, 180) if is_head else ((85, 225, 255) if alive else (255, 115, 235))
                    put_str(row_ptr, 2, f"{label:<14s}│", lbl_col)
                    for ti in range(t_slots):
                        cx = lx0 + ti * 2
                        if cx >= w - 2:
                            break
                        if c_tick is not None and ti == c_tick:
                            put(row_ptr, cx, "✕", (255, 95, 240), shake=False)
                        elif ti < len(path):
                            p = path[ti]
                            if p in self.plates1 or p in self.plates2:
                                ch_n, col_n = "╧", (125, 255, 175)
                            elif p == self.vault:
                                ch_n, col_n = "◆", (255, 235, 110)
                            elif is_head and ti == self.turn:
                                ch_n, col_n = "@", (255, 255, 255)
                            else:
                                ch_n, col_n = "●", lbl_col
                            put(row_ptr, cx, ch_n, col_n, shake=False)
                            if ti + 1 < len(path) and cx + 1 < w - 2:
                                put(row_ptr, cx + 1, "─", lbl_col, shake=False)
                        elif not is_head and alive and len(path) > 0:
                            # Parked phantom continues holding its final tile!
                            p = path[-1]
                            is_plate = (p in self.plates1 or p in self.plates2)
                            ch_n = "═" if is_plate else "·"
                            col_n = (85, 235, 165) if is_plate else (48, 120, 155)
                            put(row_ptr, cx, ch_n, col_n, shake=False)
                            if cx + 1 < w - 2:
                                put(row_ptr, cx + 1, ch_n if is_plate else " ", col_n, shake=False)
                        elif ti == self.turn:
                            put(row_ptr, cx, "│", (55, 70, 95), shake=False)
                    row_ptr += 1

        # Particles & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px))))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Bottom playfield row (h - 1): Git status / hint bar
        msg = self.log_msg[: max(1, w - 2)]
        put_str(h - 1, 1, msg, self.log_rgb)

        # Row 0: Top HUD
        pips = "●" * self.integrity + "○" * max(0, 3 - self.integrity)
        st_tag = f" x{self.streak}" if self.streak > 1 else ""
        left_h = (
            f"CHRONO-DIFF · L{self.lvl_idx + 1}:{self.lvl_name}{st_tag}"
            if not self.auto_mode
            else f"AUTO DEMO · CHRONO L{self.lvl_idx + 1}"
        )
        right_h = f"HP {pips} · SCR {int(self.score)} · BEST {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = left_h[: max(8, w - len(right_h) - 3)]
        put_str(0, 1, left_h, (105, 235, 255))
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            if rhx + i < w:
                put(0, rhx + i, ch, (255, 230, 110), shake=False)

        rows = []
        for r in range(h):
            if not use_color:
                rows.append("".join(chars[r]))
                continue
            out, cur_fg, cur_bg = [], None, None
            for c in range(w):
                ch, fg, bg = chars[r][c], fgs[r][c], tuple(bgs[r][c])
                if fg != cur_fg or bg != cur_bg:
                    codes = []
                    if bg != cur_bg:
                        codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                        cur_bg = bg
                    if fg != cur_fg:
                        codes.append("39" if fg is None else f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        # Bottom rail (row height + 1): Git timeline scrubber
        fill = int(round((min(self.turn, 16) / 16.0) * w))
        if not use_color:
            rows.append(("━" * fill) + ("─" * (w - fill)))
            return rows
        rail = []
        if fill > 0:
            r_col = "245;105;240" if self.conflicts else "80;235;255"
            rail.append(f"\x1b[38;2;{r_col};48;2;12;24;38m{'━' * fill}")
        if fill < w:
            rail.append(f"\x1b[38;2;42;56;85;48;2;9;12;22m{'─' * (w - fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
