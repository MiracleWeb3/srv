import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


# Symbol catalog: id -> (glyph, name, base_val, fg_rgb, bg_rgb, desc)
# Strictly width-1 safe ASCII/Geometric symbols!
SYMBOLS = {
    "K": ("K", "KEY", 2, (255, 228, 85), (62, 48, 16), "Opens ▣ +50"),
    "B": ("▣", "CHEST", 3, (255, 168, 65), (68, 36, 18), "+50 w/ Key K"),
    "C": ("C", "CAT", 3, (195, 165, 255), (44, 30, 68), "Drinks M +25"),
    "M": ("M", "MILK", 2, (235, 245, 255), (36, 48, 64), "+25 w/ Cat C"),
    "S": ("★", "SUN", 4, (255, 240, 75), (72, 56, 14), "x2 adj ✦ Flwr"),
    "F": ("✦", "FLOWER", 5, (255, 115, 210), (66, 22, 52), "x2 per adj ★"),
    "O": ("◉", "COIN", 10, (255, 215, 65), (58, 46, 14), "Flat +10 CR"),
    "G": ("◆", "GEM", 8, (85, 255, 175), (16, 54, 42), "+4/adj ◆"),
    ".": ("▪", "EMPTY", 0, (55, 64, 84), (16, 18, 28), "Empty"),
}

SHOP_POOL = ["K", "B", "C", "M", "S", "F", "O", "G"]
GRID_R, GRID_C = 4, 5


