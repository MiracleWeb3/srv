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


DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

DIE_7x5 = {
    1: ("┌─────┐", "│     │", "│  ●  │", "│     │", "└─────┘"),
    2: ("┌─────┐", "│ ●   │", "│     │", "│   ● │", "└─────┘"),
    3: ("┌─────┐", "│ ●   │", "│  ●  │", "│   ● │", "└─────┘"),
    4: ("┌─────┐", "│ ● ● │", "│     │", "│ ● ● │", "└─────┘"),
    5: ("┌─────┐", "│ ● ● │", "│  ●  │", "│ ● ● │", "└─────┘"),
    6: ("┌─────┐", "│ ● ● │", "│ ● ● │", "│ ● ● │", "└─────┘"),
}

# Exact Farkle/Zonk bust probabilities for N active dice (with Straight & 3-Pairs on 6)
ZONK_RISK = {
    1: 66.7,
    2: 44.4,
    3: 27.8,
    4: 15.7,
    5: 7.7,
    6: 2.3,
}


def _score_exact_subset(vals):
    """Return (points, label) ONLY if every die in `vals` is part of a valid scoring combo."""
    n = len(vals)
    if n == 0:
        return 0, ""
    cnt = [0] * 7
    for v in vals:
        cnt[v] += 1

    best_pts = 0
    best_lbl = ""

    # 6-dice specials
    if n == 6:
        if all(cnt[f] == 1 for f in range(1, 7)):
            best_pts, best_lbl = 1500, "STRAIGHT!"
        elif sum(1 for f in range(1, 7) if cnt[f] == 3) == 2:
            best_pts, best_lbl = 2500, "2 TRIPLETS!"
        elif sum(1 for f in range(1, 7) if cnt[f] == 2) == 3:
            best_pts, best_lbl = 750, "3 PAIRS"

    # Standard additive scoring (must consume ALL dice in subset!)
    pts = 0
    parts = []
    valid = True
    for f in range(1, 7):
        c = cnt[f]
        if c == 0:
            continue
        if c >= 3:
            base = 1000 if f == 1 else f * 100
            pts += base * (1 << (c - 3))
            parts.append(f"{c}x{f}")
        elif f == 1:
            pts += c * 100
            parts.append("1" if c == 1 else f"{c}x1")
        elif f == 5:
            pts += c * 50
            parts.append("5" if c == 1 else f"{c}x5")
        else:
            valid = False
            break

    if valid and pts > best_pts:
        best_pts = pts
        best_lbl = "+".join(parts)

    return best_pts, best_lbl


def _find_options(active_dice):
    """Bitmask search over all 2^k - 1 subsets returning top strategic keep options."""
    k = len(active_dice)
    best_by_key = {}
    for mask in range(1, 1 << k):
        sub = tuple(active_dice[i] for i in range(k) if mask & (1 << i))
        pts, lbl = _score_exact_subset(sub)
        if pts <= 0:
            continue
        idxs = tuple(i for i in range(k) if mask & (1 << i))
        key = (pts, len(sub), tuple(sorted(sub)))
        if key not in best_by_key:
            best_by_key[key] = (pts, idxs, lbl)

    if not best_by_key:
        return []

    opts = list(best_by_key.values())
    # Sort: highest score first (preferring Hot Dice all-k, otherwise fewer dice used to keep more dice!)
    opts.sort(key=lambda o: (-o[0], 0 if len(o[1]) == k else len(o[1])))

    # Deduplicate to keep distinct strategic choices (best combo + lower-risk keep-fewer choices)
    selected = [opts[0]]
    seen_left = {k - len(opts[0][1])}
    for o in opts[1:]:
        left = k - len(o[1])
        if left not in seen_left:
            selected.append(o)
            seen_left.add(left)
        if len(selected) >= 4:
            break
    return selected


