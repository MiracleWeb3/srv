import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _encode_rows(ch_grid, fg_grid, bg_grid, use_color):
    if not use_color:
        return ["".join(row) for row in ch_grid]
    rows = []
    for ch_row, fg_row, bg_row in zip(ch_grid, fg_grid, bg_grid):
        out = []
        append = out.append
        cur_fg = None
        cur_bg = None
        for ch, fg, bg in zip(ch_row, fg_row, bg_row):
            if fg != cur_fg or bg != cur_bg:
                if bg != cur_bg and fg != cur_fg:
                    if fg is None:
                        append(f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_fg = fg
                    cur_bg = bg
                elif bg != cur_bg:
                    append(f"\x1b[48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_bg = bg
                else:
                    if fg is None:
                        append("\x1b[39m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]}m")
                    cur_fg = fg
            append(ch)
        append("\x1b[0m")
        rows.append("".join(out))
    return rows


# 5 Distinct Roach Racers: (name, short3, rgb, 3-row sprite frame0, frame1, 1-row frame0, frame1)
_ROACH_SPECS = (
    (
        "CYBER", "CYB", (76, 238, 255),
        ("  /\\  / ", "═╣CYB╠◉►", "  \\/  \\ "),
        ("  \\/  / ", "─╣CYB╠◉►", "  /\\  \\ "),
        "=╣CYB╠◉>", "-╣CYB╠◉>",
    ),
    (
        "NITRO", "NTR", (255, 198, 62),
        (" /═══\\  ", "»╣NTR╠▶>", " \\═══/  "),
        (" \\═══\\  ", "≈╣NTR╠▶>", " /═══/  "),
        "»╣NTR╠▶>", "≈╣NTR╠▶>",
    ),
    (
        "VOID", "VOD", (198, 118, 255),
        (" ·/◆\\~  ", "░╣VOD╠◈>", " ·\\◆/~  "),
        (" ~\\◆/·  ", "▒╣VOD╠◈>", " ~/◆\\·  "),
        "░╣VOD╠◈>", "▒╣VOD╠◈>",
    ),
    (
        "APEX", "APX", (98, 250, 158),
        (" ▐/▲\\   ", "═╣APX╠◆>", " ▐\\▼/   "),
        (" ▐\\▲\\   ", "─╣APX╠◆>", " ▐/▼/   "),
        "▐╣APX╠◆>", "▌╣APX╠◆>",
    ),
    (
        "RUST", "RST", (255, 102, 92),
        (" ^/╬\\^  ", "═╣RST╠◉>", " v\\╬/v  "),
        (" v\\╬/^  ", "─╣RST╠◉>", " ^/╬\\v  "),
        "^╣RST╠◉>", "v╣RST╠◉>",
    ),
)

_BET_TIERS = (50, 100, 250, 500, None)  # None = ALL-IN!
_PUDDLE_HALF = 3.0  # Exact physics & visual half-width (total 6.0% of track!)

DEFAULT_THEME = {
    "key": "derby",
    "name": "ALLEY DERBY",
    "bg": (10, 11, 16),
    "bg2": (16, 18, 26),
    "panel": (22, 25, 36),
    "border": (68, 78, 108),
    "text": (238, 242, 252),
    "muted": (136, 148, 174),
    "accent": (255, 198, 62),
    "accent2": (72, 232, 255),
    "good": (92, 245, 154),
    "warn": (255, 176, 62),
    "bad": (255, 76, 98),
    "gold": (255, 226, 86),
}


def _stat_pips(val, lo, hi, n=4):
    frac = max(0.0, min(1.0, (val - lo) / max(0.001, hi - lo)))
    k = max(1, min(n, int(round(frac * (n - 1))) + 1))
    return ("▪" * k) + ("▫" * (n - k))


class Game:
    V2_KEYS = True
    TITLE = "TURBO ROACH BETS"
    CONTROLS = "[1-5/↑↓] Гонщик · [←→] Ставка · [Space/Enter] Старт / 2x-4x · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(56, int(width))
        self.h = max(16, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.t = 0.0
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._lay = {}

        self._reset_session(silent=True)
        self._rebuild_bg()

    def _reset_session(self, silent=False):
        self.bankroll = 1000
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.bet_idx = 1  # 100 CR
        self.sel_idx = 0
        self.backed_idx = None
        self.active_bet = 0
        self.locked_odds = 0.0
        self.heat_num = 0
        self.heats_won = 0
        self.last_winner = -1
        self.recent_winners = []
        self.last_delta = 0
        self.delta_flash_t = 0.0

        self.state = "BETTING"  # BETTING | RACING | FINISH
        self.state_t = 0.0
        self.race_t = 0.0
        self.race_speed = 1  # 1x / 2x / 4x turbo cam!
        self.bot_bet_cd = 0.45
        self.runners = []
        self.pool = [0] * 5
        self.odds = [2.0] * 5
        self.odds_trend = [0] * 5  # -1 shortening (hot), 0 flat, +1 drifting
        self.finish_order = []
        self.finish_deltas = {}

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []
        self.log_lines = []
        self._push_log("DERBY STADIUM OPEN · 1000 CR · 5% RAKE", self.theme["accent"])
        self._setup_heat()
        if not silent:
            self.sfx.play("select")

    def _push_log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.theme["text"]
        self.log_lines.insert(0, (msg, col))
        if len(self.log_lines) > 16:
            self.log_lines.pop()

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        for k, v in theme.items():
            if isinstance(v, (tuple, list)) and len(v) == 3:
                merged[k] = _rgb(v)
            else:
                merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(56, int(width))
        self.h = max(16, int(height))
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        accent = th["accent"]

        wide = (w >= 110)
        show_lights = (h >= 24)
        header_r = 2 if show_lights else 1
        lane_top = header_r + 1

        if h >= 50:
            lane_stride = 6  # 30 rows of massive stadium track!
        elif h >= 36:
            lane_stride = 4  # 20 rows (fits 3-row articulated roaches!)
        elif h >= 24:
            lane_stride = 2
        else:
            lane_stride = 2 if h >= 20 else 1

        track_bot = lane_top + 5 * lane_stride
        tote_top = track_bot
        track_x0 = 16 if wide else 14
        fin_x = w - 3
        track_w = max(20, fin_x - track_x0)
        inner_rows = max(1, lane_stride - 1) if lane_stride >= 2 else 1
        gate_w = 4 if (inner_rows >= 3 and track_w >= 36) else 0
        run_x0 = track_x0 + gate_w
        run_w = max(16, fin_x - run_x0)

        curve_x0 = run_x0 + int(round(0.50 * run_w))
        curve_x1 = run_x0 + int(round(0.68 * run_w))
        turbo_x = run_x0 + int(round(0.72 * run_w))

        self._lay = {
            "wide": wide,
            "show_lights": show_lights,
            "header_r": header_r,
            "lane_top": lane_top,
            "lane_stride": lane_stride,
            "track_bot": track_bot,
            "tote_top": tote_top,
            "track_x0": track_x0,
            "gate_w": gate_w,
            "run_x0": run_x0,
            "run_w": run_w,
            "fin_x": fin_x,
            "track_w": track_w,
            "curve_x0": curve_x0,
            "curve_x1": curve_x1,
            "turbo_x": turbo_x,
        }

        ch_grid = [[" "] * w for _ in range(h)]
        fg_grid = [[None] * w for _ in range(h)]
        bg_grid = [[bg] * w for _ in range(h)]

        bg_grid[0] = [panel] * w
        bg_grid[h - 1] = [bg2] * w
        if h >= 3:
            bg_grid[h - 2] = [bg2] * w

        # Precompute stadium floodlights + asphalt lane shading + curve/turbo zone tints!
        lane_a = bg
        lane_b = _lerp(bg, bg2, 0.55)
        curve_tint = _lerp(bg2, th["warn"], 0.12)
        turbo_tint = _lerp(bg2, th["gold"], 0.13)
        flood_tint = _lerp(bg, accent, 0.10)

        if show_lights:
            bg_grid[1] = [_lerp(bg, panel, 0.55)] * w
            n_lights = max(3, w // 32)
            for li in range(n_lights):
                lx = track_x0 + int((li + 0.5) * track_w / n_lights)
                if 3 <= lx < w - 18:
                    for dc, ch_l, c_l in ((-3, "\\", border), (0, "✦", th["gold"]), (3, "/", border)):
                        if 0 <= lx + dc < w:
                            ch_grid[1][lx + dc] = ch_l
                            fg_grid[1][lx + dc] = c_l
            cam_s = "PHOTO-FINISH CAM ●"
            for i_c, ch_c in enumerate(cam_s):
                cc = w - len(cam_s) - 1 + i_c
                if 0 <= cc < w:
                    ch_grid[1][cc] = ch_c
                    fg_grid[1][cc] = th["bad"] if ch_c == "●" else th["muted"]

        # Header ruler row
        bg_grid[header_r] = [panel] * w
        if track_x0 - 1 < w:
            ch_grid[header_r][track_x0 - 1] = "┬"
            fg_grid[header_r][track_x0 - 1] = border

        # 5 Lanes static asphalt + dividers + Curve rumble marks + Turbo strip
        for idx in range(5):
            r0 = lane_top + idx * lane_stride
            div_r = r0 + lane_stride - 1
            base_l = lane_a if (idx % 2 == 0) else lane_b
            inner_end = div_r if lane_stride >= 2 else (r0 + 1)
            for rr in range(r0, min(h - 2, inner_end)):
                rb = bg_grid[rr]
                rc = ch_grid[rr]
                rf = fg_grid[rr]
                for c in range(0, track_x0 - 1):
                    rb[c] = _lerp(bg2, panel, 0.40)
                rc[track_x0 - 1] = "│"
                rf[track_x0 - 1] = border
                rb[track_x0 - 1] = bg2
                for c in range(track_x0, fin_x):
                    if c >= turbo_x:
                        rb[c] = _lerp(base_l, turbo_tint, 0.65)
                        if (c - turbo_x) % 5 == 0 and (rr - r0) == (inner_end - r0) // 2:
                            rc[c] = "»"
                            rf[c] = _lerp(bg, th["gold"], 0.45)
                    elif curve_x0 <= c <= curve_x1:
                        rb[c] = _lerp(base_l, curve_tint, 0.55)
                        if (c + rr) % 6 == 0:
                            rc[c] = "/"
                            rf[c] = _lerp(bg, th["warn"], 0.35)
                    else:
                        rb[c] = base_l
                        if c % 5 == 0 and (rr - r0) == (inner_end - r0) // 2:
                            rc[c] = "·"
                            rf[c] = _lerp(bg, border, 0.50)
                if turbo_x < fin_x:
                    rc[turbo_x] = "┆"
                    rf[turbo_x] = th["gold"]
            # Lane separator rail
            if lane_stride >= 2 and div_r < h - 2:
                rc = ch_grid[div_r]
                rf = fg_grid[div_r]
                rb = bg_grid[div_r]
                for c in range(0, w):
                    rb[c] = bg
                    if c == track_x0 - 1:
                        rc[c] = "┼" if idx < 4 else "┴"
                        rf[c] = border
                    elif c < fin_x:
                        rc[c] = "─" if idx < 4 else "═"
                        rf[c] = border if idx < 4 else accent
                    else:
                        rc[c] = "═" if idx == 4 else "─"
                        rf[c] = border

        # Subtle floodlight sheen across top track rows
        if show_lights:
            for rr in range(lane_top, min(h - 2, lane_top + 3)):
                rb = bg_grid[rr]
                for c in range(track_x0, fin_x):
                    if ((c - track_x0) % 28) < 8:
                        rb[c] = _lerp(rb[c], flood_tint, 0.35)

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    def _lane_mid_row(self, idx):
        lay = self._lay
        stride = lay["lane_stride"]
        inner = max(1, stride - 1) if stride >= 2 else 1
        return lay["lane_top"] + idx * stride + inner // 2

    def _active_bet_amount(self):
        tier = _BET_TIERS[self.bet_idx]
        if tier is None:
            return max(50, int(self.bankroll))
        return tier

    def _recalc_odds(self, track_trend=False):
        tot = sum(self.pool)
        for i in range(5):
            prev = self.odds[i]
            raw = (tot * 0.95) / float(max(1, self.pool[i]))
            new_o = max(1.15, min(18.0, round(raw, 2)))
            self.odds[i] = new_o
            if track_trend:
                if new_o < prev - 0.01:
                    self.odds_trend[i] = -1  # shortening (heavy backing!)
                elif new_o > prev + 0.01:
                    self.odds_trend[i] = 1   # drifting up
                else:
                    self.odds_trend[i] = 0

    def _setup_heat(self):
        self.heat_num += 1
        self.runners = []
        self.pool = [0] * 5
        self.odds_trend = [0] * 5
        self.finish_order = []
        self.finish_deltas = {}
        self.backed_idx = None
        self.active_bet = 0
        self.locked_odds = 0.0
        self.race_t = 0.0
        self.race_speed = 1

        for idx, spec in enumerate(_ROACH_SPECS):
            name, short3, rgb = spec[0], spec[1], spec[2]
            base_spd = random.uniform(16.5, 21.0)
            stamina = random.uniform(0.86, 1.06)
            stumble_p = random.uniform(0.06, 0.16)
            burst = random.uniform(1.18, 1.48)
            puddle_aff = random.uniform(0.48, 0.95)
            # Puddles strictly in [20..60] so they NEVER overlap start boxes or turbo line (72)!
            puddles = sorted(random.sample((21, 32, 43, 54, 60), random.randint(2, 3)))
            self.runners.append({
                "idx": idx,
                "name": name,
                "short": short3,
                "rgb": rgb,
                "base_spd": base_spd,
                "stamina": stamina,
                "stumble_p": stumble_p,
                "burst": burst,
                "puddle_aff": puddle_aff,
                "puddles": puddles,
                "pips_spd": _stat_pips(base_spd, 16.5, 21.0, 4),
                "pips_wet": _stat_pips(puddle_aff, 0.48, 0.95, 4),
                "pips_trb": _stat_pips(burst, 1.18, 1.48, 4),
                "pos": 0.0,
                "stumble_t": 0.0,
                "bursting": False,
                "in_puddle": False,
                "last_spd": base_spd,
                "done_t": None,
            })
            rating = (base_spd - 14.0) * stamina * (1.0 - stumble_p * 0.6)
            hype = 1.35 if idx == self.last_winner else random.uniform(0.65, 1.55)
            self.pool[idx] = int(max(90, rating * hype * random.uniform(45.0, 95.0)))

        self._recalc_odds(track_trend=False)
        self.state = "BETTING"
        self.state_t = 0.0
        self.commentary = f"HEAT #{self.heat_num} PARI-MUTUEL OPEN · [1-5/↑↓] PICK ROACH · [←→] STAKE · [Space] RACE!"
        self.commentary_rgb = self.theme["accent2"]
        self._push_log(f"HEAT #{self.heat_num} OPEN · POOL {sum(self.pool)} CR", self.theme["accent2"])

    def _sparks(self, x, y, count, rgb0, rgb1=(255, 110, 45)):
        c0, c1 = _rgb(rgb0), _rgb(rgb1)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                float(x) + random.uniform(-1.0, 1.0),
                float(y) + random.uniform(-0.5, 0.5),
                random.uniform(-14.0, 14.0),
                random.uniform(-4.5, 4.5),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                c0,
                c1,
            ])

    def _place_bet_and_start(self):
        if self.state != "BETTING":
            return
        # Fair bailout ONLY when genuinely broke (< minimum bet 50 CR) — zero money dupe!
        if self.bankroll < 50:
            self.bankroll += 1000
            self.last_delta = 1000
            self.delta_flash_t = 1.8
            self.border_flash = 0.35
            self.border_flash_col = 226
            self._push_log("+1000 CR TRACK BAILOUT!", self.theme["gold"])
            self.sfx.play("boost")

        wanted = self._active_bet_amount()
        wager = min(self.bankroll, max(50, wanted))
        if wager < wanted:
            self._push_log(f"STAKE CLAMPED {wanted}->{wager} CR", self.theme["warn"])

        self.active_bet = wager
        self.bankroll -= wager
        self.score = float(self.bankroll)
        self.last_delta = -wager
        self.delta_flash_t = 1.2
        self.backed_idx = self.sel_idx
        self.pool[self.backed_idx] += wager
        self._recalc_odds(track_trend=True)
        self.locked_odds = self.odds[self.backed_idx]
        self.state = "RACING"
        self.state_t = 0.0
        self.race_t = 0.0
        self.race_speed = 1
        rname = self.runners[self.backed_idx]["name"]
        self.commentary = f"GATES OPEN! BACKING #{self.backed_idx + 1} {rname} ({wager} CR @ {self.locked_odds:.2f}x) · [Space] 2x/4x"
        self.commentary_rgb = self.theme["gold"]
        self._push_log(f"BET #{self.backed_idx + 1} {rname} {wager}CR @ {self.locked_odds:.2f}x", self.runners[self.backed_idx]["rgb"])
        self.sfx.play("boost")

    def on_key(self, action):
        self.ever_played = True
        self.last_input_t = time.monotonic()

        if self.show_help:
            if action in ("help", "esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return

        if action == "help":
            self.show_help = True
            self.sfx.play("select")
            return
        if action == "restart":
            self._reset_session(silent=False)
            return

        if self.state == "RACING":
            if action in ("space", "enter", "slow", "action"):
                self.race_speed = 2 if self.race_speed == 1 else (4 if self.race_speed == 2 else 1)
                self.commentary = f"CAMERA SPEED: {self.race_speed}x TURBO CAM!"
                self.commentary_rgb = self.theme["gold"]
                self.sfx.play("select")
            return

        if self.state == "FINISH":
            if action in ("1", "2", "3", "4", "5"):
                ni = int(action) - 1
                if ni != self.sel_idx:
                    self.sel_idx = ni
                    self.sfx.play("select")
            elif action in ("up", "jump"):
                self.sel_idx = (self.sel_idx - 1) % 5
                self.sfx.play("select")
            elif action == "down":
                self.sel_idx = (self.sel_idx + 1) % 5
                self.sfx.play("select")
            elif action == "left":
                if self.bet_idx > 0:
                    self.bet_idx -= 1
                    self.sfx.play("select")
            elif action == "right":
                if self.bet_idx < len(_BET_TIERS) - 1:
                    self.bet_idx += 1
                    self.sfx.play("select")
            elif action in ("space", "enter", "action", "slow"):
                self._setup_heat()
                self.sfx.play("select")
            return

        # BETTING state
        if action in ("1", "2", "3", "4", "5"):
            ni = int(action) - 1
            if ni != self.sel_idx:
                self.sel_idx = ni
                self.sfx.play("select")
        elif action in ("up", "jump"):
            self.sel_idx = (self.sel_idx - 1) % 5
            self.sfx.play("select")
        elif action == "down":
            self.sel_idx = (self.sel_idx + 1) % 5
            self.sfx.play("select")
        elif action == "left":
            if self.bet_idx > 0:
                self.bet_idx -= 1
                self.sfx.play("select")
        elif action == "right":
            if self.bet_idx < len(_BET_TIERS) - 1:
                self.bet_idx += 1
                self.sfx.play("select")
        elif action == "slow":
            self.bet_idx = (self.bet_idx + 1) % len(_BET_TIERS)
            self.sfx.play("select")
        elif action in ("space", "enter", "action"):
            self._place_bet_and_start()

    def _finish_heat(self):
        self.state = "FINISH"
        self.state_t = 0.0
        win_idx = self.finish_order[0]
        self.last_winner = win_idx
        w_run = self.runners[win_idx]
        win_odds = self.odds[win_idx]
        win_t = w_run["done_t"] if w_run["done_t"] is not None else self.race_t

        # Exact photo-finish deltas for all 5 runners!
        self.finish_deltas = {win_idx: 0.0}
        for r_idx in self.finish_order[1:]:
            rr = self.runners[r_idx]
            if rr["done_t"] is not None:
                self.finish_deltas[r_idx] = max(0.01, rr["done_t"] - win_t)
            else:
                est_rem = (100.0 - rr["pos"]) / max(6.0, rr["last_spd"])
                self.finish_deltas[r_idx] = max(0.02, est_rem)

        fx = float(self._lay["fin_x"] - 2)
        self._sparks(fx, self._lane_mid_row(win_idx), 24, self.theme["gold"], w_run["rgb"])

        sec_idx = self.finish_order[1]
        sec_d = self.finish_deltas[sec_idx]
        photo_tag = f"PHOTO ({w_run['name']} by +{sec_d:.2f}s)" if sec_d < 0.15 else f"{w_run['name']} WINS"

        if self.backed_idx == win_idx:
            payout = int(round(self.active_bet * self.locked_odds))
            profit = payout - self.active_bet
            self.bankroll += payout
            self.heats_won += 1
            self.score = float(self.bankroll)
            self.best = max(self.best, int(self.bankroll))
            self.last_delta = profit
            self.delta_flash_t = 2.2
            self.border_flash = 0.36
            self.border_flash_col = 226
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.commentary = f"{photo_tag} ({win_odds:.2f}x)! YOU WIN +{profit} CR (RET {payout}) · [Space] NEXT HEAT"
            self.commentary_rgb = self.theme["good"]
            self.recent_winners.insert(0, (self.heat_num, w_run["name"], win_odds, w_run["rgb"], True, profit))
            self._push_log(f"#{self.heat_num} {photo_tag}! +{profit} CR!", self.theme["gold"])
            self.sfx.play("win")
        else:
            self.score = float(self.bankroll)
            self.last_delta = -self.active_bet
            self.delta_flash_t = 1.8
            self.border_flash = 0.22
            self.border_flash_col = 196
            self.commentary = f"{photo_tag} ({win_odds:.2f}x) · YOUR PICK #{self.backed_idx + 1} LOST -{self.active_bet} CR · [Space] NEXT"
            self.commentary_rgb = self.theme["bad"]
            self.recent_winners.insert(0, (self.heat_num, w_run["name"], win_odds, w_run["rgb"], False, -self.active_bet))
            self._push_log(f"#{self.heat_num} {w_run['name']} ({win_odds:.1f}x) · -{self.active_bet} CR", self.theme["bad"])
            self.sfx.play("crash")
        if len(self.recent_winners) > 8:
            self.recent_winners.pop()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.state_t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_flash_t = max(0.0, self.delta_flash_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        w, h = self.w, self.h
        lane_top = self._lay.get("lane_top", 2)
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and lane_top <= p[1] < h - 2
        ]

        if self.show_help:
            return

        if self.state == "BETTING":
            self.bot_bet_cd -= dt
            if self.bot_bet_cd <= 0.0:
                self.bot_bet_cd = random.uniform(0.40, 0.80)
                bi = random.randint(0, 4)
                self.pool[bi] += random.choice((25, 50, 75))
                self._recalc_odds(track_trend=True)
            return

        if self.state == "FINISH":
            if random.random() < dt * 4.0 and self.finish_order:
                w_idx = self.finish_order[0]
                self._sparks(
                    random.uniform(self._lay["track_x0"] + self._lay["track_w"] * 0.55, self._lay["fin_x"] - 2),
                    self._lane_mid_row(w_idx),
                    4,
                    self.theme["gold"],
                    self.runners[w_idx]["rgb"],
                )
            return

        # RACING simulation (supports 1x / 2x / 4x turbo cam via substeps!)
        substeps = self.race_speed
        sub_dt = dt
        track_x0 = self._lay["run_x0"]
        track_w = self._lay["run_w"]

        for _ in range(substeps):
            self.race_t += sub_dt
            crossed_this_tick = []
            for r in self.runners:
                if r["done_t"] is not None:
                    continue
                prev_pos = r["pos"]
                spd = r["base_spd"] * random.uniform(0.78, 1.22)
                if prev_pos > 50.0:
                    spd *= r["stamina"]
                if 50.0 <= prev_pos <= 68.0:
                    spd *= 0.92
                in_pud = any(abs(prev_pos - p) <= _PUDDLE_HALF for p in r["puddles"])
                was_pud = r["in_puddle"]
                r["in_puddle"] = in_pud
                lr = self._lane_mid_row(r["idx"])
                if in_pud:
                    spd *= r["puddle_aff"]
                    if not was_pud and r["puddle_aff"] < 0.72:
                        self._push_log(f"{self.race_t:04.1f}s {r['name']} SPLASHED PUDDLE!", self.theme["accent2"])
                    if random.random() < sub_dt * 8.0:
                        sx = track_x0 + (prev_pos / 100.0) * track_w
                        self._sparks(sx, lr, 2, (95, 235, 255), (35, 115, 200))
                if r["stumble_t"] > 0.0:
                    r["stumble_t"] = max(0.0, r["stumble_t"] - sub_dt)
                    spd *= 0.35
                elif random.random() < r["stumble_p"] * sub_dt * 1.30:
                    r["stumble_t"] = 0.38
                    sx = track_x0 + (prev_pos / 100.0) * track_w
                    self._sparks(sx, lr, 5, self.theme["warn"], self.theme["bad"])
                    msg = f"{self.race_t:04.1f}s {r['name']} STUMBLED ON LANE {r['idx'] + 1}!"
                    self.commentary = msg
                    self.commentary_rgb = self.theme["warn"]
                    self._push_log(msg, self.theme["warn"])
                if prev_pos >= 72.0 and r["stumble_t"] <= 0.0:
                    if not r["bursting"]:
                        r["bursting"] = True
                        msg = f"{self.race_t:04.1f}s {r['name']} IGNITES TURBO STRIP!!"
                        self.commentary = msg
                        self.commentary_rgb = r["rgb"]
                        self._push_log(msg, r["rgb"])
                    spd *= r["burst"]
                    if random.random() < sub_dt * 12.0:
                        sx = track_x0 + (prev_pos / 100.0) * track_w - 2
                        self._sparks(sx, lr, 2, self.theme["gold"], r["rgb"])

                r["last_spd"] = spd
                new_pos = prev_pos + spd * sub_dt
                if new_pos >= 100.0:
                    # Exact unbiased sub-tick crossing timestamp!
                    frac = (100.0 - prev_pos) / max(0.001, new_pos - prev_pos)
                    cross_t = (self.race_t - sub_dt) + frac * sub_dt
                    r["pos"] = 100.0
                    r["done_t"] = cross_t
                    crossed_this_tick.append((cross_t, random.random(), r["idx"]))
                else:
                    r["pos"] = new_pos

            if crossed_this_tick:
                crossed_this_tick.sort()
                for _, _, r_idx in crossed_this_tick:
                    self.finish_order.append(r_idx)
                rem = sorted(
                    [r for r in self.runners if r["idx"] not in self.finish_order],
                    key=lambda x: -x["pos"],
                )
                for r in rem:
                    self.finish_order.append(r["idx"])
                self._finish_heat()
                break

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        wide = lay["wide"]
        header_r = lay["header_r"]
        lane_top = lay["lane_top"]
        lane_stride = lay["lane_stride"]
        tote_top = lay["tote_top"]
        track_x0 = lay["track_x0"]
        gate_w = lay["gate_w"]
        run_x0 = lay["run_x0"]
        run_w = lay["run_w"]
        fin_x = lay["fin_x"]
        track_w = lay["track_w"]
        turbo_x = lay["turbo_x"]

        ch_grid = [row[:] for row in self._bg_ch]
        fg_grid = [row[:] for row in self._bg_fg]
        bg_grid = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_grid[r][c] = ch
                fg_grid[r][c] = fg
                if bg is not None:
                    bg_grid[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            rc = ch_grid[r]
            rf = fg_grid[r]
            rb = bg_grid[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc >= lim:
                    break
                if cc >= 0:
                    rc[cc] = ch
                    rf[cc] = fg
                    if bg is not None:
                        rb[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, f_bg, title_fg=None):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0), r1 + 1):
                rc = ch_grid[rr]
                rf = fg_grid[rr]
                rb = bg_grid[rr]
                if rr == r0 or rr == r1:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "─"
                        rf[cc] = b_fg
                        rb[cc] = f_bg
                else:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "│" if (cc == c0 or cc == c1) else " "
                        rf[cc] = b_fg
                        rb[cc] = f_bg
            put(r0, c0, "╭", b_fg, f_bg)
            put(r0, c1, "╮", b_fg, f_bg)
            put(r1, c0, "╰", b_fg, f_bg)
            put(r1, c1, "╯", b_fg, f_bg)
            if title and bw > 6:
                put_str(r0, c0 + 2, f" {title} "[: bw - 4], title_fg or b_fg, f_bg, max_x=c1)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
        tot_pool = sum(self.pool)
        standings = sorted(range(5), key=lambda k: (-self.runners[k]["pos"], self.runners[k]["done_t"] or 999.0))
        rank_of = {r_i: pos_i + 1 for pos_i, r_i in enumerate(standings)}
        lead_idx = standings[0]

        # --- ROW 0: STADIUM TOP HUD ---
        cam_tag = f" │ CAM {self.race_speed}x" if self.state == "RACING" else ""
        left_h = f" ◈ BACK-ALLEY ROACH DERBY · HEAT #{self.heat_num} · POOL {tot_pool} CR (5% RAKE){cam_tag}"
        delta_s = f" ({'+' if self.last_delta > 0 else ''}{self.last_delta})" if (self.delta_flash_t > 0 and self.last_delta != 0) else ""
        right_h = f" BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} "
        rhx = max(2, w - len(right_h))
        put_str(0, 0, left_h, th["accent"], th["panel"], max_x=rhx - 1)
        rc_hud = th["good"] if (self.delta_flash_t > 0 and self.last_delta > 0) else (th["bad"] if (self.delta_flash_t > 0 and self.last_delta < 0) else th["gold"])
        put_str(0, rhx, right_h, rc_hud, th["panel"])

        # --- TRACK SURFACE ZONE HEADER RULER ---
        put_str(header_r, 1, "LANE  ODDS" if wide else "ROACH  ODDS", th["muted"], th["panel"], max_x=track_x0 - 1)
        zones = (
            (0.00, "START", th["accent2"]),
            (0.22, "~ SEWER PUDDLES ~", (78, 212, 250)),
            (0.50, "[CURVE DRAG]", th["warn"]),
            (0.73, "»» TURBO STRIP »»", th["gold"]),
        )
        for frac, zlbl, zcol in zones:
            zx = track_x0 + int(round(frac * (track_w - 4)))
            put_str(header_r, zx, zlbl, zcol, th["panel"], max_x=fin_x)
        put_str(header_r, fin_x, "FN", th["gold"], th["panel"])

        # --- 5 DETAILED ANIMATED RACING LANES ---
        inner_rows = max(1, lane_stride - 1) if lane_stride >= 2 else 1
        tall_roach = (inner_rows >= 3)
        puddle_bg = _lerp(th["bg"], (22, 92, 148), 0.55)
        wave_ph = int(self.t * 5)

        for i, r in enumerate(self.runners):
            r0 = lane_top + i * lane_stride
            mid_r = r0 + inner_rows // 2
            is_sel = (i == self.sel_idx and self.state in ("BETTING", "FINISH"))
            is_backed = (i == self.backed_idx)
            hi_lane = is_sel or is_backed

            # Left Lane Badge (Runner # + Name + Odds + Trend + Form!)
            trd = self.odds_trend[i]
            trd_ch = "▼" if trd < 0 else ("▲" if trd > 0 else "─")
            trd_col = th["good"] if trd < 0 else (th["bad"] if trd > 0 else th["muted"])
            lbl_bg = _lerp(th["panel"], r["rgb"], 0.22) if hi_lane else _lerp(th["bg2"], th["panel"], 0.40)
            lbl_fg = _lerp(r["rgb"], (255, 255, 255), 0.35 * pulse) if hi_lane else r["rgb"]
            mark = "▸" if hi_lane else " "

            if inner_rows >= 3:
                put_str(r0, 0, f"{mark}[{i + 1}] {r['name']:<5s}    "[: track_x0 - 1], lbl_fg, lbl_bg, max_x=track_x0 - 1)
                odds_s = f"  {self.odds[i]:5.2f}x "
                put_str(r0 + 1, 0, odds_s.ljust(track_x0 - 1)[: track_x0 - 1], th["gold"] if hi_lane else th["text"], lbl_bg, max_x=track_x0 - 1)
                if len(odds_s) < track_x0 - 1:
                    put(r0 + 1, len(odds_s), trd_ch, trd_col, lbl_bg)
                form_s = f" S{r['pips_spd']} W{r['pips_wet'][:3]}"
                put_str(r0 + 2, 0, form_s.ljust(track_x0 - 1)[: track_x0 - 1], th["muted"], lbl_bg, max_x=track_x0 - 1)
                if inner_rows >= 4 and is_backed:
                    put_str(r0 + 3, 0, f" ★ BET {self.active_bet}CR".ljust(track_x0 - 1)[: track_x0 - 1], th["gold"], lbl_bg, max_x=track_x0 - 1)
            else:
                lbl = f"{mark}{i + 1} {r['name']:<5s}{self.odds[i]:4.1f}x"
                put_str(r0, 0, lbl.ljust(track_x0 - 1)[: track_x0 - 1], lbl_fg, lbl_bg, max_x=track_x0 - 1)

            # Starting Gate Box (on tall lanes!)
            if gate_w >= 4:
                put_str(r0, track_x0, "┌──┐", th["border"], th["bg2"])
                put_str(r0 + 1, track_x0, f"│0{i + 1}│", r["rgb"], th["panel"])
                put_str(r0 + 2, track_x0, "└──┘", th["border"], th["bg2"])

            # 1:1 Physics-Synced Animated Sewer Puddles!
            for pud in r["puddles"]:
                px0 = run_x0 + int(round(((pud - _PUDDLE_HALF) / 100.0) * run_w))
                px1 = run_x0 + int(round(((pud + _PUDDLE_HALF) / 100.0) * run_w))
                px0 = max(run_x0, px0)
                px1 = min(turbo_x - 1, max(px0 + 2, px1))
                for pr in range(r0, min(h - 2, r0 + inner_rows)):
                    for pc in range(px0, px1 + 1):
                        even_w = ((wave_ph + pc + pr) % 2 == 0)
                        w_ch = "≈" if pr == mid_r else "~"
                        w_col = (88, 224, 255) if even_w else (52, 162, 225)
                        put(pr, pc, w_ch, w_col, puddle_bg)

            # Animated Checkered Finish Arch!
            for pr in range(r0, min(h - 2, r0 + lane_stride)):
                f_ch = "▓" if ((pr + int(self.t * 4)) % 2 == 0) else "▒"
                put(pr, fin_x, f_ch, (242, 246, 255), th["bg2"])
                put(pr, fin_x + 1, "░" if f_ch == "▓" else "▓", (145, 155, 182), th["bg2"])

            # Distinct Articulated Multi-Row or Compact Roach Sprite!
            spec = _ROACH_SPECS[i]
            spr_w = 8
            rx = run_x0 + int(round((r["pos"] / 100.0) * max(4, run_w - spr_w)))
            leg = int(self.t * (18 if r["bursting"] else 12) + i) % 2
            is_stumble = (r["stumble_t"] > 0.0)
            scol = th["warn"] if is_stumble else (_lerp(r["rgb"], (255, 250, 165), 0.50) if r["bursting"] else r["rgb"])
            spr_bg = _lerp(th["bg"], r["rgb"], 0.18) if (is_backed or (self.state == "RACING" and i == lead_idx)) else None

            # Tire/skid exhaust trail behind racing roach!
            if self.state == "RACING" and rx > run_x0 + 2:
                trail_len = 9 if r["bursting"] else 4
                t_ch = "»" if r["bursting"] else "·"
                t_col = th["gold"] if r["bursting"] else _lerp(th["bg"], r["rgb"], 0.55)
                for tx in range(max(run_x0, rx - trail_len), rx):
                    put(mid_r, tx, t_ch, t_col, shake=True)

            if tall_roach:
                art = spec[3] if leg == 0 else spec[4]
                if is_stumble:
                    art = (" * ! @  ", f"*╣{r['short']}╠!?", "  /  \\  ")
                elif r["bursting"]:
                    art = (art[0], "»" + art[1][1:], art[2])
                for dr, line_a in enumerate(art):
                    rr_a = mid_r - 1 + dr
                    if r0 <= rr_a < r0 + inner_rows:
                        for si, ch_a in enumerate(line_a):
                            if ch_a != " ":
                                put(rr_a, rx + si, ch_a, scol, bg=spr_bg, shake=True)
            else:
                spr = f"*!{r['short']}>" if is_stumble else (spec[5] if leg == 0 else spec[6])
                if r["bursting"] and not is_stumble:
                    spr = "»" + spr[1:]
                for si, ch_a in enumerate(spr):
                    if ch_a != " ":
                        put(mid_r, rx + si, ch_a, scol, bg=spr_bg, shake=True)

        # --- BOTTOM STADIUM DECK (PARI-MUTUEL TOTE BOARD + PLAY-BY-PLAY LOG) ---
        deck_h = (h - 2) - tote_top
        tot_p = float(max(1, tot_pool))
        cur_bet = self._active_bet_amount()
        cur_bet_lbl = f"ALL-IN ({cur_bet})" if _BET_TIERS[self.bet_idx] is None else f"{cur_bet} CR"

        if wide and deck_h >= 7:
            tote_w = int(w * 0.58)
            log_x = tote_w + 1
            log_w = w - log_x - 1

            # LEFT: PARI-MUTUEL TOTE BOARD & FORM GUIDE
            draw_box(tote_top, 1, tote_w - 1, deck_h, "PARI-MUTUEL TOTE BOARD & FORM GUIDE (5% RAKE)", th["accent"], th["panel"], title_fg=th["gold"])
            col_hdr = "RK  RUNNER  SPD   WET   TRB    POOL   SHR    ODDS   TRD  CROWD MONEY BAR"
            put_str(tote_top + 1, 3, col_hdr[: tote_w - 5], th["muted"], th["panel"])
            bar_w = max(8, tote_w - 62)
            for idx, r in enumerate(self.runners):
                tr = tote_top + 2 + idx
                if tr >= tote_top + deck_h - 1:
                    break
                share = (self.pool[idx] / tot_p) * 100.0
                bfill = max(1, min(bar_w, int(round((self.pool[idx] / tot_p) * bar_w * 2.2))))
                bar_s = ("█" * bfill) + ("░" * (bar_w - bfill))
                is_hi = (idx == self.backed_idx) or (self.state in ("BETTING", "FINISH") and idx == self.sel_idx)
                trd = self.odds_trend[idx]
                trd_ch = "▼" if trd < 0 else ("▲" if trd > 0 else "─")
                if self.state == "FINISH" and idx in self.finish_deltas:
                    d_v = self.finish_deltas[idx]
                    rk_s = "WIN" if d_v == 0.0 else f"+{d_v:0.2f}"[:3]
                elif self.state == "RACING":
                    rk_s = f"#{rank_of[idx]} "
                else:
                    rk_s = f"[{idx + 1}]"
                row_s = f"{rk_s} {r['name']:<5s}  {r['pips_spd']}  {r['pips_wet']}  {r['pips_trb']}  {self.pool[idx]:5d} {share:4.1f}%  {self.odds[idx]:5.2f}x  {trd_ch}  {bar_s}"
                rcol = _lerp(r["rgb"], (255, 255, 255), 0.35) if is_hi else r["rgb"]
                rbg = _lerp(th["panel"], r["rgb"], 0.16) if is_hi else th["panel"]
                put_str(tr, 3, row_s[: tote_w - 5], rcol, rbg)

            # Scouting Report & Stake Selector Chips inside Tote Box when vertical room allows!
            if deck_h >= 12:
                sc_r = tote_top + 8
                put_str(sc_r, 2, "─" * max(0, tote_w - 3), th["border"], th["panel"])
                focus_i = self.backed_idx if (self.backed_idx is not None and self.state == "RACING") else self.sel_idx
                fr = self.runners[focus_i]
                risk_s = "LOW" if fr["stumble_p"] < 0.09 else ("MED" if fr["stumble_p"] < 0.13 else "HIGH")
                scout1 = f"SCOUT #{focus_i + 1} {fr['name']}: BASE SPD {fr['base_spd']:.1f} · STA {fr['stamina']:.2f}x · WET {int(fr['puddle_aff'] * 100)}% · TURBO {fr['burst']:.2f}x · TRIP {risk_s}"
                put_str(sc_r + 1, 3, scout1[: tote_w - 5], fr["rgb"], th["panel"])
                # Stake pills
                if sc_r + 3 < tote_top + deck_h - 2:
                    put_str(sc_r + 2, 3, "STAKE [←→]:", th["muted"], th["panel"])
                    sx = 15
                    for bi, bt in enumerate(_BET_TIERS):
                        blbl = "ALL-IN" if bt is None else f"{bt}CR"
                        tok = f"[{blbl}]" if bi == self.bet_idx else f" {blbl} "
                        if sx + len(tok) >= tote_w - 2:
                            break
                        put_str(sc_r + 2, sx, tok, (14, 14, 18) if bi == self.bet_idx else th["text"], th["gold"] if bi == self.bet_idx else th["bg2"])
                        sx += len(tok) + 1

            # Ticket / Est. Payout summary strip at bottom of Tote Box
            if deck_h >= 9:
                t_r = tote_top + deck_h - 2
                if self.state == "BETTING":
                    sel_r = self.runners[self.sel_idx]
                    est_ret = int(round(min(self.bankroll, cur_bet) * self.odds[self.sel_idx]))
                    est_net = est_ret - min(self.bankroll, cur_bet)
                    tkt = f"TICKET: BACK [{self.sel_idx + 1}] {sel_r['name']} · STAKE {cur_bet_lbl} @ {self.odds[self.sel_idx]:.2f}x -> EST WIN {est_ret} CR (+{est_net})"
                    put_str(t_r, 3, tkt[: tote_w - 5], th["gold"], th["panel"])
                else:
                    put_str(t_r, 3, self.commentary[: tote_w - 5], self.commentary_rgb, th["panel"])

            # RIGHT: LIVE PLAY-BY-PLAY COMMENTARY & HEAT LOG
            draw_box(tote_top, log_x, log_w, deck_h, f"RACE COMMENTARY & LOG · WINS {self.heats_won}/{max(0, self.heat_num - (1 if self.state != 'FINISH' else 0))}", th["accent2"], th["bg2"], title_fg=th["accent2"])
            # Recent winners summary at top of log box
            if self.recent_winners:
                hx = log_x + 2
                put_str(tote_top + 1, hx, "RECENT: ", th["muted"], th["bg2"])
                hx += 8
                for hno, hnm, hodds, hrgb, hwon, _ in self.recent_winners:
                    tok = f"#{hno} {hnm}({hodds:.1f}x){'★' if hwon else ''} "
                    if hx + len(tok) >= w - 2:
                        break
                    put_str(tote_top + 1, hx, tok, hrgb, th["bg2"])
                    hx += len(tok)
            else:
                put_str(tote_top + 1, log_x + 2, "Pick a roach & press [Space] to open gates!", th["muted"], th["bg2"], max_x=w - 2)
            put_str(tote_top + 2, log_x + 1, "─" * max(0, log_w - 2), th["border"], th["bg2"])
            max_logs = max(0, deck_h - 4)
            for li, (lmsg, lcol) in enumerate(self.log_lines[:max_logs]):
                prefix = "▶ " if li == 0 else "  "
                put_str(tote_top + 3 + li, log_x + 2, (prefix + lmsg)[: log_w - 4], lcol, th["bg2"])
        elif deck_h >= 2:
            # COMPACT TOTE BOARD (80x20, 100x26)
            hdr_t = f"TOTE: {self.commentary}" if self.state != "BETTING" else f"BACK [{self.sel_idx + 1}] {self.runners[self.sel_idx]['name']} ({self.odds[self.sel_idx]:.2f}x) · STAKE {cur_bet_lbl} -> EST {int(round(min(self.bankroll, cur_bet) * self.odds[self.sel_idx]))} CR"
            put_str(tote_top, 1, hdr_t[: w - 2], th["gold"] if self.state == "BETTING" else self.commentary_rgb, th["bg"])
            bar_w = max(8, min(28, w - 50))
            for idx, r in enumerate(self.runners):
                tr = tote_top + 1 + idx
                if tr >= h - 2:
                    break
                share = (self.pool[idx] / tot_p) * 100.0
                bfill = max(1, min(bar_w, int(round((self.pool[idx] / tot_p) * bar_w * 2.2))))
                bar_s = ("█" * bfill) + ("░" * (bar_w - bfill))
                is_hi = (idx == self.backed_idx) or (self.state in ("BETTING", "FINISH") and idx == self.sel_idx)
                trd_ch = "▼" if self.odds_trend[idx] < 0 else ("▲" if self.odds_trend[idx] > 0 else "─")
                tag = f"#{rank_of[idx]}" if self.state != "BETTING" else ("▸" if is_hi else " ") + str(idx + 1)
                row_s = f"{tag} {r['name']:<5s} S{r['pips_spd']} {self.pool[idx]:4d}CR {share:4.1f}% {self.odds[idx]:4.2f}x{trd_ch} {bar_s}"
                rcol = _lerp(r["rgb"], (255, 255, 255), 0.35) if is_hi else r["rgb"]
                put_str(tr, 1, row_s[: w - 2], rcol, th["panel"] if is_hi else th["bg"])

        # Particles
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr = int(round(py))
            pc = int(round(px))
            if lane_top <= pr < h - 2 and track_x0 <= pc < fin_x:
                ch_grid[pr][pc] = pch
                fg_grid[pr][pc] = _lerp(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # --- ROW h-2: PROPORTIONAL PARI-MUTUEL POOL DISTRIBUTION BAR (ALWAYS VISIBLE!) ---
        pool_r = h - 2
        put_str(pool_r, 0, " POOL: ", th["muted"], th["bg2"])
        bar_start = 7
        bar_avail = max(10, w - bar_start)
        used = 0
        for idx, r in enumerate(self.runners):
            seg_len = (bar_avail - used) if idx == 4 else max(1, int(round((self.pool[idx] / tot_p) * bar_avail)))
            seg_len = min(seg_len, bar_avail - used)
            col = r["rgb"]
            sbg = _lerp(th["bg2"], col, 0.22)
            is_hi = (idx == self.backed_idx) or (self.state in ("BETTING", "FINISH") and idx == self.sel_idx)
            b_ch = "━" if is_hi else "▬"
            lbl = r["name"] if seg_len >= len(r["name"]) + 2 else ""
            l0 = (seg_len - len(lbl)) // 2
            for k in range(seg_len):
                cc = bar_start + used + k
                if cc < w:
                    if lbl and l0 <= k < l0 + len(lbl):
                        ch_grid[pool_r][cc] = lbl[k - l0]
                        fg_grid[pool_r][cc] = (255, 255, 255) if is_hi else col
                    else:
                        ch_grid[pool_r][cc] = b_ch
                        fg_grid[pool_r][cc] = col
                    bg_grid[pool_r][cc] = sbg
            used += seg_len

        # --- ROW h-1: CONTEXT CONTROLS BAR ---
        if self.state == "RACING":
            ctrl = f"RACING HEAT #{self.heat_num} ({self.race_speed}x CAM) · [Space/Enter/c] SPEED 1x/2x/4x · [r] RESET · [?] HELP"
        elif self.state == "FINISH":
            ctrl = f"HEAT #{self.heat_num} COMPLETE · [1-5/↑↓] PRE-PICK · [Space/Enter] NEXT HEAT · [r] RESET · [?] HELP"
        else:
            ctrl = f"[1-5/↑↓] PICK ROACH · [←→] STAKE ({cur_bet_lbl}) · [Space/Enter] BET & START RACE · [r] RESET · [?] HELP"
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], th["text"], th["bg2"])

        if self.show_help:
            self._render_help_overlay(ch_grid, fg_grid, bg_grid, draw_box, put_str)

        return _encode_rows(ch_grid, fg_grid, bg_grid, use_color)

    def _render_help_overlay(self, ch_grid, fg_grid, bg_grid, draw_box, put_str):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("TURBO ROACH BETS — BACK-ALLEY ROACH DERBY STADIUM", th["gold"]),
            ("", th["text"]),
            ("PARI-MUTUEL TOTALISATOR (5% HOUSE RAKE):", th["accent"]),
            ("  Odds_i = (Total_Pool * 0.95) / Pool_i  (crowd bets shift live odds!)", th["text"]),
            ("  ▼ = Odds shortening (heavy crowd backing) · ▲ = Odds drifting up", th["good"]),
            ("", th["text"]),
            ("RUNNER FORM GUIDE & TRACK ZONES:", th["accent2"]),
            ("  SPD (▪▪▪▪): Base sprinting speed   WET: Speed retention in ~ PUDDLES ~", th["text"]),
            ("  TRB (▪▪▪▪): Finish-line TURBO burst on final stretch [72%..100%] »»", th["gold"]),
            ("  [CURVE DRAG 50..68%]: Heavy turn slows all roaches (-8% speed)", th["warn"]),
            ("  PHOTO-FINISH: Exact unbiased sub-tick finish timing with +0.01s deltas!", th["muted"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [1-5 / ↑↓] Select runner (works in BETTING & FINISH pre-pick!)", th["text"]),
            ("  [←/→] Stake: 50 / 100 / 250 / 500 / ALL-IN   [r] Restart · [?] Help", th["text"]),
            ("  [Space/Enter] Bet & Start Race · During Race: 1x / 2x / 4x Turbo Cam!", th["good"]),
        ]
        mw = min(w - 4, 78)
        mh = min(h - 2, len(lines) + 4)
        r0 = max(1, (h - mh) // 2)
        c0 = max(2, (w - mw) // 2)
        draw_box(r0, c0, mw, mh, "ROACH DERBY LEGEND [?/Esc/Space to Close]", th["accent"], th["panel"], title_fg=th["gold"])
        for i, (txt, col) in enumerate(lines[: mh - 2]):
            put_str(r0 + 1 + i, c0 + 2, txt[: mw - 4], col, th["panel"])