class Game:
    TITLE = "SYMBOLIC DEBT"
    CONTROLS = "[Space] Spin/Pick · [←/→] Магазин · [↑] Удалить · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx
        self.best = 1000
        self.score = 1000.0

        self.coins = 0
        self.total_earned = 0
        self.rent_num = 1
        self.rent_due = 80
        self.spins_left = 5
        self.rem_tokens = 1
        self.deck = []
        self.grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.final_grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.glow_cells = set()

        self.phase = "SPIN"  # SPIN | ANIM | SHOP | EVICTED
        self.anim_t = 0.0
        self.anim_dur = 0.48
        self.shop_choices = []
        self.shop_cur = 0
        self.last_gain = 0
        self.syn_log = "K+▣ +50 · C+M +25 · ★x2✦ · ◉+10"
        self.syn_feed = []
        self.banner = "[Space] SPIN THE REELS!"
        self.banner_rgb = (135, 225, 250)

        self.wait_t = 0.0
        self.auto_cd = 0.65
        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.bloom_rgb = (255, 235, 95)
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.particles = []
        self.popups = []
        self._reset_run()

    def _popup(self, x, y, text, rgb):
        self.popups.append([x, y, text, rgb, 1.15, 1.15])

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.54)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "★", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _reset_run(self):
        self.coins = 20
        self.total_earned = 0
        self.rent_num = 1
        self.rent_due = 80
        self.spins_left = 5
        self.rem_tokens = 1
        self.deck = ["O", "K", "B", "C", "M", "S", "F", "F"]
        self.grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.glow_cells = set()
        self.phase = "SPIN"
        self.last_gain = 0
        self.syn_log = "K+▣ +50 · C+M +25 · ★x2✦ · ◉+10"
        self.syn_feed = ["BUILD A SYNERGY ENGINE!", "K+▣ +50 · C+M +25 · ★x2✦"]
        self.banner = "[Space] SPIN REELS (5 SPINS TO RENT 80)"
        self.banner_rgb = (135, 225, 250)
        self._fill_grid_preview()

    def _fill_grid_preview(self):
        slots = list(self.deck[: GRID_R * GRID_C])
        while len(slots) < GRID_R * GRID_C:
            slots.append(".")
        random.shuffle(slots)
        for r in range(GRID_R):
            for c in range(GRID_C):
                self.grid[r][c] = slots[r * GRID_C + c]

    def _start_spin(self, from_user=False):
        if self.phase != "SPIN":
            return
        pool = list(self.deck)
        if len(pool) > GRID_R * GRID_C:
            picked = random.sample(pool, GRID_R * GRID_C)
        else:
            picked = pool + ["."] * (GRID_R * GRID_C - len(pool))
        random.shuffle(picked)
        self.final_grid = [[picked[r * GRID_C + c] for c in range(GRID_C)] for r in range(GRID_R)]
        self.phase = "ANIM"
        self.anim_t = self.anim_dur
        self.glow_cells = set()
        if from_user:
            self.sfx.play("select")

    def _resolve_spin(self, from_user=False):
        for r in range(GRID_R):
            for c in range(GRID_C):
                self.grid[r][c] = self.final_grid[r][c]

        # Deterministic Multi-Phase Synergy Resolution!
        consumed = set()
        self.glow_cells = set()
        syn_gain = 0
        syn_notes = []
        feed = []

        def adj_cells(r0, c0):
            for dr in (-1, 0, 1):
                for dc in (-1, 0, 1):
                    if dr == 0 and dc == 0:
                        continue
                    nr, nc = r0 + dr, c0 + dc
                    if 0 <= nr < GRID_R and 0 <= nc < GRID_C:
                        yield nr, nc

        # Phase 1: Consumption (top->bottom, left->right)
        for r in range(GRID_R):
            for c in range(GRID_C):
                if (r, c) in consumed:
                    continue
                sym = self.grid[r][c]
                if sym == "K":
                    for nr, nc in adj_cells(r, c):
                        if (nr, nc) not in consumed and self.grid[nr][nc] == "B":
                            consumed.add((r, c))
                            consumed.add((nr, nc))
                            self.glow_cells.add((r, c))
                            self.glow_cells.add((nr, nc))
                            syn_gain += 50
                            syn_notes.append("K+▣+50")
                            feed.append("KEY OPENED CHEST ▣! +50")
                            if "K" in self.deck:
                                self.deck.remove("K")
                            if "B" in self.deck:
                                self.deck.remove("B")
                            break
                elif sym == "C":
                    for nr, nc in adj_cells(r, c):
                        if (nr, nc) not in consumed and self.grid[nr][nc] == "M":
                            consumed.add((nr, nc))
                            self.glow_cells.add((r, c))
                            self.glow_cells.add((nr, nc))
                            syn_gain += 25
                            syn_notes.append("C+M+25")
                            feed.append("CAT DRANK MILK M! +25")
                            if "M" in self.deck:
                                self.deck.remove("M")
                            break

        # Phase 2: Base payout + Adjacency Auras (Sun ★ x2 adjacent Flower ✦; Gem ◆ +4/adj ◆)
        base_gain = 0
        sun_hits = 0
        gem_bonus = 0
        for r in range(GRID_R):
            for c in range(GRID_C):
                if (r, c) in consumed:
                    continue
                sym = self.grid[r][c]
                if sym == ".":
                    continue
                val = SYMBOLS[sym][2]
                if sym == "F":
                    suns = sum(1 for nr, nc in adj_cells(r, c) if (nr, nc) not in consumed and self.grid[nr][nc] == "S")
                    if suns > 0:
                        val *= (2 ** suns)
                        sun_hits += 1
                        self.glow_cells.add((r, c))
                        for nr, nc in adj_cells(r, c):
                            if self.grid[nr][nc] == "S":
                                self.glow_cells.add((nr, nc))
                elif sym == "G":
                    gems = sum(1 for nr, nc in adj_cells(r, c) if (nr, nc) not in consumed and self.grid[nr][nc] == "G")
                    if gems > 0:
                        val += 4 * gems
                        gem_bonus += 4 * gems
                        self.glow_cells.add((r, c))
                base_gain += val

        if sun_hits > 0:
            syn_notes.append(f"★x2✦({sun_hits})")
            feed.append(f"SUN ★ BOOSTED {sun_hits} FLOWER ✦!")
        if gem_bonus > 0:
            syn_notes.append(f"◆+{gem_bonus}")
            feed.append(f"GEM CLUSTER BONUS +{gem_bonus}")

        gain = base_gain + syn_gain
        self.last_gain = gain
        self.coins += gain
        self.total_earned += gain
        self.spins_left -= 1
        self.syn_log = f"SPIN +{gain}: " + (" · ".join(syn_notes[:3]) if syn_notes else "BASE PAY")
        feed.insert(0, f"TOTAL SPIN PAYOUT: +{gain} CR")
        self.syn_feed = feed[:5]

        if syn_gain >= 50 or gain >= 65:
            self.hitstop_t = 0.08
            self.bloom_t = 0.45
            self.bloom_rgb = (255, 235, 95)
            self.border_flash = 0.30
            self.border_flash_col = 226
            self._popup(self.w * 0.28, self.h * 0.45, f"+{gain} CR!!", (255, 240, 95))
            self._sparks(self.w * 0.28, self.h * 0.45, 20, (255, 240, 110), (255, 125, 200))
            if from_user:
                self.sfx.play("win")
        elif gain > 0:
            self._popup(self.w * 0.28, self.h * 0.45, f"+{gain} CR", (135, 255, 185))
            self._sparks(self.w * 0.28, self.h * 0.45, 9, (140, 255, 185), (65, 195, 145))
            if from_user:
                self.sfx.play("coin")

        self.score = float(1000 + self.total_earned)
        if not self.auto_mode:
            self.best = max(self.best, 1000 + self.total_earned)

        if self.spins_left <= 0:
            if self.coins >= self.rent_due:
                self.coins -= self.rent_due
                self.rent_num += 1
                self.rent_due = int(self.rent_due * 1.48 + 35)
                self.spins_left = 5
                self.rem_tokens += 1
                self.hitstop_t = 0.10
                self.bloom_t = 0.55
                self.bloom_rgb = (105, 255, 170)
                self.border_flash = 0.36
                self.border_flash_col = 82
                self._popup(self.w * 0.5, self.h * 0.38, "★ RENT PAID! ★", (120, 255, 175))
                self._sparks(self.w * 0.5, self.h * 0.45, 24, (125, 255, 175), (255, 235, 95))
                if from_user:
                    self.sfx.play("win")
                self._open_shop(rent_paid=True)
            else:
                self.phase = "EVICTED"
                self.wait_t = 0.0
                self.shake_t = 0.28
                self.shake_mag = 1.5
                self.bloom_t = 0.35
                self.bloom_rgb = (255, 60, 85)
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.banner = f"EVICTED! SHORT {self.rent_due - self.coins} CR · [Space] NEW RUN"
                self.banner_rgb = (255, 80, 105)
                if from_user:
                    self.sfx.play("crash")
        else:
            self._open_shop(rent_paid=False)

    def _open_shop(self, rent_paid=False):
        self.phase = "SHOP"
        self.shop_choices = random.sample(SHOP_POOL, 3)
        self.shop_cur = 0
        prefix = f"RENT #{self.rent_num - 1} PAID! " if rent_paid else ""
        self.banner = f"{prefix}[←/→] PICK SYMBOL · [Space] ADD · [↓] SKIP · [↑] TRIM"
        self.banner_rgb = (120, 255, 170) if rent_paid else (255, 225, 105)

    def _pick_shop(self, skip=False, from_user=False):
        if not skip and self.shop_choices:
            chosen = self.shop_choices[self.shop_cur]
            self.deck.append(chosen)
            if from_user:
                self.sfx.play("jump")
        elif from_user:
            self.sfx.play("select")
        self.phase = "SPIN"
        self.banner = f"[Space] SPIN ({self.spins_left} LEFT TO RENT {self.rent_due})"
        self.banner_rgb = (135, 225, 250)

    def _remove_weakest(self, from_user=False):
        if self.rem_tokens <= 0 or len(self.deck) <= 4:
            return
        weak = min(self.deck, key=lambda s: SYMBOLS[s][2])
        self.deck.remove(weak)
        self.rem_tokens -= 1
        self.syn_log = f"TRIMMED {SYMBOLS[weak][1]} · DECK {len(self.deck)}"
        self.syn_feed.insert(0, f"REMOVED {SYMBOLS[weak][1]} (DECK {len(self.deck)})")
        if from_user:
            self.sfx.play("slash")

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.best = 1000
            self.score = 1000.0
            self._reset_run()

    def on_key(self, action):
        self._take_control()
        if self.phase == "EVICTED":
            if action in ("action", "jump", "down", "right", "left"):
                self._reset_run()
                self.sfx.play("select")
            return
        if self.phase == "ANIM":
            if action == "action":
                self.anim_t = 0.0
                self._resolve_spin(from_user=True)
            return
        if self.phase == "SPIN":
            if action in ("action", "right"):
                self._start_spin(from_user=True)
            elif action == "jump":
                self._remove_weakest(from_user=True)
        elif self.phase == "SHOP":
            if action == "left":
                self.shop_cur = (self.shop_cur - 1) % 3
                self.sfx.play("select")
            elif action == "right":
                self.shop_cur = (self.shop_cur + 1) % 3
                self.sfx.play("select")
            elif action == "action":
                self._pick_shop(skip=False, from_user=True)
            elif action in ("down", "slow"):
                self._pick_shop(skip=True, from_user=True)
            elif action == "jump":
                self._remove_weakest(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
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
            [p[0], p[1] - 2.2 * dt, p[2], p[3], p[4] - dt, p[5]]
            for p in self.popups if p[4] - dt > 0
        ]

        if self.phase == "ANIM":
            self.anim_t -= dt
            # Staggered left-to-right column reel lock!
            elapsed = self.anim_dur - self.anim_t
            locked_cols = int(elapsed / (self.anim_dur / (GRID_C + 0.4)))
            for r in range(GRID_R):
                for c in range(GRID_C):
                    if c < locked_cols:
                        self.grid[r][c] = self.final_grid[r][c]
                    elif random.random() < 0.55:
                        self.grid[r][c] = random.choice(SHOP_POOL + ["."])
            if self.anim_t <= 0:
                self._resolve_spin(from_user=not self.auto_mode)
            return

        if self.phase == "EVICTED":
            self.wait_t += dt
            if self.auto_mode and self.wait_t >= 1.5:
                self._reset_run()
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0:
                self.auto_cd = 0.72
                if self.phase == "SPIN":
                    self._start_spin(from_user=False)
                elif self.phase == "SHOP":
                    best_i = 0
                    best_v = -1
                    for i, s in enumerate(self.shop_choices):
                        v = SYMBOLS[s][2]
                        if s == "K" and "B" in self.deck:
                            v += 25
                        elif s == "B" and "K" in self.deck:
                            v += 25
                        elif s == "S" and "F" in self.deck:
                            v += 20
                        elif s == "F" and "S" in self.deck:
                            v += 20
                        elif s == "C" and "M" in self.deck:
                            v += 15
                        if v > best_v:
                            best_v = v
                            best_i = i
                    self.shop_cur = best_i
                    self._pick_shop(skip=False, from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Dark cyber-arcade slot cabinet with violet spotlight & bloom
        bgs = []
        cx_l, cy_l = w * 0.30, h * 0.48
        bm = min(1.0, self.bloom_t / 0.45) * 0.22 if self.bloom_t > 0 else 0.0
        for r in range(h):
            row_bg = []
            for c in range(w):
                if r == 0:
                    row_bg.append([14, 10, 22])
                    continue
                dx = (c - cx_l) / max(1.0, w * 0.56)
                dy = (r - cy_l) / max(1.0, h * 0.64)
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                br = 11 + glow * 14
                bg_ = 9 + glow * 10
                bb = 20 + glow * 22
                if bm > 0:
                    br += self.bloom_rgb[0] * bm * glow
                    bg_ += self.bloom_rgb[1] * bm * glow
                    bb += self.bloom_rgb[2] * bm * glow
                row_bg.append([_clamp(br), _clamp(bg_), _clamp(bb)])
            bgs.append(row_bg)

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        def put_str(r, c, txt, fg, shake=False, bg_override=None, max_x=None):
            lim = w if max_x is None else min(w, max_x)
            for i, ch in enumerate(txt):
                if c + i >= lim:
                    break
                put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        pct = min(1.0, self.coins / max(1, self.rent_due))
        rcol = (120, 255, 165) if self.coins >= self.rent_due else (255, 165, 95)

        if h < 12:
            # Compact 7..11 row fallback
            gx0 = 2
            for r in range(GRID_R):
                for c in range(GRID_C):
                    sym = self.grid[r][c]
                    glyph, _, _, sfg, sbg, _ = SYMBOLS[sym]
                    cx = gx0 + c * 5
                    is_glow = (r, c) in self.glow_cells
                    bg_tile = (min(255, sbg[0] + 45), min(255, sbg[1] + 45), min(255, sbg[2] + 35)) if is_glow else sbg
                    tok = f"✦{glyph}✦" if is_glow else f" {glyph} "
                    put(1 + r, cx, " ", sfg, bg_override=bg_tile)
                    for k, ch in enumerate(tok):
                        put(1 + r, cx + 1 + k, ch, (255, 252, 210) if is_glow else sfg, bg_override=bg_tile)

            rx = 28
            for r in range(1, min(5, h - 1)):
                put(r, rx - 1, "│", (58, 48, 86), shake=False)
            bar_w = max(6, min(10, w - rx - 14))
            fill = int(round(pct * bar_w))
            put_str(1, rx, f"RENT#{self.rent_num} {self.coins}/{self.rent_due}", rcol, max_x=w - 1)
            if rx + 15 + bar_w < w:
                put_str(1, w - bar_w - 1, "█" * fill + "░" * (bar_w - fill), rcol, max_x=w - 1)
            put_str(2, rx, f"SPINS:{self.spins_left}/5 DECK:{len(self.deck)} RM:{self.rem_tokens}", (145, 215, 245), max_x=w - 1)
            put_str(3, rx, self.syn_log[: max(1, w - rx - 1)], (255, 225, 110), max_x=w - 1)
            put_str(4, rx, "K+▣:50 C+M:25 ★x2✦ ◉:10", (175, 165, 215), max_x=w - 1)

            if self.phase == "SHOP" and self.shop_choices:
                sx = 2
                put_str(5, sx, "SHOP:", (255, 225, 95))
                sx += 6
                for i, sid in enumerate(self.shop_choices):
                    g, nm, val, sfg, _, _ = SYMBOLS[sid]
                    sel = i == self.shop_cur
                    tok = f"[{g} {nm} +{val}]" if sel else f" {g} {nm} +{val} "
                    put_str(5, sx, tok, (255, 250, 150) if sel else sfg, bg_override=(85, 62, 24) if sel else None, max_x=w - 1)
                    sx += len(tok) + 1
            else:
                tip = "SYNERGIES: [K]KEY+[▣]CHEST +50 · [C]CAT+[M]MILK +25 · [★]SUN x2 [✦]FLOWER"
                tip = tip[: w - 2]
                put_str(5, max(1, (w - len(tip)) // 2), tip, (160, 195, 230))
        else:
            # Spacious Framed 5x4 Slot Machine Cabinet Mode (h in 12..22, w in 56..112)!
            big_cells = (h >= 17 and w >= 78)
            cell_w = 7 if (w >= 92 and big_cells) else 5
            cell_h = 3 if big_cells else 2  # 2 = shared horizontal dividers (9 rows total); 3 = full 13 rows!
            gx0 = 2
            gy0 = 1
            grid_w = GRID_C * (cell_w + 1) + 1
            grid_h = GRID_R * cell_h + 1

            # Draw crisp framed 5x4 slot grid
            frame_col = (135, 95, 195)
            # Top border
            top_line = "┌" + "┬".join("─" * cell_w for _ in range(GRID_C)) + "┐"
            put_str(gy0, gx0, top_line, frame_col, shake=True)

            for r in range(GRID_R):
                row_y = gy0 + 1 + r * cell_h
                for sub in range(cell_h - 1):
                    cy = row_y + sub
                    if cy >= h - 1:
                        break
                    put(cy, gx0, "│", frame_col)
                    for c in range(GRID_C):
                        sym = self.grid[r][c]
                        glyph, nm, val, sfg, sbg, _ = SYMBOLS[sym]
                        is_glow = (r, c) in self.glow_cells
                        bg_tile = (min(255, sbg[0] + 55), min(255, sbg[1] + 55), min(255, sbg[2] + 40)) if is_glow else sbg
                        cx = gx0 + 1 + c * (cell_w + 1)
                        if sub == 0:
                            if is_glow:
                                mid = f"✦{glyph}✦"
                            else:
                                mid = f" {glyph} "
                            cell_s = f"{mid:^{cell_w}s}"[:cell_w]
                            put_str(cy, cx, cell_s, (255, 252, 210) if is_glow else sfg, shake=True, bg_override=bg_tile)
                        else:
                            # 2nd row inside tall cell shows base payout tag (`+10` / `KEY`)
                            sub_s = (f"+{val}" if val > 0 else "·") if cell_w < 7 else (f"{nm[:4]}+{val}" if val > 0 else "·")
                            put_str(cy, cx, f"{sub_s:^{cell_w}s}"[:cell_w], (225, 215, 185) if val > 0 else (55, 62, 82), shake=True, bg_override=bg_tile)
                        put(cy, cx + cell_w, "│", frame_col)

                # Horizontal divider or bottom border
                div_y = row_y + (cell_h - 1)
                if div_y < h - 1:
                    if r < GRID_R - 1:
                        div_line = "├" + "┼".join("─" * cell_w for _ in range(GRID_C)) + "┤"
                    else:
                        div_line = "└" + "┴".join("─" * cell_w for _ in range(GRID_C)) + "┘"
                    put_str(div_y, gx0, div_line, frame_col, shake=True)

            # Right Panel: Rent Meter + Deck Composition + Synergy Feed
            rx = gx0 + grid_w + 2
            if rx < w - 12:
                pw = w - rx - 1
                put_str(1, rx, f"RENT DEADLINE #{self.rent_num}", (255, 215, 105), max_x=w - 1)
                bar_w = max(8, min(18, pw - 10))
                fill = int(round(pct * bar_w))
                put_str(2, rx, "█" * fill + "░" * (bar_w - fill) + f" {self.coins}/{self.rent_due}", rcol, max_x=w - 1)
                put_str(3, rx, f"SPINS LEFT: {self.spins_left}/5 · TRIM TOKENS: {self.rem_tokens}", (135, 225, 250), max_x=w - 1)
                put_str(4, rx, "─" * min(pw, 30), (75, 58, 112), max_x=w - 1)
                put_str(5, rx, "SYNERGY ENGINE LOG", (255, 190, 235), max_x=w - 1)
                for fi, ftxt in enumerate(self.syn_feed[:4]):
                    if 6 + fi < h - 4:
                        col_f = (255, 238, 110) if fi == 0 else (185, 215, 240)
                        put_str(6 + fi, rx, ftxt[:pw], col_f, max_x=w - 1)

                # Deck Composition Histogram
                deck_r = min(h - 5, 11)
                if deck_r < h - 3:
                    counts = {}
                    for s in self.deck:
                        counts[s] = counts.get(s, 0) + 1
                    hist_s = " ".join(f"{SYMBOLS[k][0]}x{v}" for k, v in sorted(counts.items()))
                    put_str(deck_r, rx, f"DECK ({len(self.deck)}): {hist_s}"[:pw], (155, 235, 200), max_x=w - 1)
                if deck_r + 1 < h - 3:
                    put_str(deck_r + 1, rx, "K+▣+50 · C+M+25 · ★x2✦ · ◆+4/adj"[:pw], (165, 155, 205), max_x=w - 1)

            # Bottom Shop / Drafting Tray (Rows grid_y_end+1 .. h-2)
            shop_r = min(h - 4, gy0 + grid_h)
            if self.phase == "SHOP" and self.shop_choices and shop_r + 2 < h:
                card_w = min(22, max(16, (w - 8) // 3))
                sgap = 2
                tot_sw = 3 * card_w + 2 * sgap
                sx0 = max(2, (w - tot_sw) // 2)
                for i, sid in enumerate(self.shop_choices):
                    g, nm, val, sfg, sbg, desc = SYMBOLS[sid]
                    sel = i == self.shop_cur
                    sx = sx0 + i * (card_w + sgap)
                    iw = card_w - 2
                    bdr = (255, 240, 105) if sel else (88, 72, 128)
                    bg_c = (72, 54, 22) if sel else (20, 16, 36)
                    put_str(shop_r, sx, "┌" + "─" * iw + "┐", bdr, bg_override=bg_c)
                    hdr = f"{'▶' if sel else ' '}{g} {nm} +{val}"[:iw]
                    put(shop_r + 1, sx, "│", bdr, shake=False, bg_override=bg_c)
                    put_str(shop_r + 1, sx + 1, f"{hdr:<{iw}s}"[:iw], (255, 248, 155) if sel else sfg, bg_override=bg_c)
                    put(shop_r + 1, sx + card_w - 1, "│", bdr, shake=False, bg_override=bg_c)
                    if shop_r + 3 < h:
                        put(shop_r + 2, sx, "│", bdr, shake=False, bg_override=bg_c)
                        put_str(shop_r + 2, sx + 1, f"{desc:^{iw}s}"[:iw], (220, 215, 235), bg_override=bg_c)
                        put(shop_r + 2, sx + card_w - 1, "│", bdr, shake=False, bg_override=bg_c)
                        put_str(shop_r + 3, sx, "└" + "─" * iw + "┘", bdr, bg_override=bg_c)
                    else:
                        put_str(shop_r + 2, sx, "└" + "─" * iw + "┘", bdr, bg_override=bg_c)
            elif h - 2 > gy0 + grid_h - 1:
                if w >= 94:
                    tip = "SYNERGIES: [K]KEY+[▣]CHEST +50 · [C]CAT+[M]MILK +25 · [★]SUN x2 [✦]FLOWER · [◆]GEM +4/ADJ"
                else:
                    tip = "SYNERGIES: K+▣ +50 · C+M +25 · ★x2✦ · ◆+4/ADJ · ◉+10"
                tip = tip[: w - 2]
                put_str(h - 2, max(1, (w - len(tip)) // 2), tip, (165, 195, 235))

        # Row h-1: Banner
        btxt = self.banner[: w - 2]
        put_str(h - 1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, col, ttl, mttl in self.popups:
            pr = int(round(py))
            pc = max(1, int(round(px)) - len(txt) // 2)
            fade = max(0.25, ttl / max(0.01, mttl))
            pcol = (_clamp(col[0] * fade), _clamp(col[1] * fade), _clamp(col[2] * fade))
            if 1 <= pr < h - 1:
                put_str(pr, pc, txt, pcol)

        # Row 0: HUD
        left_h = f"SYMBOLIC DEBT · RENT #{self.rent_num} ({self.rent_due} CR)" if not self.auto_mode else "AUTO DEMO · SLOT DECKBUILDER"
        put_str(0, 1, left_h, (255, 185, 235))
        right_h = f"CR {self.coins} · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        put_str(0, rhx, right_h, (255, 235, 110))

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
                        codes.append(f"48;2;{_clamp(bg[0])};{_clamp(bg[1])};{_clamp(bg[2])}")
                        cur_bg = bg
                    if fg != cur_fg:
                        if fg is None:
                            codes.append("39")
                        else:
                            codes.append(f"38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        if not use_color:
            rows.append("═" * w)
            return rows
        rows.append(f"\x1b[38;2;205;115;235;48;2;18;12;28m{'▀' * w}\x1b[0m")
        return rows