class Game:
    TITLE = "FARKLE // ZONK"
    CONTROLS = "[Space] Бросок/Взять · [c/x] В Банк · [←/→] Комбо · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22
        self.sfx = sfx

        self.target = 5000
        self.total_score = 0
        self.turn_pool = 0
        self.turn_num = 1
        self.hot_streak = 0
        self.zonks = 0
        self.best = 1000
        self.score = 1000.0

        self.active_count = 6
        self.active_dice = [1, 5, 4, 4, 4, 2]
        self.disp_dice = [1, 5, 4, 4, 4, 2]
        self.kept_dice = []
        self.options = []      # [(pts, idxs, label)]
        self.opt_idx = 0

        self.state = "READY"   # READY | ROLLING | DECIDE | ZONK | VICTORY
        self.state_t = 0.0
        self.roll_dur = 0.52

        self.banner = "RACE TO 5000+ PTS · [Space] ROLL 6 DICE!"
        self.banner_rgb = (255, 224, 110)
        self.last_combo_tag = ""

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.auto_cd = 0.55
        self.particles = []

    def _sparks(self, x, y, count, rgb0, rgb1=(185, 45, 35)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.55)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.target = 5000
            self.total_score = 0
            self.turn_pool = 0
            self.turn_num = 1
            self.hot_streak = 0
            self.zonks = 0
            self.best = 1000
            self.score = 1000.0
            self.active_count = 6
            self.kept_dice = []
            self.options = []
            self.state = "READY"
            self.banner = "RACE TO 5000 PTS! [Space] ROLL · [c/x] BANK"
            self.banner_rgb = (115, 245, 255)

    def _start_roll(self, from_user=False):
        if self.state == "ROLLING":
            return
        if self.active_count <= 0:
            self.active_count = 6
            self.kept_dice = []
        self.active_dice = [random.randint(1, 6) for _ in range(self.active_count)]
        self.disp_dice = list(self.active_dice)
        self.options = []
        self.opt_idx = 0
        self.state = "ROLLING"
        self.state_t = 0.0
        self.roll_dur = 0.50 if from_user else 0.42
        self.banner = f"ROLLING {self.active_count} DICE... (POOL: {self.turn_pool} PTS)"
        self.banner_rgb = (255, 215, 95)
        if from_user or not self.auto_mode:
            self.sfx.play("jump")

    def _finish_roll(self):
        self.disp_dice = list(self.active_dice)
        self.options = _find_options(self.active_dice)
        self.opt_idx = 0

        if not self.options:
            # ZONK! Lose entire unbanked turn pool!
            lost = self.turn_pool
            self.turn_pool = 0
            self.hot_streak = 0
            self.zonks += 1
            self.turn_num += 1
            self.state = "ZONK"
            self.state_t = 0.0
            self.banner = f"ZONK!! BUSTED! LOST {lost} UNBANKED PTS!" if lost > 0 else "ZONK!! ZERO SCORING DICE!"
            self.banner_rgb = (255, 75, 95)
            self.border_flash = 0.35
            self.border_flash_col = 196
            self.shake_t = 0.28
            self.shake_mag = 1.6
            self.crash_timer = 0.32
            self._sparks(self.w * 0.45, self.h * 0.38, 18, (255, 95, 85), (155, 20, 35))
            if not self.auto_mode:
                self.sfx.play("crash")
            self.auto_cd = 1.05
            return

        pts, idxs, lbl = self.options[0]
        self.last_combo_tag = lbl
        left = len(self.active_dice) - len(idxs)
        self.state = "DECIDE"
        self.state_t = 0.0
        if left == 0:
            self.banner = f"HOT DICE! {lbl} (+{pts}) -> ALL 6 RE-ROLL! [Space] ROLL · [c] BANK"
            self.banner_rgb = (255, 240, 90)
            self.border_flash = 0.32
            self.border_flash_col = 226
            self._sparks(self.w * 0.45, self.h * 0.38, 22, (255, 245, 115), (255, 130, 40))
            if not self.auto_mode:
                self.sfx.play("boost")
        else:
            self.banner = f"COMBO: {lbl} (+{pts}) · [Space] ROLL {left}D · [c] BANK {self.turn_pool + pts}"
            self.banner_rgb = (115, 250, 175)
            if not self.auto_mode:
                self.sfx.play("coin")
        self.auto_cd = 0.78

    def _apply_selected_keep(self):
        pts, idxs, lbl = self.options[self.opt_idx]
        self.turn_pool += pts
        for i in idxs:
            self.kept_dice.append(self.active_dice[i])
        rem = len(self.active_dice) - len(idxs)
        if rem == 0:
            # HOT DICE! Reset tray to 6 fresh dice while preserving turn_pool!
            self.hot_streak += 1
            self.active_count = 6
            self.kept_dice = []
        else:
            self.active_count = rem
        return pts, rem

    def _bank_turn(self, from_user=False):
        if self.state == "DECIDE" and self.options:
            self._apply_selected_keep()
        if self.turn_pool <= 0:
            return
        banked = self.turn_pool
        self.total_score += banked
        self.turn_pool = 0
        self.hot_streak = 0
        self.turn_num += 1
        self.active_count = 6
        self.kept_dice = []
        self.options = []
        self.best = max(self.best, int(self.total_score))
        self.score = float(max(1000, self.total_score))

        if self.total_score >= self.target:
            self.state = "VICTORY"
            self.state_t = 0.0
            self.banner = f"TARGET {self.target} CRUSHED ({self.total_score} PTS IN {self.turn_num - 1} TURNS)! [Space] NEXT"
            self.banner_rgb = (255, 242, 95)
            self.border_flash = 0.50
            self.border_flash_col = 226
            self.shake_t = 0.25
            self.shake_mag = 1.4
            self._sparks(self.w * 0.5, self.h * 0.45, 32, (255, 245, 115), (75, 245, 185))
            if from_user or not self.auto_mode:
                self.sfx.play("win")
            self.auto_cd = 1.5
        else:
            self.state = "READY"
            self.state_t = 0.0
            self.banner = f"BANKED +{banked} SAFE! TOTAL: {self.total_score}/{self.target} · [Space] ROLL"
            self.banner_rgb = (110, 245, 210)
            self.border_flash = 0.22
            self.border_flash_col = 82
            self._sparks(self.w * 0.72, self.h * 0.45, 14, (110, 255, 195), (45, 165, 235))
            if from_user or not self.auto_mode:
                self.sfx.play("coin")
            self.auto_cd = 0.70

    def on_key(self, action):
        self._take_control()
        if self.state == "ROLLING":
            return
        if self.state == "ZONK":
            if action in ("action", "jump", "slow"):
                self.active_count = 6
                self.kept_dice = []
                self._start_roll(from_user=True)
            return
        if self.state == "VICTORY":
            if action in ("action", "jump", "slow"):
                self.target += 5000
                self.state = "READY"
                self._start_roll(from_user=True)
            return
        if self.state == "READY":
            if action in ("action", "jump"):
                self._start_roll(from_user=True)
            elif action == "slow" and self.turn_pool > 0:
                self._bank_turn(from_user=True)
            return
        if self.state == "DECIDE":
            if action in ("left", "down"):
                if self.options:
                    self.opt_idx = (self.opt_idx - 1) % len(self.options)
                    self.sfx.play("select")
            elif action in ("right", "jump"):
                if self.options:
                    self.opt_idx = (self.opt_idx + 1) % len(self.options)
                    self.sfx.play("select")
            elif action == "action":
                if self.options:
                    self._apply_selected_keep()
                    self._start_roll(from_user=True)
            elif action == "slow":
                self._bank_turn(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.state_t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]

        if self.state == "ROLLING":
            if int(self.state_t * 26) != int((self.state_t - dt) * 26):
                self.disp_dice = [random.randint(1, 6) for _ in range(self.active_count)]
            if self.state_t >= self.roll_dur:
                self._finish_roll()
            return

        if self.state == "ZONK" and self.state_t >= 1.25 and not self.auto_mode:
            self.active_count = 6
            self.kept_dice = []
            self.state = "READY"
            self.banner = "FRESH TURN · 6 DICE READY · [Space] ROLL!"
            self.banner_rgb = (255, 224, 110)
            return

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                if self.state == "VICTORY":
                    self.target = 5000
                    self.total_score = 0
                    self.turn_num = 1
                    self.state = "READY"
                    self._start_roll(from_user=False)
                elif self.state == "ZONK":
                    self.active_count = 6
                    self.kept_dice = []
                    self.state = "READY"
                    self._start_roll(from_user=False)
                elif self.state == "READY":
                    self._start_roll(from_user=False)
                elif self.state == "DECIDE" and self.options:
                    pts, idxs, _ = self.options[0]
                    rem = len(self.active_dice) - len(idxs)
                    pool_after = self.turn_pool + pts
                    # Smart press-your-luck EV policy: always roll Hot Dice (0->6) or >=3 dice unless pool huge
                    if rem == 0 or (rem >= 3 and pool_after < 850) or (rem == 2 and pool_after < 400):
                        self._apply_selected_keep()
                        self._start_roll(from_user=False)
                    else:
                        self._bank_turn(from_user=False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        # Warm obsidian-amber arcade dice parlor
        bgs = [[[13, 11, 20] if r == 0 else [12, 10 + (r % 2), 20] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min, r_max = max(1, r0 - rad_r), min(h - 1, r0 + rad_r)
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

        def put(r, c, ch, fg, bg=None, shake=True):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg is not None:
                    bgs[r][c] = [_clamp(bg[0]), _clamp(bg[1]), _clamp(bg[2])]

        def put_str(r, c, txt, fg, bg=None, shake=True):
            for i, ch in enumerate(txt):
                put(r, c + i, ch, fg, bg=bg, shake=shake)

        def draw_box(r0, c0, bw, bh, title, border_fg, fill_bg):
            for cc in range(c0, min(w, c0 + bw)):
                put(r0, cc, "─", border_fg, bg=fill_bg, shake=False)
                put(r0 + bh - 1, cc, "─", border_fg, bg=fill_bg, shake=False)
            for rr in range(r0 + 1, min(h, r0 + bh - 1)):
                put(rr, c0, "│", border_fg, bg=fill_bg, shake=False)
                put(rr, c0 + bw - 1, "│", border_fg, bg=fill_bg, shake=False)
                for cc in range(c0 + 1, min(w - 1, c0 + bw - 1)):
                    put(rr, cc, " ", border_fg, bg=fill_bg, shake=False)
            put(r0, c0, "╭", border_fg, bg=fill_bg, shake=False)
            put(r0, c0 + bw - 1, "╮", border_fg, bg=fill_bg, shake=False)
            put(r0 + bh - 1, c0, "╰", border_fg, bg=fill_bg, shake=False)
            put(r0 + bh - 1, c0 + bw - 1, "╯", border_fg, bg=fill_bg, shake=False)
            if title:
                t_s = f" {title} "[: max(0, bw - 4)]
                put_str(r0, c0 + 2, t_s, border_fg, bg=fill_bg, shake=False)

        sel_idxs = set()
        sel_pts = 0
        sel_lbl = ""
        next_dice_cnt = self.active_count
        if self.state == "DECIDE" and self.options:
            sel_pts, idxs_t, sel_lbl = self.options[self.opt_idx]
            sel_idxs = set(idxs_t)
            rem = len(self.active_dice) - len(sel_idxs)
            next_dice_cnt = 6 if rem == 0 else rem
        risk_pct = ZONK_RISK.get(next_dice_cnt, 2.3)

        # Row 0: HUD
        left_h = f"RACE {self.target} · TURN #{self.turn_num}" if not self.auto_mode else f"AUTO DEMO · RACE {self.target}"
        right_h = f"SCORE {self.total_score} · BEST {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = f"T#{self.turn_num} /{self.target}"
        put_str(0, 1, left_h, (255, 205, 85) if not self.auto_mode else (105, 220, 250), shake=False)
        put_str(0, max(len(left_h) + 2, w - len(right_h) - 1), right_h, (255, 240, 125), shake=False)

        # Row 1: Status Banner
        btxt = self.banner[: max(1, w - 2)]
        put_str(1, max(1, (w - len(btxt)) // 2), btxt, self.banner_rgb, shake=False)

        if h < 12:
            # --- COMPACT MODE (7..11 rows) ---
            gcol = (255, 65, 85) if self.state == "ZONK" else ((255, 225, 85) if sel_idxs else (95, 190, 245))
            add_glow(3, 19, gcol, 2, 18, 0.28)

            # Rows 2-4 Left: Up to 6 crisp 5x3 Pip Dice (active + locked kept badges)
            for i in range(6):
                dx = 2 + i * 6
                if i < len(self.disp_dice):
                    val = self.disp_dice[i]
                    is_hi = (i in sel_idxs)
                    d_bg = (255, 225, 85) if is_hi else ((235, 95, 95) if self.state == "ZONK" else (225, 224, 232))
                    pip_fg = (185, 22, 34) if val in (1, 5) else (22, 22, 32)
                    edge_fg = (155, 118, 25) if is_hi else (130, 132, 148)
                    for ri in range(3):
                        for ci, ch in enumerate(DIE_5x3[val][ri]):
                            put(2 + ri, dx + ci, ch, pip_fg if ch == "●" else edge_fg, bg=d_bg if use_color else None)
                else:
                    k_idx = i - len(self.disp_dice)
                    kv = self.kept_dice[k_idx] if k_idx < len(self.kept_dice) else 0
                    put_str(3, dx, f"({kv})" if kv else " · ", (115, 145, 130), shake=False)

            # Rows 2-4 Right: Turn Pool + Next Risk
            rx = 39
            avail = max(10, w - rx - 1)
            if rx < w - 8:
                put_str(2, rx, f"POOL: +{self.turn_pool}"[:avail], (115, 245, 215), shake=False)
                if self.state == "DECIDE":
                    put_str(3, rx, f"+{sel_pts} ({sel_lbl})"[:avail], (255, 235, 95), shake=False)
                else:
                    put_str(3, rx, f"DICE: {self.active_count} READY"[:avail], (205, 210, 230), shake=False)
                r_col = (110, 245, 155) if risk_pct < 16 else ((255, 215, 85) if risk_pct < 35 else (255, 90, 105))
                hot_s = "HOT 6D!" if (self.state == "DECIDE" and len(sel_idxs) == len(self.active_dice)) else f"{next_dice_cnt}D"
                put_str(4, rx, f"ZONK: {risk_pct:.1f}% ({hot_s})"[:avail], r_col, shake=False)

            # Row 5: Option Selector
            if self.state == "DECIDE" and self.options:
                parts = []
                for idx, (pts, idxs_t, lbl) in enumerate(self.options):
                    rem = len(self.active_dice) - len(idxs_t)
                    tok = f"{lbl}:+{pts}({'HOT' if rem == 0 else f'{rem}D'})"
                    parts.append((f"[{tok}]" if idx == self.opt_idx else tok, idx == self.opt_idx))
                tot_l = sum(len(t) for t, _ in parts) + len(parts) - 1
                cx = max(1, (w - tot_l) // 2)
                for idx, (tok, sel) in enumerate(parts):
                    put_str(5, cx, tok[: max(0, w - cx - 1)], (18, 16, 22) if sel else (180, 188, 215),
                            bg=(255, 220, 82) if sel else None, shake=False)
                    cx += len(tok) + 1
            else:
                ref = "1=100 · 5=50 · 3xN=N×100 · 3x1=1000 · STRAIGHT=1500"
                put_str(5, max(1, (w - len(ref)) // 2), ref[: w - 2], (175, 185, 215), shake=False)

            # Row 6: Controls
            bank_amt = self.turn_pool + sel_pts
            c_txt = f"[Space] ROLL {next_dice_cnt}D · [c/x] BANK +{bank_amt} SAFE · [←/→] COMBO"
            if len(c_txt) > w - 2:
                c_txt = f"[Space]ROLL {next_dice_cnt}D · [c]BANK +{bank_amt}"
            put_str(6, max(1, (w - len(c_txt)) // 2), c_txt[: w - 2], (205, 225, 235), shake=False)
        else:
            # --- LUSH TALL MODE (12..22 rows, width 56..112) ---
            gcol = (255, 60, 85) if self.state == "ZONK" else ((255, 220, 75) if sel_idxs else (85, 195, 250))
            add_glow(5, w // 2, gcol, 4, 26, 0.30)

            # Framed 6-Dice Farkle Tray! (7x5 giant dice on h >= 16, crisp 5x3 lifted dice on h 12..15)
            use_big_dice = (w >= 58 and h >= 16)
            die_w = 7 if use_big_dice else 5
            die_h = 5 if use_big_dice else 3
            die_gap = 2 if (w >= 68) else 1
            tray_inner_w = 6 * die_w + 5 * die_gap + 4
            tray_w = min(w - 4, max(tray_inner_w, 46))
            tray_h = die_h + (4 if h >= 14 else 3)
            tray_c = (w - tray_w) // 2
            tray_r = 2
            tray_title = f"FARKLE TRAY · {self.active_count} ACTIVE" + (f" · HOT x{self.hot_streak}" if self.hot_streak else "")
            t_fg = (255, 95, 110) if self.state == "ZONK" else (255, 205, 90)
            draw_box(tray_r, tray_c, tray_w, tray_h, tray_title, t_fg, (18, 28, 26))

            dice_start_c = tray_c + max(2, (tray_w - (6 * die_w + 5 * die_gap)) // 2)
            base_die_r = tray_r + (2 if tray_h >= die_h + 4 else 1)
            art_map = DIE_7x5 if use_big_dice else DIE_5x3
            for i in range(6):
                dx = dice_start_c + i * (die_w + die_gap)
                if i < len(self.disp_dice):
                    val = self.disp_dice[i]
                    is_hi = (i in sel_idxs)
                    lift = -1 if (is_hi and self.state == "DECIDE" and base_die_r > tray_r + 1) else 0
                    jit = int(round(math.sin(self.t * (34.0 + i * 5.0)))) if self.state == "ROLLING" else 0
                    d_bg = (255, 228, 88) if is_hi else ((230, 82, 92) if self.state == "ZONK" else (234, 230, 220))
                    pip_fg = (195, 24, 38) if val in (1, 5) else (22, 22, 32)
                    edge_fg = (160, 120, 22) if is_hi else (130, 128, 120)
                    for ri in range(die_h):
                        for ci, ch in enumerate(art_map[val][ri]):
                            put(base_die_r + lift + ri, dx + jit + ci, ch, pip_fg if ch == "●" else edge_fg, bg=d_bg if use_color else None)
                    if is_hi and self.state == "DECIDE" and base_die_r + die_h < tray_r + tray_h - 1:
                        put_str(base_die_r + die_h, dx + max(0, (die_w - 4) // 2), "KEEP", (255, 238, 95), bg=(18, 28, 26), shake=False)
                else:
                    k_idx = i - len(self.disp_dice)
                    kv = self.kept_dice[k_idx] if k_idx < len(self.kept_dice) else 0
                    put_str(base_die_r + die_h // 2, dx + max(0, (die_w - 5) // 2), f"[{kv}:OK]" if kv else "  ·  ", (110, 165, 145), bg=(18, 28, 26), shake=False)

            # Mid section: Turn Pool & Zonk Risk Bar (left) + Combo Selector (right)
            mid_r = tray_r + tray_h + (1 if h - (tray_r + tray_h) >= 6 else 0)
            if mid_r + 3 < h:
                half_w = (w - 6) // 2
                draw_box(mid_r, 2, half_w, 4, "TURN POOL & ZONK RISK", (110, 245, 215), (18, 16, 28))
                pool_s = f"POOL: {self.turn_pool} + TAKE: {sel_pts} = {self.turn_pool + sel_pts}"
                put_str(mid_r + 1, 4, pool_s[: half_w - 4], (255, 240, 115), bg=(18, 16, 28), shake=False)
                r_col = (105, 245, 160) if risk_pct < 16 else ((255, 215, 85) if risk_pct < 35 else (255, 88, 105))
                bar_n = min(14, max(4, half_w - 24))
                fill_n = int(round((risk_pct / 70.0) * bar_n))
                lbl_r = f"RISK {risk_pct:4.1f}% ["
                put_str(mid_r + 2, 4, lbl_r, r_col, bg=(18, 16, 28), shake=False)
                for bi in range(bar_n):
                    put(mid_r + 2, 4 + len(lbl_r) + bi, "█" if bi < fill_n else "░", r_col if bi < fill_n else (65, 62, 82), bg=(18, 16, 28), shake=False)
                tag_r = "] HOT!" if (self.state == "DECIDE" and len(sel_idxs) == len(self.active_dice)) else f"] {next_dice_cnt}D"
                put_str(mid_r + 2, 4 + len(lbl_r) + bar_n, tag_r[: max(0, half_w - 2 - len(lbl_r) - bar_n)], r_col, bg=(18, 16, 28), shake=False)

                # Right box: Strategic Keep Options
                rc0 = half_w + 4
                rw = w - rc0 - 2
                draw_box(mid_r, rc0, rw, 4, "KEEP OPTIONS [←/→]", (255, 215, 85), (18, 16, 28))
                if self.state == "DECIDE" and self.options:
                    o_parts = []
                    for idx, (pts, idxs_t, lbl) in enumerate(self.options):
                        rem = len(self.active_dice) - len(idxs_t)
                        tok = f"{lbl}+{pts}({'HOT' if rem == 0 else f'{rem}D'})"
                        o_parts.append((f"[{tok}]" if idx == self.opt_idx else tok, idx == self.opt_idx))
                    ox = rc0 + 2
                    for tok, sel in o_parts:
                        if ox + len(tok) > rc0 + rw - 2:
                            break
                        put_str(mid_r + 1, ox, tok, (18, 16, 22) if sel else (185, 195, 220),
                                bg=(255, 220, 82) if sel else (18, 16, 28), shake=False)
                        ox += len(tok) + 1
                    act_s = f"[Space] ROLL {next_dice_cnt}D | [c] BANK +{self.turn_pool + sel_pts}"
                    if len(act_s) > rw - 4:
                        act_s = f"[Space]ROLL {next_dice_cnt}D · [c]BANK+{self.turn_pool + sel_pts}"
                    put_str(mid_r + 2, rc0 + 2, act_s[: rw - 4], (145, 240, 215), bg=(18, 16, 28), shake=False)
                else:
                    put_str(mid_r + 1, rc0 + 2, "[Space] ROLL DICE!"[: rw - 4], (255, 235, 115), bg=(18, 16, 28), shake=False)
                    put_str(mid_r + 2, rc0 + 2, f"ZONKS: {self.zonks} · TARGET: {self.target}"[: rw - 4], (175, 185, 210), bg=(18, 16, 28), shake=False)

            # Lower Combo Payout Reference Table (if room)
            ref_r = mid_r + (5 if h - (mid_r + 4) >= 3 else 4)
            if ref_r < h:
                line1 = "1 = 100 · 5 = 50 · 3x1 = 1000 · 3xN = Nx100 · STRAIGHT = 1500"
                put_str(ref_r, max(1, (w - len(line1)) // 2), line1[: w - 2], (190, 200, 225), shake=False)
                if ref_r + 1 < h:
                    line2 = "4x / 5x / 6x = 2x / 4x / 8x  ·  3 PAIRS = 750  ·  2 TRIPLETS = 2500"
                    put_str(ref_r + 1, max(1, (w - len(line2)) // 2), line2[: w - 2], (235, 210, 140), shake=False)

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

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

        # Bottom Rail (Row h): Progress bar racing to 5000+ pts!
        pct = min(1.0, self.total_score / float(max(1, self.target)))
        lbl_l = f" GOAL {self.target}: "
        lbl_r = f" {self.total_score}/{self.target} ({int(pct*100)}%) "
        bar_len = max(8, w - len(lbl_l) - len(lbl_r) - 2)
        filled = int(round(pct * bar_len))
        if not use_color:
            rail = f"{lbl_l}{'█' * filled}{'░' * (bar_len - filled)}{lbl_r}"
            rows.append(rail[:w].ljust(w))
            return rows

        bar = [(" ", (180, 190, 210), (14, 12, 22)) for _ in range(w)]
        pos = 0
        for ch in lbl_l:
            if pos < w:
                bar[pos] = (ch, (255, 220, 95), (14, 12, 22))
                pos += 1
        for i in range(bar_len):
            if pos < w:
                if i < filled:
                    c_fg = _lerp_rgb((85, 235, 170), (255, 232, 85), i / float(max(1, bar_len)))
                    bar[pos] = ("█", c_fg, (18, 22, 34))
                else:
                    bar[pos] = ("░", (65, 72, 95), (14, 12, 22))
                pos += 1
        for ch in lbl_r:
            if pos < w:
                bar[pos] = (ch, (240, 245, 255), (14, 12, 22))
                pos += 1
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in bar:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
