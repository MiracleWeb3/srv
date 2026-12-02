import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return _rgb(c1)
    if t >= 1.0:
        return _rgb(c2)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _scale_rgb(c, f):
    return (_clamp(c[0] * f), _clamp(c[1] * f), _clamp(c[2] * f))


# HUGE 9x5 (9 wide x 5 tall) 3D bone/ivory tavern dice
DIE_9x5 = {
    1: ("╭───────╮", "│       │", "│   ●   │", "│       │", "╰───────╯"),
    2: ("╭───────╮", "│ ●     │", "│       │", "│     ● │", "╰───────╯"),
    3: ("╭───────╮", "│ ●     │", "│   ●   │", "│     ● │", "╰───────╯"),
    4: ("╭───────╮", "│ ●   ● │", "│       │", "│ ●   ● │", "╰───────╯"),
    5: ("╭───────╮", "│ ●   ● │", "│   ●   │", "│ ●   ● │", "╰───────╯"),
    6: ("╭───────╮", "│ ●   ● │", "│ ●   ● │", "│ ●   ● │", "╰───────╯"),
}

# Medium 7x5 dice when 6x9 won't quite fit width
DIE_7x5 = {
    1: ("╭─────╮", "│     │", "│  ●  │", "│     │", "╰─────╯"),
    2: ("╭─────╮", "│ ●   │", "│     │", "│   ● │", "╰─────╯"),
    3: ("╭─────╮", "│ ●   │", "│  ●  │", "│   ● │", "╰─────╯"),
    4: ("╭─────╮", "│ ● ● │", "│     │", "│ ● ● │", "╰─────╯"),
    5: ("╭─────╮", "│ ● ● │", "│  ●  │", "│ ● ● │", "╰─────╯"),
    6: ("╭─────╮", "│ ● ● │", "│ ● ● │", "│ ● ● │", "╰─────╯"),
}

# Compact 5x3 dice for 80x20
DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

# Exact Farkle / Zonk bust probabilities for N active dice (with Straight & 3-Pairs on 6)
ZONK_RISK = {
    1: 66.7,
    2: 44.4,
    3: 27.8,
    4: 15.7,
    5: 7.7,
    6: 2.3,
}

DEFAULT_THEME = {
    "key": "alpine",
    "name": "ALPINE TAVERN",
    "bg": (20, 15, 11),
    "bg2": (28, 21, 15),
    "panel": (34, 24, 17),
    "border": (146, 102, 58),
    "text": (246, 239, 224),
    "muted": (176, 158, 134),
    "accent": (246, 198, 84),
    "accent2": (118, 224, 188),
    "good": (106, 236, 148),
    "warn": (250, 186, 68),
    "bad": (242, 86, 98),
    "gold": (255, 222, 92),
}

_SENTINEL = object()


def _eval_selection(vals):
    """Evaluate an exact subset of selected dice.
    Returns (pts, breakdown_str, is_valid, bad_faces_set).
    Every selected die MUST contribute to a valid combo for is_valid=True.
    """
    n = len(vals)
    if n == 0:
        return 0, "", False, set()

    cnt = [0] * 7
    for v in vals:
        cnt[v] += 1

    # Check 6-dice full specials first
    best_pts = 0
    best_lbl = ""
    if n == 6:
        if all(cnt[f] == 1 for f in range(1, 7)):
            best_pts, best_lbl = 1500, "STRAIGHT 1-6 (1500)"
        elif sum(1 for f in range(1, 7) if cnt[f] == 3) == 2:
            best_pts, best_lbl = 2500, "TWO TRIPLETS (2500)"
        elif sum(1 for f in range(1, 7) if cnt[f] == 2) == 3:
            best_pts, best_lbl = 750, "THREE PAIRS (750)"

    # Standard additive scoring
    pts = 0
    parts = []
    bad_faces = set()
    for f in range(1, 7):
        c = cnt[f]
        if c == 0:
            continue
        if c >= 3:
            base = 1000 if f == 1 else f * 100
            sc = base * (1 << (c - 3))
            pts += sc
            parts.append(f"{c}x{f}({sc})")
        elif f == 1:
            sc = c * 100
            pts += sc
            parts.append(f"{c}x1({sc})" if c > 1 else "1(100)")
        elif f == 5:
            sc = c * 50
            pts += sc
            parts.append(f"{c}x5({sc})" if c > 1 else "5(50)")
        else:
            bad_faces.add(f)

    if not bad_faces and pts > best_pts:
        return pts, " + ".join(parts), True, set()
    if best_pts > 0:
        return best_pts, best_lbl, True, set()
    return 0, "", False, bad_faces


def _all_valid_presets(active_dice):
    """Return sorted list of distinct valid keep subsets (pts, idxs_tuple, breakdown) for [↑] quick-pick."""
    k = len(active_dice)
    seen = {}
    for mask in range(1, 1 << k):
        sub = tuple(active_dice[i] for i in range(k) if mask & (1 << i))
        pts, lbl, ok, _ = _eval_selection(sub)
        if not ok or pts <= 0:
            continue
        idxs = tuple(i for i in range(k) if mask & (1 << i))
        key = (pts, len(sub), tuple(sorted(sub)))
        if key not in seen:
            seen[key] = (pts, idxs, lbl)
    opts = list(seen.values())
    opts.sort(key=lambda o: (-o[0], 0 if len(o[1]) == k else len(o[1])))
    return opts


class Game:
    V2_KEYS = True
    TITLE = "ALPINE TAVERN FARKLE // ZONK"
    CONTROLS = "[1-6] Кость · [←/→+Enter] Выбор · [↑] Лучшее комбо · [Space] Бросок · [c/↓] В Банк · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.target = 5000
        self.total_score = 0
        self.turn_pool = 0
        self.turn_num = 1
        self.hot_streak = 0
        self.hot_total = 0
        self.zonks = 0
        self.best_turn = 0
        self.best = 0
        self.score = 0.0

        self.active_count = 6
        self.active_dice = [1, 2, 3, 4, 5, 6]
        self.disp_dice = [1, 2, 3, 4, 5, 6]
        self.kept_dice = []
        self.selected = set()   # manually toggled indices in 0..len(active_dice)-1
        self.cursor_idx = 0
        self.presets = []       # cached valid presets for [↑] quick-pick cycling
        self.preset_idx = 0

        self.state = "READY"    # READY | ROLLING | DECIDE | ZONK | VICTORY
        self.state_t = 0.0
        self.roll_dur = 0.48
        self.delta_val = 0
        self.delta_t = 0.0
        self.last_lost_pool = 0

        self.banner = "ALPINE TAVERN RACE TO 5000! [Space] ROLL 6 DICE"
        self.banner_rgb = self.theme["gold"]

        self.log_lines = []
        self.show_help = False
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.crashed_after_done = False
        self.crash_timer = 0.0

        self.t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        self._rebuild_bg()
        self._log("Alpine Tavern Dice Board · Goal 5000 PTS", self.c_gold)
        self._log("Pick dice [1-6], [Space] roll, [c/↓] BANK!", self.c_accent2)

    def _log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.c_text
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 16:
            self.log_lines = self.log_lines[-16:]

    def _flash_delta(self, amount):
        if amount != 0:
            self.delta_val = amount
            self.delta_t = 2.4

    def _update_colors(self):
        th = self.theme
        self.c_bg = _rgb(th["bg"])
        self.c_bg2 = _rgb(th["bg2"])
        self.c_panel = _rgb(th["panel"])
        self.c_border = _rgb(th["border"])
        # Warm oak frame + alpine pine-green wool felt tray blended with live theme
        self.c_oak = _lerp_rgb(th["border"], (158, 102, 52), 0.48)
        self.c_oak_bg = _lerp_rgb(th["bg"], (56, 34, 18), 0.48)
        self.c_tray = _lerp_rgb(th["bg"], (16, 48, 32), 0.42)
        self.c_tray_hi = _lerp_rgb(th["bg2"], (24, 62, 42), 0.42)
        self.c_text = _rgb(th["text"])
        self.c_muted = _rgb(th["muted"])
        self.c_accent = _rgb(th["accent"])
        self.c_accent2 = _rgb(th["accent2"])
        self.c_good = _rgb(th["good"])
        self.c_warn = _rgb(th["warn"])
        self.c_bad = _rgb(th["bad"])
        self.c_gold = _rgb(th["gold"])

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.particles = [
            p for p in self.particles if 0 <= p[0] < self.w and 1 <= p[1] < self.h - 1
        ]
        self._rebuild_bg()

    def _layout_metrics(self):
        w, h = self.w, self.h
        wide = w >= 110
        hud_w = max(32, min(44, int(w * 0.28))) if wide else 0
        stage_w = (w - hud_w) if wide else w
        return wide, stage_w, hud_w

    def _rebuild_bg(self):
        self._update_colors()
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[self.c_muted] * w for _ in range(h)]
        bg_bg = [[self.c_bg] * w for _ in range(h)]

        for c in range(w):
            bg_bg[0][c] = self.c_panel
            bg_bg[h - 1][c] = self.c_panel

        # Warm oak-framed Alpine Tavern board with pine felt inside
        tx0, ty0 = 1, 1
        tx1, ty1 = stage_w - 2, h - 2
        for r in range(ty0, ty1 + 1):
            rb, rc, rf = bg_bg[r], bg_ch[r], bg_fg[r]
            tbg = self.c_tray if (r % 2 == 0) else self.c_tray_hi
            for c in range(tx0, tx1 + 1):
                if r == ty0 or r == ty1 or c == tx0 or c == tx1:
                    rb[c] = self.c_oak_bg
                    rf[c] = self.c_oak
                    if r == ty0 and c == tx0:
                        rc[c] = "╔"
                    elif r == ty0 and c == tx1:
                        rc[c] = "╗"
                    elif r == ty1 and c == tx0:
                        rc[c] = "╚"
                    elif r == ty1 and c == tx1:
                        rc[c] = "╝"
                    elif r == ty0 or r == ty1:
                        rc[c] = "═"
                    else:
                        rc[c] = "║"
                else:
                    rb[c] = tbg

        inlay = "══◈ ALPINE TAVERN DICE BOARD · FARKLE // ZONK ◈══"
        ix = max(3, (tx0 + tx1) // 2 - len(inlay) // 2)
        for i, ch in enumerate(inlay):
            if ix + i < tx1 - 1:
                bg_ch[ty0][ix + i] = ch
                bg_fg[ty0][ix + i] = self.c_gold

        # Corner brass studs
        if tx1 - tx0 > 24 and ty1 - ty0 > 10:
            for cr, cc in ((ty0 + 1, tx0 + 2), (ty0 + 1, tx1 - 2), (ty1 - 1, tx0 + 2), (ty1 - 1, tx1 - 2)):
                bg_ch[cr][cc] = "◈"
                bg_fg[cr][cc] = self.c_oak

        if wide and hud_w >= 26:
            px0, px1 = stage_w, w - 1
            for r in range(1, h - 1):
                for c in range(px0, px1 + 1):
                    bg_bg[r][c] = self.c_bg2
                bg_ch[r][px0], bg_fg[r][px0] = "│", self.c_border
                bg_ch[r][px1], bg_fg[r][px1] = "│", self.c_border
            for c in range(px0 + 1, px1):
                bg_ch[1][c], bg_fg[1][c] = "─", self.c_border
                bg_ch[h - 2][c], bg_fg[h - 2][c] = "─", self.c_border
            bg_ch[1][px0], bg_fg[1][px0] = "╭", self.c_border
            bg_ch[1][px1], bg_fg[1][px1] = "╮", self.c_border
            bg_ch[h - 2][px0], bg_fg[h - 2][px0] = "╰", self.c_border
            bg_ch[h - 2][px1], bg_fg[h - 2][px1] = "╯", self.c_border

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _sparks(self, count, rgb0, rgb1):
        _, stage_w, _ = self._layout_metrics()
        cx = stage_w * 0.5
        cy = self.h * 0.36
        for _ in range(count):
            ang = random.uniform(0.0, math.tau)
            ttl = random.uniform(0.24, 0.54)
            self.particles.append([
                cx + math.cos(ang) * random.uniform(10.0, 22.0),
                cy + math.sin(ang) * random.uniform(2.0, 5.0),
                math.cos(ang) * random.uniform(8.0, 16.0),
                math.sin(ang) * random.uniform(2.5, 5.5),
                random.choice(("✦", "✧", "★", "◈", "·")),
                ttl, ttl, _rgb(rgb0), _rgb(rgb1),
            ])

    def _selected_eval(self):
        if self.state != "DECIDE" or not self.selected:
            return 0, "", False, set()
        vals = [self.active_dice[i] for i in sorted(self.selected) if 0 <= i < len(self.active_dice)]
        return _eval_selection(vals)

    def _start_fresh_turn_ready(self):
        # CRITICAL FIX: Always keep disp_dice synchronized with active_count=6!
        self.active_count = 6
        self.active_dice = [1, 2, 3, 4, 5, 6]
        self.disp_dice = [1, 2, 3, 4, 5, 6]
        self.kept_dice = []
        self.selected = set()
        self.presets = []
        self.cursor_idx = 0
        self.state = "READY"
        self.state_t = 0.0

    def _start_roll(self):
        if self.state == "ROLLING":
            self._finish_roll()
            return
        if self.active_count <= 0:
            self.active_count = 6
            self.kept_dice = []
        self.active_dice = [random.randint(1, 6) for _ in range(self.active_count)]
        self.disp_dice = [random.randint(1, 6) for _ in range(self.active_count)]
        self.selected = set()
        self.presets = []
        self.preset_idx = 0
        self.cursor_idx = 0
        self.state = "ROLLING"
        self.state_t = 0.0
        self.roll_dur = 0.46
        self.banner = f"ROLLING {self.active_count} DICE... (TURN POOL: {self.turn_pool} PTS)"
        self.banner_rgb = self.c_gold
        self.sfx.play("jump")

    def _finish_roll(self):
        self.disp_dice = list(self.active_dice)
        self.presets = _all_valid_presets(self.active_dice)
        self.preset_idx = 0
        self.cursor_idx = 0

        if not self.presets:
            # ZONK! Wait for explicit [Space/Enter] so player sees fatal dice!
            lost = self.turn_pool
            self.last_lost_pool = lost
            self.turn_pool = 0
            self.hot_streak = 0
            self.zonks += 1
            self.turn_num += 1
            self.selected = set()
            self.state = "ZONK"
            self.state_t = 0.0
            if lost > 0:
                self.banner = f"✖ ZONK!! LOST {lost} UNBANKED PTS (SAFE {self.total_score} KEPT) · [Space] NEXT TURN"
                self._log(f"T#{self.turn_num - 1} ZONK! Lost {lost} pool", self.c_bad)
            else:
                self.banner = "✖ ZONK!! NO SCORING DICE ON TRAY · [Space] NEXT TURN"
                self._log(f"T#{self.turn_num - 1} ZONK! (0 scoring dice)", self.c_bad)
            self.banner_rgb = self.c_bad
            self.border_flash = 0.36
            self.border_flash_col = 196
            self.shake_t = 0.26
            self.shake_mag = 1.4
            self.crash_timer = 0.30
            self._sparks(16, self.c_bad, (150, 28, 38))
            self.sfx.play("crash")
            return

        # Pre-select best combo immediately so player sees it lifted AND can freely toggle [1-6]!
        best_pts, best_idxs, best_lbl = self.presets[0]
        self.selected = set(best_idxs)
        self.state = "DECIDE"
        self.state_t = 0.0
        rem = len(self.active_dice) - len(self.selected)
        if rem == 0:
            self.banner = f"★ HOT DICE! {best_lbl} -> ROLL ALL 6! [Space] ROLL · [c/↓] BANK · [1-6] ADJUST ★"
            self.banner_rgb = self.c_gold
            self.border_flash = 0.32
            self.border_flash_col = 226
            self._sparks(20, self.c_gold, self.c_warn)
            self.sfx.play("boost")
        else:
            self.banner = f"PICKED {best_lbl} · [1-6] TOGGLE DICE · [Space] ROLL {rem}D · [c/↓] BANK {self.turn_pool + best_pts}"
            self.banner_rgb = self.c_good
            self.sfx.play("coin")

    def _toggle_die(self, idx):
        if self.state != "DECIDE" or not (0 <= idx < len(self.active_dice)):
            return
        if idx in self.selected:
            self.selected.remove(idx)
        else:
            self.selected.add(idx)
        self.cursor_idx = idx
        self.sfx.play("select")
        self._update_decide_banner()

    def _update_decide_banner(self):
        if not self.selected:
            self.banner = "SELECT SCORING DICE [1-6] OR [↑] BEST COMBO · [Space] ROLL · [c/↓] BANK"
            self.banner_rgb = self.c_accent2
            return
        pts, lbl, ok, bad_faces = self._selected_eval()
        if not ok:
            bf = ",".join(str(x) for x in sorted(bad_faces))
            self.banner = f"✖ INVALID SELECTION: face [{bf}] does not score! Toggle [1-6] or [↑] Best"
            self.banner_rgb = self.c_bad
            return
        rem = len(self.active_dice) - len(self.selected)
        if rem == 0:
            self.banner = f"★ HOT DICE! {lbl} -> ALL 6 FRESH DICE! [Space] ROLL 6D · [c/↓] BANK {self.turn_pool + pts} ★"
            self.banner_rgb = self.c_gold
        else:
            risk = ZONK_RISK.get(rem, 2.3)
            self.banner = f"VALID: {lbl} · [Space] ROLL {rem}D ({risk:.1f}% ZONK) · [c/↓] BANK +{self.turn_pool + pts}"
            self.banner_rgb = self.c_good

    def _cycle_best_preset(self):
        if self.state != "DECIDE" or not self.presets:
            return
        # If current selection doesn't match preset_idx, snap to 0 (best); else cycle!
        cur_t = tuple(sorted(self.selected))
        if cur_t == self.presets[self.preset_idx][1]:
            self.preset_idx = (self.preset_idx + 1) % len(self.presets)
        else:
            self.preset_idx = 0
        _, idxs, _ = self.presets[self.preset_idx]
        self.selected = set(idxs)
        self.sfx.play("select")
        self._update_decide_banner()

    def _commit_selected_and_roll(self):
        if not self.selected:
            # Smart helper: auto-select best combo first so player sees it before rolling!
            if self.presets:
                self.preset_idx = 0
                self.selected = set(self.presets[0][1])
                self.sfx.play("select")
                self._update_decide_banner()
            return
        pts, lbl, ok, _ = self._selected_eval()
        if not ok or pts <= 0:
            self.sfx.play("deflect")
            self._update_decide_banner()
            return

        self.turn_pool += pts
        for i in sorted(self.selected):
            self.kept_dice.append(self.active_dice[i])
        rem = len(self.active_dice) - len(self.selected)
        if rem == 0:
            self.hot_streak += 1
            self.hot_total += 1
            self.active_count = 6
            self.kept_dice = []
            self._log(f"★ HOT DICE x{self.hot_streak}! Pool -> {self.turn_pool}", self.c_gold)
        else:
            self.active_count = rem
        self._start_roll()

    def _bank_turn(self):
        if self.state == "DECIDE":
            if self.selected:
                pts, lbl, ok, _ = self._selected_eval()
                if not ok or pts <= 0:
                    self.sfx.play("deflect")
                    self._update_decide_banner()
                    return
                self.turn_pool += pts
            elif self.presets:
                # Auto-include best combo from current roll before banking!
                pts, idxs, lbl = self.presets[0]
                self.turn_pool += pts
                self.selected = set(idxs)

        if self.turn_pool <= 0:
            self.banner = "NOTHING IN TURN POOL TO BANK YET · [Space] ROLL!"
            self.banner_rgb = self.c_muted
            self.sfx.play("deflect")
            return

        banked = self.turn_pool
        hot_tag = f" (HOT x{self.hot_streak})" if self.hot_streak > 0 else ""
        self.total_score += banked
        self.best_turn = max(self.best_turn, banked)
        self.best = max(self.best, self.total_score)
        self.score = float(self.total_score)
        self._flash_delta(banked)
        self._log(f"T#{self.turn_num} BANK +{banked}{hot_tag} -> {self.total_score}", self.c_good)

        self.turn_pool = 0
        self.hot_streak = 0
        self.turn_num += 1
        self._start_fresh_turn_ready()

        if self.total_score >= self.target:
            self.state = "VICTORY"
            self.state_t = 0.0
            self.banner = f"★ GOAL {self.target} CRUSHED ({self.total_score} PTS IN {self.turn_num - 1} TURNS)! [Space] +{5000} · [r] NEW RACE ★"
            self.banner_rgb = self.c_gold
            self.border_flash = 0.48
            self.border_flash_col = 226
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self._sparks(28, self.c_gold, self.c_good)
            self._log(f"★ VICTORY! Reached {self.total_score} in {self.turn_num - 1} turns!", self.c_gold)
            self.sfx.play("win")
        else:
            self.banner = f"BANKED +{banked} SAFE! SCORE {self.total_score}/{self.target} · [Space] ROLL 6 DICE!"
            self.banner_rgb = self.c_accent2
            self.border_flash = 0.22
            self.border_flash_col = 82
            self._sparks(14, self.c_good, self.c_accent2)
            self.sfx.play("coin")

    def _reset_session(self):
        self.target = 5000
        self.total_score = 0
        self.turn_pool = 0
        self.turn_num = 1
        self.hot_streak = 0
        self.hot_total = 0
        self.zonks = 0
        self.best_turn = 0
        self.score = 0.0
        self.delta_val = 0
        self.delta_t = 0.0
        self.last_lost_pool = 0
        self.particles.clear()
        self.log_lines.clear()
        self._start_fresh_turn_ready()
        self.banner = "FRESH 5000-PT TAVERN RACE! [Space] ROLL 6 DICE!"
        self.banner_rgb = self.c_gold
        self._log("New Alpine Tavern race · Goal 5000 PTS", self.c_gold)

    def on_key(self, action):
        self.ever_played = True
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
            self.sfx.play("select")
            self._reset_session()
            return

        if self.state == "ROLLING":
            if action in ("space", "enter", "slow"):
                self._finish_roll()
            return

        if self.state == "ZONK":
            if action in ("space", "enter"):
                self._start_fresh_turn_ready()
                self._start_roll()
            return

        if self.state == "VICTORY":
            if action in ("space", "enter"):
                self.target += 5000
                self._start_fresh_turn_ready()
                self.banner = f"ENDLESS MODE: NEXT GOAL {self.target} PTS! [Space] ROLL 6 DICE!"
                self.banner_rgb = self.c_gold
                self._log(f"Extended goal -> {self.target} PTS!", self.c_gold)
                self.sfx.play("boost")
            return

        if self.state == "READY":
            if action in ("space", "enter"):
                self._start_roll()
            elif action in ("slow", "down") and self.turn_pool > 0:
                self._bank_turn()
            return

        # state == "DECIDE"
        if action in ("1", "2", "3", "4", "5", "6"):
            self._toggle_die(int(action) - 1)
        elif action == "left":
            if self.active_dice:
                self.cursor_idx = (self.cursor_idx - 1) % len(self.active_dice)
                self.sfx.play("select")
        elif action == "right":
            if self.active_dice:
                self.cursor_idx = (self.cursor_idx + 1) % len(self.active_dice)
                self.sfx.play("select")
        elif action in ("enter", "action"):
            self._toggle_die(self.cursor_idx)
        elif action in ("up", "jump"):
            self._cycle_best_preset()
        elif action == "space":
            self._commit_selected_and_roll()
        elif action in ("slow", "down"):
            self._bank_turn()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.state_t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.particles:
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1.0 <= nx < self.w - 1 and 1.0 <= ny < self.h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        if self.state == "ROLLING":
            prev_tick = int((self.state_t - dt) * 26.0)
            if int(self.state_t * 26.0) != prev_tick:
                self.disp_dice = [random.randint(1, 6) for _ in range(self.active_count)]
            if self.state_t >= self.roll_dur:
                self._finish_roll()

    def render(self, use_color):
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        chars = [row[:] for row in self._bg_ch]
        fgs = [row[:] for row in self._bg_fg]
        bgs = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg is not None:
                    bgs[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            rc, rf, rb = chars[r], fgs[r], bgs[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                rc[cc] = ch
                rf[cc] = fg
                if bg is not None:
                    rb[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, fill_bg):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0 + 1), r1):
                rc, rf, rb = chars[rr], fgs[rr], bgs[rr]
                for cc in range(max(0, c0 + 1), c1):
                    rc[cc] = " "
                    rf[cc] = self.c_text
                    rb[cc] = fill_bg
                put(rr, c0, "│", b_fg, fill_bg)
                put(rr, c1, "│", b_fg, fill_bg)
            put_str(r0, c0, "╭" + "─" * max(0, c1 - c0 - 1) + "╮", b_fg, fill_bg)
            put_str(r1, c0, "╰" + "─" * max(0, c1 - c0 - 1) + "╯", b_fg, fill_bg)
            if title and bw > 6:
                t = f" {title} "[: bw - 4]
                put_str(r0, c0 + 2, t, b_fg, fill_bg)

        inner_l = 3
        inner_r = stage_w - 3
        inner_w = max(20, inner_r - inner_l)
        scx = inner_l + inner_w // 2

        sel_pts, sel_lbl, sel_ok, bad_faces = self._selected_eval()
        is_hot_dice = (self.state == "DECIDE" and sel_ok and len(self.selected) == len(self.active_dice) and len(self.active_dice) > 0)
        if self.state == "DECIDE" and sel_ok:
            rem_dice = len(self.active_dice) - len(self.selected)
            next_roll_n = 6 if rem_dice == 0 else rem_dice
        else:
            next_roll_n = self.active_count
        next_risk = ZONK_RISK.get(next_roll_n, 2.3)

        # --- ROW 0: TOP HEADER ---
        if w >= 100:
            lh = f" ◆ ALPINE TAVERN · FARKLE // ZONK · TURN #{self.turn_num} · GOAL {self.target} PTS "
            rh = f" SAFE {self.total_score} · POOL +{self.turn_pool + (sel_pts if sel_ok else 0)} · BEST {self.best} · [?] "
        else:
            lh = f" ◆ FARKLE T#{self.turn_num} /{self.target} "
            rh = f" SCORE {self.total_score} · POOL +{self.turn_pool} · [?] "
        put_str(0, 1, lh, self.c_gold, self.c_panel, max_x=w - 2)
        put_str(0, max(len(lh) + 1, w - len(rh) - 1), rh, self.c_accent, self.c_panel)

        # --- 1. HOT DICE FLAME BANNER (or TURN STATUS HEADER) ---
        hot_r = 2
        if is_hot_dice or self.hot_streak > 0:
            fl = "✦★✦" if int(self.t * 8.0) % 2 == 0 else "★✦★"
            htxt = f" {fl} HOT DICE!! ALL 6 SCORED — ROLL ALL 6 FRESH DICE (STREAK x{self.hot_streak + (1 if is_hot_dice else 0)}) {fl} "
            put_str(hot_r, max(inner_l, scx - len(htxt) // 2), htxt[:inner_w],
                    (20, 14, 10), self.c_gold, max_x=inner_r)
        elif self.state == "ZONK":
            ztxt = f" ✖✖✖  ZONK! TURN BUSTED · LOST {self.last_lost_pool} UNBANKED PTS · [Space] NEXT TURN  ✖✖✖ "
            put_str(hot_r, max(inner_l, scx - len(ztxt) // 2), ztxt[:inner_w],
                    (255, 245, 240), (168, 28, 42), max_x=inner_r)
        elif self.state == "VICTORY":
            vtxt = f" ★ VICTORY! {self.total_score} PTS IN {self.turn_num - 1} TURNS (BEST TURN +{self.best_turn}) ★ "
            put_str(hot_r, max(inner_l, scx - len(vtxt) // 2), vtxt[:inner_w],
                    (18, 14, 10), self.c_gold, max_x=inner_r)
        else:
            st_s = f" ◆ TURN #{self.turn_num}  ·  {self.active_count} ACTIVE DICE  ·  TURN POOL: {self.turn_pool} PTS ◆ "
            put_str(hot_r, max(inner_l, scx - len(st_s) // 2), st_s[:inner_w],
                    self.c_accent2, self.c_oak_bg, max_x=inner_r)

        # --- 2. WOODEN FELT DICE TRAY WITH 6 HUGE 9x5 SELECTABLE DICE [1-6] ---
        if inner_w >= 76 and h >= 26:
            dw, dh, dgap, dart = 9, 5, 3, DIE_9x5
        elif inner_w >= 62 and h >= 24:
            dw, dh, dgap, dart = 7, 5, 2, DIE_7x5
        else:
            dw, dh, dgap, dart = 5, 3, 2, DIE_5x3

        tray_r = 4 if h >= 24 else 3
        tray_h = dh + (6 if h >= 28 else 4)
        tray_w = min(inner_w - 4, max(6 * dw + 5 * dgap + 12, 92 if wide else 66))
        tray_c0 = max(inner_l + 1, scx - tray_w // 2)
        tray_bg = _lerp_rgb(self.c_tray, (14, 40, 26), 0.35)
        tray_bdr = self.c_bad if self.state == "ZONK" else (self.c_gold if is_hot_dice else self.c_oak)
        tray_title = f"WOODEN FELT TRAY · {len(self.disp_dice)} DICE ON BOARD [1-{len(self.disp_dice)}]"
        draw_box(tray_r, tray_c0, tray_w, tray_h, tray_title, tray_bdr, tray_bg)

        n_disp = len(self.disp_dice)
        row_dice_w = n_disp * dw + max(0, n_disp - 1) * dgap
        d_start_c = tray_c0 + max(2, (tray_w - row_dice_w) // 2)
        base_dr = tray_r + (2 if tray_h >= dh + 5 else 1)

        die_side = (176, 162, 138)
        sh_bg = _scale_rgb(tray_bg, 0.50)

        for i in range(n_disp):
            val = self.disp_dice[i]
            dc = d_start_c + i * (dw + dgap)
            is_sel = (self.state == "DECIDE" and i in self.selected)
            is_cur = (self.state == "DECIDE" and i == self.cursor_idx)
            is_bad_sel = (is_sel and not sel_ok and val in bad_faces)

            # Vertical tactile lift when selected (or bounce while rolling — ZERO horizontal collision!)
            lift = 0
            if is_sel and base_dr > tray_r + 1:
                lift = -1
            elif self.state == "ROLLING":
                lift = -1 if int(self.t * (24.0 + i * 4.0)) % 2 == 0 and base_dr > tray_r + 1 else 0
            dr = base_dr + lift

            if self.state == "ZONK":
                d_bg = (224, 92, 98)
                pip_fg = (255, 245, 240)
                edge_fg = (158, 34, 44)
            elif is_bad_sel:
                d_bg = (242, 118, 122)
                pip_fg = (42, 12, 16)
                edge_fg = (182, 28, 38)
            elif is_sel:
                d_bg = (255, 228, 92)
                pip_fg = (186, 22, 34) if val in (1, 5) else (24, 22, 18)
                edge_fg = (168, 124, 22)
            else:
                d_bg = (244, 238, 222)
                pip_fg = (198, 26, 38) if val in (1, 5) else (26, 24, 34)
                edge_fg = self.c_gold if is_cur else (158, 146, 126)

            for ri in range(dh):
                for ci, ch in enumerate(dart[val][ri]):
                    put(dr + ri, dc + ci, ch, pip_fg if ch == "●" else edge_fg, d_bg, shake=True)
                if dw >= 7 and dc + dw < tray_c0 + tray_w - 1:
                    put(dr + ri, dc + dw, "▐", die_side, sh_bg, shake=True)
            if dw >= 7 and dr + dh < tray_r + tray_h - 2:
                for ci in range(1, dw + 1):
                    if dc + ci < tray_c0 + tray_w - 1:
                        put(dr + dh, dc + ci, "░", self.c_bg, sh_bg, shake=True)

            # Key badge `[1]..[6]` cleanly below each die
            lbl_r = min(tray_r + tray_h - 2, base_dr + dh + (1 if tray_h >= dh + 6 else 0))
            if is_bad_sel:
                b_tok = f"✖[{i+1}]✖"
                b_col = self.c_bad
            elif is_sel and is_cur:
                b_tok = f"▶[{i+1}]★◀"
                b_col = self.c_gold
            elif is_sel:
                b_tok = f"▲[{i+1}]▲"
                b_col = self.c_gold
            elif is_cur:
                b_tok = f"▶[{i+1}]◀"
                b_col = self.c_accent2
            else:
                b_tok = f" [{i+1}] "
                b_col = self.c_muted
            put_str(lbl_r, dc + max(0, (dw - len(b_tok)) // 2), b_tok[:dw], b_col, tray_bg)

        # --- 3. KEPT DICE SHELF + LIVE COMBO BREAKDOWN BOX ---
        mid_r = tray_r + tray_h + (1 if h >= 28 else 0)
        box_h = 5 if h >= 30 else 3
        if mid_r + box_h < h - 5:
            bw_tot = tray_w
            half_w = (bw_tot - 2) // 2
            # Left box: Live Combo Breakdown
            cb_bdr = self.c_gold if is_hot_dice else (self.c_good if sel_ok else (self.c_bad if (self.selected and not sel_ok) else self.c_border))
            draw_box(mid_r, tray_c0, half_w, box_h, "LIVE COMBO BREAKDOWN", cb_bdr, self.c_panel)
            if self.state == "DECIDE":
                if sel_ok:
                    put_str(mid_r + 1, tray_c0 + 2, f"COMBO: {sel_lbl}"[: half_w - 4], self.c_gold, self.c_panel)
                    if box_h >= 5:
                        put_str(mid_r + 2, tray_c0 + 2, f"KEEP: +{sel_pts} -> POOL: {self.turn_pool + sel_pts} PTS"[: half_w - 4],
                                self.c_good, self.c_panel)
                        nxt_s = f"NEXT: {'HOT 6D! (2.3% RISK)' if is_hot_dice else f'{next_roll_n}D ({next_risk:.1f}% ZONK RISK)'}"
                        put_str(mid_r + 3, tray_c0 + 2, nxt_s[: half_w - 4],
                                self.c_gold if is_hot_dice else (self.c_good if next_risk < 16 else (self.c_warn if next_risk < 35 else self.c_bad)),
                                self.c_panel)
                elif self.selected:
                    bf = ", ".join(str(x) for x in sorted(bad_faces))
                    put_str(mid_r + 1, tray_c0 + 2, f"✖ NON-SCORING DIE: [{bf}]"[: half_w - 4], self.c_bad, self.c_panel)
                    if box_h >= 5:
                        put_str(mid_r + 2, tray_c0 + 2, "Unselect it [1-6] or press [↑] Best Combo"[: half_w - 4], self.c_muted, self.c_panel)
                else:
                    put_str(mid_r + 1, tray_c0 + 2, "Toggle dice [1-6] or press [↑] Best"[: half_w - 4], self.c_accent2, self.c_panel)
                    if box_h >= 5:
                        put_str(mid_r + 2, tray_c0 + 2, f"Current Turn Pool: {self.turn_pool} PTS"[: half_w - 4], self.c_text, self.c_panel)
            else:
                put_str(mid_r + 1, tray_c0 + 2, f"TURN #{self.turn_num} · [Space] ROLL {self.active_count} DICE"[: half_w - 4], self.c_gold, self.c_panel)
                if box_h >= 5:
                    put_str(mid_r + 2, tray_c0 + 2, f"SAFE SCORE: {self.total_score} / {self.target}"[: half_w - 4], self.c_good, self.c_panel)
                    put_str(mid_r + 3, tray_c0 + 2, f"ZONKS: {self.zonks} · HOT DICE: {self.hot_total}"[: half_w - 4], self.c_muted, self.c_panel)

            # Right box: Kept Dice Shelf & Push-Your-Luck Action Preview
            rc0 = tray_c0 + half_w + 2
            rw = bw_tot - half_w - 2
            draw_box(mid_r, rc0, rw, box_h, "KEPT THIS TURN & ACTIONS", self.c_oak, self.c_panel)
            kept_s = " ".join(f"[{v}]" for v in self.kept_dice) if self.kept_dice else "(none locked yet)"
            put_str(mid_r + 1, rc0 + 2, f"KEPT : {kept_s}"[: rw - 4], self.c_accent2, self.c_panel)
            if box_h >= 5:
                bank_tot = self.turn_pool + (sel_pts if sel_ok else 0)
                put_str(mid_r + 2, rc0 + 2, f"[Space] ROLL {next_roll_n}D ({next_risk:.1f}% Zonk Risk)"[: rw - 4],
                        self.c_gold if is_hot_dice else self.c_text, self.c_panel)
                put_str(mid_r + 3, rc0 + 2, f"[c/↓]   BANK +{bank_tot} SAFE -> {self.total_score + bank_tot}"[: rw - 4],
                        self.c_good if bank_tot > 0 else self.c_muted, self.c_panel)

        # --- 3b. STRATEGIC PUSH-YOUR-LUCK ODDS & PRESETS PANEL (when tall h >= 30) ---
        strat_r = mid_r + box_h + 1
        if h >= 30 and strat_r + 4 < h - 5:
            sh_b = min(6, (h - 6) - strat_r)
            if sh_b >= 4:
                draw_box(strat_r, tray_c0, tray_w, sh_b, "PUSH-YOUR-LUCK ZONK ODDS & QUICK STRATEGIES [↑]", self.c_border, self.c_oak_bg)
                # Visual 6-dice risk ladder
                od_line = "  ".join(
                    f"[{n}D:{ZONK_RISK[n]:.1f}%]" if n == next_roll_n else f"{n}D:{ZONK_RISK[n]:.1f}%"
                    for n in (6, 5, 4, 3, 2, 1)
                )
                put_str(strat_r + 1, tray_c0 + max(2, (tray_w - len(od_line)) // 2),
                        od_line[: tray_w - 4], self.c_gold, self.c_oak_bg)
                if self.state == "DECIDE" and self.presets:
                    pr_line = "  |  ".join(
                        f"{'▶' if pi == self.preset_idx else ''}{lbl}->{6 if len(self.active_dice)-len(idxs)==0 else len(self.active_dice)-len(idxs)}D"
                        for pi, (pts, idxs, lbl) in enumerate(self.presets[:3])
                    )
                    put_str(strat_r + 2, tray_c0 + 2, ("QUICK [↑]: " + pr_line)[: tray_w - 4], self.c_accent2, self.c_oak_bg)
                else:
                    tip = "TIP: Press [1-6] to toggle single dice (keep one 1 -> 5D 7.7% risk) or [↑] Best"
                    put_str(strat_r + 2, tray_c0 + max(2, (tray_w - len(tip)) // 2),
                            tip[: tray_w - 4], self.c_muted, self.c_oak_bg)
                if sh_b >= 5:
                    sp = "★ HOT DICE: Score all active dice -> keep Turn Pool & roll 6 fresh dice! ★"
                    put_str(strat_r + 3, tray_c0 + max(2, (tray_w - len(sp)) // 2),
                            sp[: tray_w - 4], self.c_text, self.c_oak_bg)

        # --- 4. PUSH-YOUR-LUCK 5000 TARGET PROGRESS BAR (with unbanked projection!) ---
        bar_r = h - (5 if h >= 24 else 4)
        bar_w = min(inner_w - 4, tray_w)
        bar_c0 = max(inner_l + 1, scx - bar_w // 2)
        proj_pool = self.turn_pool + (sel_pts if sel_ok else 0)
        safe_frac = min(1.0, self.total_score / float(max(1, self.target)))
        proj_frac = min(1.0, (self.total_score + proj_pool) / float(max(1, self.target)))

        lbl_l = f" GOAL {self.target} ["
        lbl_r = f"] {self.total_score}" + (f"(+{proj_pool})" if proj_pool > 0 else "")
        inner_bw = max(10, bar_w - len(lbl_l) - len(lbl_r))
        safe_n = int(round(safe_frac * inner_bw))
        proj_n = int(round(proj_frac * inner_bw))

        put_str(bar_r, bar_c0, lbl_l, self.c_gold, self.c_oak_bg)
        bx = bar_c0 + len(lbl_l)
        for bi in range(inner_bw):
            if bi < safe_n:
                put(bar_r, bx + bi, "█", self.c_good, self.c_oak_bg)
            elif bi < proj_n:
                put(bar_r, bx + bi, "▓", self.c_gold, self.c_oak_bg)
            else:
                put(bar_r, bx + bi, "░", self.c_muted, self.c_oak_bg)
        put_str(bar_r, bx + inner_bw, lbl_r, self.c_text, self.c_oak_bg, max_x=inner_r)

        # Milestone ticks below target bar when tall enough
        if h >= 30 and bar_r + 1 < h - 3:
            for k_step in (1, 2, 3, 4, 5):
                frac = k_step / 5.0
                tx_m = bx + int(round(frac * (inner_bw - 1))) - 1
                m_val = int(self.target * frac)
                mlbl = f"{m_val // 1000}k"
                put_str(bar_r + 1, tx_m, mlbl, self.c_good if self.total_score >= m_val else self.c_muted, max_x=inner_r)

        # Action Banner inside bottom of stage (row h - 3)
        btxt = f" {self.banner} "[:inner_w]
        put_str(h - 3, max(inner_l, scx - len(btxt) // 2), btxt, self.banner_rgb, self.c_panel, max_x=inner_r)

        # --- 5. RIGHT COMMAND HUD & PERSISTENT TAVERN LOG ---
        if wide and hud_w >= 26:
            hx = stage_w + 2
            hw = hud_w - 4
            put_str(2, hx, "★ ALPINE TAVERN BOARD ★"[:hw], self.c_gold, self.c_bg2)
            put_str(3, hx, f"TURN #{self.turn_num} · TARGET {self.target} PTS"[:hw], self.c_muted, self.c_bg2)
            put_str(4, hx, "─" * hw, self.c_border, self.c_bg2)

            put_str(5, hx, "SAFE BANKED SCORE", self.c_muted, self.c_bg2)
            ss = f"{self.total_score} PTS"
            put_str(6, hx, ss, self.c_gold, self.c_bg2)
            if self.delta_t > 0.0 and self.delta_val != 0:
                ds = f" +{self.delta_val}"
                put_str(6, hx + len(ss) + 1, ds[: max(0, hw - len(ss) - 1)], self.c_good, self.c_bg2)

            put_str(8, hx, f"UNBANKED : +{proj_pool} PTS"[:hw], self.c_warn if proj_pool else self.c_muted, self.c_bg2)
            put_str(9, hx, f"BEST RUN : {self.best} PTS"[:hw], self.c_text, self.c_bg2)
            put_str(10, hx, f"BEST TURN: +{self.best_turn} · ZONKS: {self.zonks}"[:hw], self.c_accent2, self.c_bg2)

            # Live Zonk Risk Meter
            put_str(12, hx, "─" * hw, self.c_border, self.c_bg2)
            r_col = self.c_good if next_risk < 16 else (self.c_warn if next_risk < 35 else self.c_bad)
            rb_w = max(8, hw - 17)
            rf_n = min(rb_w, int(round((next_risk / 70.0) * rb_w)))
            put_str(13, hx, f"ZONK RISK ({next_roll_n}D): {next_risk:4.1f}%"[:hw], r_col, self.c_bg2)
            put_str(14, hx, "[" + "█" * rf_n + "░" * (rb_w - rf_n) + (" ] HOT!" if is_hot_dice else " ]"), r_col, self.c_bg2)

            # Crisp Combo Payout Reference
            put_str(16, hx, "─" * hw, self.c_border, self.c_bg2)
            put_str(17, hx, "SCORING COMBOS", self.c_gold, self.c_bg2)
            combos = (
                ("1 = 100   ·   5 = 50", self.c_text),
                ("3x1 = 1000 · 3xN = N×100", self.c_text),
                ("4x/5x/6x = 2x/4x/8x of 3x", self.c_accent),
                ("STRAIGHT (1-6)  = 1500", self.c_good),
                ("3 PAIRS         =  750", self.c_good),
                ("2 TRIPLETS      = 2500", self.c_gold),
            )
            rr_c = 18
            for ctxt, ccol in combos:
                if rr_c < h - 8:
                    put_str(rr_c, hx, ctxt[:hw], ccol, self.c_bg2)
                    rr_c += 1

            # Persistent Tavern Log
            log_r = rr_c + 1
            if log_r + 3 < h - 2:
                put_str(log_r, hx, "─" * hw, self.c_border, self.c_bg2)
                put_str(log_r + 1, hx, "TAVERN TURN LOG", self.c_accent2, self.c_bg2)
                avail_log = max(1, (h - 2) - (log_r + 2))
                for li, (ltxt, lcol) in enumerate(self.log_lines[-avail_log:]):
                    put_str(log_r + 2 + li, hx, ("▸ " + ltxt)[:hw], lcol, self.c_bg2)

        # --- SAFE CELEBRATION PARTICLES ---
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr, pc = int(round(py)), int(round(px))
            if 2 <= pr < h - 3 and 2 <= pc < stage_w - 2 and chars[pr][pc] == " ":
                put(pr, pc, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # --- BOTTOM CONTROLS BAR (Row h - 1) ---
        if w >= 100:
            ctrl = " [1-6] Кость · [←/→+Enter] Выбор · [↑] Лучшее комбо · [Space] Бросок · [c/↓] В Банк · [r] Рестарт · [?] "
        else:
            ctrl = " [1-6]Кость · [↑]Комбо · [Space]Бросок · [c/↓]Банк · [r]Рестарт · [?] "
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], self.c_text, self.c_panel)

        # --- HELP & LEGEND OVERLAY ([?]) ---
        if self.show_help:
            mw = min(w - 6, 76)
            mh = min(h - 4, 19)
            mr = max(1, (h - mh) // 2)
            mc = max(2, (w - mw) // 2)
            draw_box(mr, mc, mw, mh, "★ ALPINE TAVERN FARKLE // ZONK — RULES & KEYS [?] ★", self.c_gold, self.c_panel)
            help_rows = (
                ("GOAL: Race to 5000+ SAFE points in as few turns as possible!", self.c_gold),
                ("SCORING COMBINATIONS (every kept die must be part of a valid combo):", self.c_accent2),
                ("  Single 1 = 100  | Single 5 = 50  | 3x1 = 1000  | 3xN = N x 100", self.c_text),
                ("  4 / 5 / 6 of a kind = 2x / 4x / 8x the 3-of-a-kind value!", self.c_text),
                ("  6-Dice Specials: Straight (1-6) = 1500 | 3 Pairs = 750 | 2 Triplets = 2500", self.c_good),
                ("PUSH-YOUR-LUCK MECHANICS:", self.c_gold),
                ("  ZONK: Rolling 0 scoring dice busts ONLY your unbanked TURN POOL (Safe Score stays!).", self.c_warn),
                ("  HOT DICE: Score all 6 dice -> keep your Turn Pool AND roll all 6 fresh dice!", self.c_gold),
                ("CONTROLS:", self.c_accent2),
                ("  [1-6]            Toggle individual dice #1..#6 UP (Keep) or DOWN", self.c_text),
                ("  [←/→] + [Enter]  Move cursor across dice & toggle selected die", self.c_text),
                ("  [↑]              Auto-select Best Combo (press again to cycle strategies)", self.c_text),
                ("  [Space]          Lock selected dice & Roll remaining  | [c/↓] BANK SAFE!", self.c_text),
                ("  [r] Fresh Race   |  [? / Space / Esc] Close this guide", self.c_good),
            )
            for idx_h, (htxt, hcol) in enumerate(help_rows):
                if mr + 2 + idx_h < mr + mh - 1:
                    put_str(mr + 2 + idx_h, mc + 2, htxt[: mw - 4], hcol, self.c_panel)

        # --- FAST RLE TRUECOLOR ANSI ENCODER (EXACTLY h ROWS) ---
        if not use_color:
            return ["".join(chars[r]) for r in range(h)]

        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()

        rows = []
        for r in range(h):
            rc = chars[r]
            rf = fgs[r]
            rb = bgs[r]
            out = []
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = rf[c]
                bg = rb[c]
                if fg != cur_fg or bg != cur_bg:
                    if c > run_start:
                        out.append("".join(rc[run_start:c]))
                    run_start = c
                    key = (fg, bg)
                    esc = cache.get(key)
                    if esc is None:
                        if fg is None:
                            esc = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        else:
                            esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        cache[key] = esc
                    out.append(esc)
                    cur_fg = fg
                    cur_bg = bg
            if w > run_start:
                out.append("".join(rc[run_start:w]))
            out.append("\x1b[0m")
            rows.append("".join(out))
        return rows
