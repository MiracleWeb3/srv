import hashlib
import hmac
import math
import random
import secrets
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


# Paying symbols for Match-3 lottery ticket (~93.0% calibrated prize pool RTP)
# sym: (mult, fg_rgb, bg_rgb, name, odds_pct)
_SYMBOLS = {
    "7": (25, (255, 234, 82),  (58, 42, 12), "JACKPOT", 0.8),
    "★": (10, (255, 96, 224),  (52, 16, 46), "MEGA",    2.0),
    "◆": (5,  (88, 250, 172),  (14, 46, 32), "GEM",     5.0),
    "♣": (2,  (88, 224, 255),  (14, 38, 54), "CLOVER", 14.0),
    "✕": (0,  (140, 112, 124), (26, 20, 26), "BLANK",   0.0),
}
_PAY_KEYS = ("7", "★", "◆", "♣")

_TIERS = (
    ("SILVER",   50,  (198, 212, 232)),
    ("GOLD",     100, (255, 218, 78)),
    ("PLATINUM", 250, (132, 232, 255)),
    ("VIP",      500, (255, 110, 215)),
)

# Multi-line handcrafted gleaming single-width symbol art (5-row big & 3-row medium!)
_ART_BIG = {
    "7": (
        "██████████",
        "      ███▀",
        "    ███▀  ",
        "  ███▀    ",
        " ███  25x ",
    ),
    "★": (
        "    ██    ",
        " ████████ ",
        "  ██████  ",
        " ██▀  ▀██ ",
        " ▀  10x ▀ ",
    ),
    "◆": (
        "   ▄██▄   ",
        " ▄██████▄ ",
        "██████████",
        " ▀██████▀ ",
        "   ▀5x▀   ",
    ),
    "♣": (
        "   ▄██▄   ",
        " ▄█▀██▀█▄ ",
        " ▀██████▀ ",
        "    ██    ",
        " ▄████▄ 2x",
    ),
    "✕": (
        " ╲      ╱ ",
        "  ╲    ╱  ",
        "    ╳╳    ",
        "  ╱    ╲  ",
        " ╱      ╲ ",
    ),
}

_ART_MED = {
    "7": (
        " ██████ ",
        "    ██  ",
        "  ██ 25x",
    ),
    "★": (
        "   ▲▲   ",
        " ◄████► ",
        " ▀ 10x▀ ",
    ),
    "◆": (
        "  ▄██▄  ",
        " ██████ ",
        "  ▀5x▀  ",
    ),
    "♣": (
        "  ▄██▄  ",
        " ██████ ",
        "  ▄██2x ",
    ),
    "✕": (
        " ╲    ╱ ",
        "   ╳╳   ",
        " ╱    ╲ ",
    ),
}

DEFAULT_THEME = {
    "key": "kiosk",
    "name": "GOLDEN KIOSK",
    "bg": (16, 12, 14),
    "bg2": (25, 18, 21),
    "panel": (34, 24, 25),
    "border": (132, 98, 52),
    "text": (250, 242, 224),
    "muted": (164, 144, 118),
    "accent": (252, 208, 76),
    "accent2": (255, 116, 184),
    "good": (92, 242, 158),
    "warn": (255, 198, 68),
    "bad": (248, 82, 102),
    "gold": (255, 228, 96),
}


class Game:
    V2_KEYS = True
    TITLE = "SCRATCH TTY"
    CONTROLS = "[1-9] Стереть · [←→↑↓] Монета · [Space/Enter] Стереть/Новый · [c/x] Всё · [z/0] Тир · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = max(50, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 226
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
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-scratch"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.tier_idx = 1  # GOLD 100 CR
        self.card_cost = _TIERS[self.tier_idx][1]
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.cards_played = 0
        self.cards_won = 0
        self.best_hit = 0
        self.net_pl = 0
        self.last_delta = 0
        self.delta_flash_t = 0.0

        self.cur_r = 1
        self.cur_c = 1
        self.grid = [["✕"] * 3 for _ in range(3)]
        self.scratched = [[False] * 3 for _ in range(3)]
        self.scratch_prog = [[0.0] * 3 for _ in range(3)]
        self.cascade_q = []  # [(r, c)] for staggered Scratch All
        self.cascade_cd = 0.0

        self.win_sym = None
        self.win_mult = 0
        self.settled = False
        self.done_t = 0.0
        self.stub_history = []  # [(nonce, tier_short, win_sym_or_None, net_cr)]
        self.log_lines = []
        self.particles = []
        self.popups = []
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._push_log(f"KIOSK OPEN · PF#{self.commit_short} · 1000 CR", self.theme["gold"])
        self._new_card(silent=True)
        if not silent:
            self.sfx.play("select")

    def _push_log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.theme["text"]
        self.log_lines.insert(0, (msg, col))
        if len(self.log_lines) > 14:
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
        self.w = max(50, int(width))
        self.h = max(14, int(height))
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        gold = th["gold"]

        three_col = (w >= 114 and h >= 24)
        if three_col:
            left_w = max(24, min(40, w // 5))
            right_w = max(28, min(48, int(w * 0.27)))
            center_x = left_w + 1
            center_w = w - left_w - right_w - 2
            right_x = center_x + center_w + 1
            avail_card_w = center_w - 6
            avail_card_h = h - 8
            sep_h = 1
            cell_w = max(12, min(32, (avail_card_w - 4) // 3))
            cell_h = max(4, min(11, (avail_card_h - 4) // 3))
            card_total_w = 3 * cell_w + 4
            card_total_h = 3 * cell_h + 4
            card_x0 = center_x + max(2, (center_w - card_total_w) // 2)
            card_top = 3 + max(0, (h - 6 - card_total_h) // 2)
        else:
            left_w = 0
            center_x = 0
            # Compact 2-zone layout (e.g. 80x20, 100x26)
            right_w = max(25, min(34, int(w * 0.36)))
            center_w = w - right_w - 1
            right_x = center_w + 1
            if h >= 18:
                sep_h = 1
                cell_h = max(3, min(6, (h - 9) // 3))
            else:
                sep_h = 0
                cell_h = max(2, (h - 6) // 3)
            cell_w = max(9, min(18, (center_w - 6) // 3))
            card_total_w = 3 * cell_w + 4
            card_total_h = 3 * cell_h + 2 * sep_h + 2
            card_x0 = max(2, (center_w - card_total_w) // 2)
            card_top = 2 + max(0, (h - 5 - card_total_h) // 2)

        self._lay = {
            "three_col": three_col,
            "left_w": left_w,
            "center_x": center_x,
            "center_w": center_w,
            "right_x": right_x,
            "right_w": right_w,
            "cell_w": cell_w,
            "cell_h": cell_h,
            "sep_h": sep_h,
            "card_x0": card_x0,
            "card_top": card_top,
            "card_total_w": card_total_w,
            "card_total_h": card_total_h,
        }

        ch_grid = [[" "] * w for _ in range(h)]
        fg_grid = [[None] * w for _ in range(h)]
        bg_grid = [[bg] * w for _ in range(h)]

        bg_grid[0] = [panel] * w
        bg_grid[h - 1] = [bg2] * w

        # Precompute rich kiosk counter velvet glow behind the golden ticket!
        cx_glow = card_x0 + card_total_w * 0.5
        cy_glow = card_top + card_total_h * 0.5
        inv_rx = 1.0 / max(10.0, card_total_w * 0.72)
        inv_ry = 1.0 / max(6.0, card_total_h * 0.72)
        glow_tint = _lerp(bg, gold, 0.14)
        side_bg = _lerp(bg2, panel, 0.35)

        for r in range(1, h - 1):
            row_bg = bg_grid[r]
            dy = (r - cy_glow) * inv_ry
            dy2 = dy * dy
            c_start = center_x
            c_end = center_x + center_w
            for c in range(c_start, min(w, c_end)):
                dx = (c - cx_glow) * inv_rx
                d2 = dx * dx + dy2
                if d2 < 1.0:
                    row_bg[c] = _lerp(bg, glow_tint, (1.0 - d2) * 0.85)
            if three_col:
                for c in range(0, left_w):
                    row_bg[c] = side_bg
                ch_grid[r][left_w] = "│"
                fg_grid[r][left_w] = border
                row_bg[left_w] = bg2
            sep_r = right_x - 1
            if 0 <= sep_r < w:
                ch_grid[r][sep_r] = "│"
                fg_grid[r][sep_r] = border
                row_bg[sep_r] = bg2
            for c in range(right_x, w):
                row_bg[c] = side_bg

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    def _cell_rect(self, r, c):
        lay = self._lay
        x0 = lay["card_x0"] + 1 + c * (lay["cell_w"] + 1)
        y0 = lay["card_top"] + 1 + r * (lay["cell_h"] + lay["sep_h"])
        return x0, y0, lay["cell_w"], lay["cell_h"]

    def _cell_center(self, r, c):
        x0, y0, cw, ch = self._cell_rect(r, c)
        return x0 + cw // 2, y0 + ch // 2

    def _pf_rng(self):
        self.nonce += 1
        dig = hmac.new(
            self.server_seed.encode(),
            f"{self.client_seed}:{self.nonce}".encode(),
            hashlib.sha256,
        ).digest()
        return random.Random(int.from_bytes(dig[:8], "big"))

    def _new_card(self, silent=False):
        tier_name, tier_cost, _ = _TIERS[self.tier_idx]
        self.card_cost = tier_cost
        if self.bankroll < self.card_cost:
            self.bankroll += 1000
            self.last_delta = 1000
            self.delta_flash_t = 1.6
            self.border_flash = 0.35
            self.border_flash_col = 226
            self._push_log("+1000 CR KIOSK BAILOUT!", self.theme["gold"])
            if not silent:
                self.sfx.play("boost")

        self.bankroll -= self.card_cost
        self.score = float(self.bankroll)
        self.net_pl -= self.card_cost
        self.last_delta = -self.card_cost
        self.delta_flash_t = 1.2
        self.cards_played += 1
        rng = self._pf_rng()

        # Calibrated pre-determined lottery prize pool (~93.0% RTP)
        roll = rng.random()
        if roll < 0.008:
            win_s = "7"
        elif roll < 0.028:
            win_s = "★"
        elif roll < 0.078:
            win_s = "◆"
        elif roll < 0.218:
            win_s = "♣"
        else:
            win_s = None

        counts = {k: 0 for k in _PAY_KEYS}
        cells = []
        if win_s is not None:
            cells.extend([win_s, win_s, win_s])
            counts[win_s] = 3
        while len(cells) < 9:
            cand = rng.choice(("7", "★", "◆", "♣", "✕", "✕"))
            if cand == "✕":
                cells.append("✕")
            elif cand != win_s and counts[cand] < 2:
                cells.append(cand)
                counts[cand] += 1
        rng.shuffle(cells)

        self.grid = [[cells[r * 3 + c] for c in range(3)] for r in range(3)]
        self.scratched = [[False] * 3 for _ in range(3)]
        self.scratch_prog = [[0.0] * 3 for _ in range(3)]
        self.cascade_q = []
        self.cascade_cd = 0.0
        self.win_sym = None
        self.win_mult = 0
        self.settled = False
        self.done_t = 0.0
        self.status_txt = f"TICKET #{self.nonce} ({tier_name} -{self.card_cost} CR) · [1-9] SCRATCH · [c/x] ALL"
        self.status_rgb = self.theme["accent"]
        self._push_log(f"#{self.nonce} BOUGHT {tier_name} (-{self.card_cost} CR)", self.theme["muted"])

    def _foil_dust(self, x, y, count=8):
        for _ in range(count):
            ttl = random.uniform(0.24, 0.56)
            # Launch outward & downward so flakes peel AWAY from the art!
            vx = random.choice((-1.0, 1.0)) * random.uniform(8.0, 22.0)
            self.particles.append([
                float(x) + random.uniform(-1.0, 1.0),
                float(y) + random.uniform(-0.5, 0.5),
                vx,
                random.uniform(1.5, 7.5),
                random.choice(("▒", "░", "·", "°")),
                ttl,
                ttl,
                (235, 242, 255),
                (108, 118, 142),
                True,  # is_foil -> never covers revealed symbol interior!
            ])

    def _fireworks(self, x, y, count, rgb0, rgb1):
        c0, c1 = _rgb(rgb0), _rgb(rgb1)
        for _ in range(count):
            ttl = random.uniform(0.28, 0.68)
            self.particles.append([
                float(x) + random.uniform(-2.0, 2.0),
                float(y) + random.uniform(-1.0, 1.0),
                random.uniform(-22.0, 22.0),
                random.uniform(-9.0, 7.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                c0,
                c1,
                False,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 1.35, _rgb(rgb)])

    def _check_card_completion(self):
        if self.settled:
            return
        rev_counts = {}
        rev_total = 0
        for r in range(3):
            for c in range(3):
                if self.scratched[r][c]:
                    rev_total += 1
                    sym = self.grid[r][c]
                    rev_counts[sym] = rev_counts.get(sym, 0) + 1

        cx_mid, cy_mid = self._cell_center(1, 1)
        tier_short = _TIERS[self.tier_idx][0][:4]
        for sym in _PAY_KEYS:
            if rev_counts.get(sym, 0) >= 3:
                mult, rgb, _, sname, _ = _SYMBOLS[sym]
                payout = self.card_cost * mult
                self.win_sym = sym
                self.win_mult = mult
                self.settled = True
                self.done_t = 0.0
                self.cascade_q = []
                self.cards_won += 1
                self.best_hit = max(self.best_hit, payout)
                self.bankroll += payout
                self.net_pl += payout
                self.score = float(self.bankroll)
                self.best = max(self.best, int(self.bankroll))
                self.last_delta = payout
                self.delta_flash_t = 2.2
                self.border_flash = 0.42
                self.border_flash_col = 226 if mult >= 10 else 82
                self.shake_t = 0.28
                self.shake_mag = 1.5 if mult >= 10 else 1.0
                self._fireworks(cx_mid, cy_mid, 30, self.theme["gold"], rgb)
                self.status_txt = f"{sname} {sym}-{sym}-{sym} ({mult}x)! +{payout} CR · [Space/Enter] NEW TICKET"
                self.status_rgb = self.theme["gold"] if mult >= 10 else self.theme["good"]
                self.stub_history.insert(0, (self.nonce, tier_short, sym, payout - self.card_cost))
                if len(self.stub_history) > 10:
                    self.stub_history.pop()
                self._push_log(f"#{self.nonce} {sym}{sym}{sym} {mult}x WIN +{payout} CR!", self.status_rgb)
                self.sfx.play("win")
                self._popup(cx_mid, max(2.0, self._lay["card_top"] - 0.5), f"★ {mult}x WIN! +{payout} CR ★", rgb)
                return

        if rev_total >= 9:
            self.settled = True
            self.done_t = 0.0
            self.cascade_q = []
            self.score = float(self.bankroll)
            self.border_flash = 0.16
            self.border_flash_col = 196
            self.status_txt = f"NO MATCH 3 ON TICKET #{self.nonce} · [Space/Enter] BUY NEW TICKET"
            self.status_rgb = self.theme["bad"]
            self.stub_history.insert(0, (self.nonce, tier_short, None, -self.card_cost))
            if len(self.stub_history) > 10:
                self.stub_history.pop()
            self._push_log(f"#{self.nonce} NO MATCH (-{self.card_cost} CR)", self.theme["bad"])
            self.sfx.play("select")
        else:
            # Check for exciting 2/3 NEAR-MISS status!
            for sym in _PAY_KEYS:
                if rev_counts.get(sym, 0) == 2:
                    mult, _, _, sname, _ = _SYMBOLS[sym]
                    self.status_txt = f"2/3 {sname} ({sym}{sym}○)! ONE MORE FOR {self.card_cost * mult} CR!!"
                    self.status_rgb = self.theme["gold"]
                    break

    def _scratch_cell(self, r, c, play_sfx=True):
        if self.scratched[r][c]:
            return False
        self.scratched[r][c] = True
        self.scratch_prog[r][c] = 0.01  # starts smooth 0.26s coin wipe-reveal!
        x0, y0, cw, ch = self._cell_rect(r, c)
        # Emit foil dust from right/bottom edge of cell so it peels cleanly away
        self._foil_dust(x0 + cw - 1, y0 + ch // 2, count=8)
        sym = self.grid[r][c]
        if sym != "✕":
            self._fireworks(x0 + cw // 2, y0, 6, self.theme["gold"], _SYMBOLS[sym][1])
        if play_sfx:
            self.sfx.play("coin" if sym != "✕" else "slash")
        self._check_card_completion()
        return True

    def _start_cascade_all(self):
        if self.settled:
            self._new_card()
            self.sfx.play("select")
            return
        rem = [(r, c) for r in range(3) for c in range(3) if not self.scratched[r][c]]
        if not rem:
            self._new_card()
            self.sfx.play("select")
            return
        # Peel first cell immediately, stagger the rest every 0.045s!
        r0, c0 = rem[0]
        self.cur_r, self.cur_c = r0, c0
        self._scratch_cell(r0, c0, play_sfx=False)
        self.cascade_q = rem[1:]
        self.cascade_cd = 0.045
        self.sfx.play("boost")

    def _cycle_tier(self):
        any_scratched = any(self.scratched[r][c] for r in range(3) for c in range(3))
        old_cost = self.card_cost
        self.tier_idx = (self.tier_idx + 1) % len(_TIERS)
        t_name, t_cost, _ = _TIERS[self.tier_idx]
        if not any_scratched and not self.settled:
            # Seamless instant exchange of untouched ticket!
            self.bankroll += old_cost
            self.net_pl += old_cost
            self.cards_played = max(0, self.cards_played - 1)
            self._new_card(silent=True)
            self.status_txt = f"SWAPPED TO {t_name} TIER ({t_cost} CR) · [1-9] SCRATCH!"
            self.status_rgb = self.theme["gold"]
            self._push_log(f"TIER -> {t_name} ({t_cost} CR)", self.theme["gold"])
        else:
            self.status_txt = f"NEXT TICKET TIER: {t_name} ({t_cost} CR)"
            self.status_rgb = self.theme["gold"]
            self._push_log(f"NEXT TIER -> {t_name} ({t_cost} CR)", self.theme["gold"])
        self.sfx.play("select")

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

        if action in ("action", "0"):
            self._cycle_tier()
            return

        if action in ("1", "2", "3", "4", "5", "6", "7", "8", "9"):
            idx = int(action) - 1
            r, c = divmod(idx, 3)
            if self.settled:
                self._new_card()
                self.cur_r, self.cur_c = r, c
                self.sfx.play("select")
                return
            self.cur_r, self.cur_c = r, c
            if not self._scratch_cell(r, c, play_sfx=True):
                self.sfx.play("select")
            return

        if action == "left":
            self.cur_c = (self.cur_c - 1) % 3
            self.sfx.play("select")
        elif action == "right":
            self.cur_c = (self.cur_c + 1) % 3
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.cur_r = (self.cur_r - 1) % 3
            self.sfx.play("select")
        elif action == "down":
            self.cur_r = (self.cur_r + 1) % 3
            self.sfx.play("select")
        elif action in ("space", "enter"):
            if self.settled:
                self._new_card()
                self.sfx.play("select")
            elif not self.scratched[self.cur_r][self.cur_c]:
                self._scratch_cell(self.cur_r, self.cur_c, play_sfx=True)
            else:
                # Zero dead-click friction: auto-jump to next unscratched cell & scratch it!
                start = self.cur_r * 3 + self.cur_c
                for step_i in range(1, 9):
                    nr, nc = divmod((start + step_i) % 9, 3)
                    if not self.scratched[nr][nc]:
                        self.cur_r, self.cur_c = nr, nc
                        self._scratch_cell(nr, nc, play_sfx=True)
                        break
        elif action == "slow":
            self._start_cascade_all()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_flash_t = max(0.0, self.delta_flash_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        # Smooth 0.26s coin wipe-reveal progress per cell
        for r in range(3):
            for c in range(3):
                if self.scratched[r][c] and self.scratch_prog[r][c] < 1.0:
                    self.scratch_prog[r][c] = min(1.0, self.scratch_prog[r][c] + dt * 3.85)

        # Cascading "Scratch All" wave
        if self.cascade_q and not self.settled and not self.show_help:
            self.cascade_cd -= dt
            while self.cascade_cd <= 0.0 and self.cascade_q and not self.settled:
                nr, nc = self.cascade_q.pop(0)
                self.cur_r, self.cur_c = nr, nc
                self._scratch_cell(nr, nc, play_sfx=False)
                self.cascade_cd += 0.045

        w, h = self.w, self.h
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] + 9.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8], p[9]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 1 <= p[1] < h - 1
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.75, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.settled:
            self.done_t += dt
            if self.win_sym and random.random() < dt * 5.0 and not self.show_help:
                lay = self._lay
                # Fireworks sparkle around the golden ticket frame!
                fx = random.choice((lay["card_x0"], lay["card_x0"] + lay["card_total_w"] - 1))
                fy = random.uniform(lay["card_top"], lay["card_top"] + lay["card_total_h"])
                self._fireworks(fx, fy, 4, self.theme["gold"], _SYMBOLS[self.win_sym][1])

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        three_col = lay["three_col"]
        left_w = lay["left_w"]
        center_x = lay["center_x"]
        center_w = lay["center_w"]
        right_x = lay["right_x"]
        right_w = lay["right_w"]
        cell_w = lay["cell_w"]
        cell_h = lay["cell_h"]
        sep_h = lay["sep_h"]
        card_x0 = lay["card_x0"]
        card_top = lay["card_top"]
        card_total_w = lay["card_total_w"]
        card_total_h = lay["card_total_h"]

        ch_grid = [row[:] for row in self._bg_ch]
        fg_grid = [row[:] for row in self._bg_fg]
        bg_grid = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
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

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.5)
        tier_name, tier_cost, tier_col = _TIERS[self.tier_idx]

        # Count currently revealed paying symbols (for 2/3 NEAR! highlighting!)
        rev_counts = {k: 0 for k in _PAY_KEYS}
        cleared = 0
        for r in range(3):
            for c in range(3):
                if self.scratched[r][c]:
                    cleared += 1
                    s_ch = self.grid[r][c]
                    if s_ch in rev_counts:
                        rev_counts[s_ch] += 1
        near_syms = {k for k, v in rev_counts.items() if v == 2 and not self.settled}

        # --- ROW 0: GOLDEN TICKET KIOSK HEADER ---
        left_h = f" ✦ GOLDEN TICKET KIOSK · {tier_name} ({self.card_cost} CR) · PF#{self.commit_short} · #{self.nonce}"
        delta_s = f" ({'+' if self.last_delta > 0 else ''}{self.last_delta})" if (self.delta_flash_t > 0 and self.last_delta != 0) else ""
        right_h = f" BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} "
        rhx = max(2, w - len(right_h))
        put_str(0, 0, left_h, tier_col, th["panel"], max_x=rhx - 1)
        rc_hud = th["good"] if (self.delta_flash_t > 0 and self.last_delta > 0) else (th["bad"] if (self.delta_flash_t > 0 and self.last_delta < 0) else th["gold"])
        put_str(0, rhx, right_h, rc_hud, th["panel"])

        # --- LEFT ZONE: TICKET TIER SELECTOR & STUB STACK (3-column mode) ---
        if three_col:
            draw_box(1, 1, left_w - 2, 7, "TICKET TIER [z/0]", th["gold"], th["panel"], title_fg=th["gold"])
            for ti, (tnm, tcost, tcol) in enumerate(_TIERS):
                sel_t = (ti == self.tier_idx)
                row_s = f"▸{tnm:<8s} {tcost:3d} CR◂" if sel_t else f" {tnm:<8s} {tcost:3d} CR "
                put_str(2 + ti, 2, row_s.center(left_w - 4)[: left_w - 4], (16, 14, 18) if sel_t else tcol, tcol if sel_t else th["panel"])
            put_str(6, 3, f"MAX WIN: {self.card_cost * 25:,} CR"[: left_w - 6], th["accent"], th["panel"])

            # Ticket Stub Stack
            st_r = 8
            st_h = max(6, (h - 1) - st_r)
            draw_box(st_r, 1, left_w - 2, st_h, "RECENT TICKET STUBS", th["border"], th["bg2"], title_fg=th["accent"])
            inner_sw = left_w - 6
            cur_sr = st_r + 1
            if not self.stub_history:
                put_str(cur_sr + 1, 3, "Scratch tickets to", th["muted"], th["bg2"], max_x=left_w - 2)
                put_str(cur_sr + 2, 3, "stack stubs here!", th["muted"], th["bg2"], max_x=left_w - 2)
            else:
                for sno, stier, swin, snet in self.stub_history:
                    if cur_sr + 2 >= st_r + st_h - 3:
                        break
                    scol = th["gold"] if (snet > 0 and swin in ("7", "★")) else (th["good"] if snet > 0 else th["bad"])
                    sym_tag = f"{swin}{swin}{swin}" if swin else "✕✕✕"
                    net_s = f"+{snet}" if snet >= 0 else f"{snet}"
                    put_str(cur_sr, 3, "┌" + "─" * max(2, inner_sw - 2) + "┐", th["border"], th["bg2"], max_x=left_w - 2)
                    line = f"#{sno:<3d} {sym_tag} {net_s:>6s}CR"
                    put_str(cur_sr + 1, 3, "│" + line[: max(0, inner_sw - 2)].center(max(0, inner_sw - 2)) + "│", scol, th["panel"], max_x=left_w - 2)
                    cur_sr += 2
                if cur_sr < st_r + st_h - 3:
                    put_str(cur_sr, 3, "└" + "─" * max(2, inner_sw - 2) + "┘", th["border"], th["bg2"], max_x=left_w - 2)
            # Tactile barcode footer on stub box!
            if st_h >= 8:
                bc = "║▌█║▌│█║▌█│║▌█║▌"[: inner_sw]
                put_str(st_r + st_h - 3, 3 + max(0, (inner_sw - len(bc)) // 2), bc, th["muted"], th["bg2"])
                put_str(st_r + st_h - 2, 3, f"PF#{self.commit_short} · RTP 93%"[: inner_sw].center(inner_sw), th["muted"], th["bg2"])

        # --- CENTER ZONE: HUGE 3x3 GOLDEN METALLIC FOIL TICKET ---
        frame_c = _lerp(th["gold"], (255, 255, 255), 0.4 * pulse) if self.win_sym else th["gold"]
        frame_bg = _lerp(th["bg"], th["panel"], 0.65)
        seg = "═" * cell_w
        top_b = f"╔{seg}╦{seg}╦{seg}╗"
        mid_b = f"╠{seg}╬{seg}╬{seg}╣"
        bot_b = f"╚{seg}╩{seg}╩{seg}╝"

        # Ornate ticket header banner above the 3x3 grid
        if card_top >= 2:
            hdr_t = f"✦ {tier_name} LOTTO #{self.nonce} · MATCH 3 TO WIN UP TO {self.card_cost * 25:,} CR ✦"
            hdr_t = hdr_t[: max(1, center_w - 2)]
            hx = center_x + max(1, (center_w - len(hdr_t)) // 2)
            put_str(card_top - 1, hx, hdr_t, th["gold"], th["bg"])

        # Draw perforated ticket side borders (┆) outside the double-line gold frame!
        if card_x0 - 2 >= center_x and card_x0 + card_total_w + 1 < center_x + center_w:
            for pr in range(card_top, min(h - 2, card_top + card_total_h)):
                perf_ch = "◈" if pr in (card_top, card_top + card_total_h - 1) else "┆"
                put(pr, card_x0 - 2, perf_ch, th["border"], th["bg"], shake=True)
                put(pr, card_x0 + card_total_w + 1, perf_ch, th["border"], th["bg"], shake=True)

        put_str(card_top + sh_y, card_x0 + sh_x, top_b, frame_c, frame_bg, max_x=center_x + center_w)

        # Track revealed cell rectangles so foil dust NEVER corrupts revealed art!
        revealed_rects = []
        use_big_art = (cell_h >= 7 and cell_w >= 14)
        use_med_art = (not use_big_art and cell_h >= 3 and cell_w >= 10)
        foil_phase = self.t * 4.5

        for r in range(3):
            row_start = card_top + 1 + r * (cell_h + sep_h)
            for c in range(3):
                cx = card_x0 + 1 + c * (cell_w + 1)
                key_num = r * 3 + c + 1
                sel = (r == self.cur_r and c == self.cur_c and not self.settled)
                is_scr = self.scratched[r][c]
                prog = self.scratch_prog[r][c]
                sym = self.grid[r][c]
                mult_s, fg_s, bg_s, sname, _ = _SYMBOLS[sym]
                is_win_tile = (self.win_sym is not None and sym == self.win_sym)
                is_near_tile = (is_scr and sym in near_syms)

                if is_scr:
                    revealed_rects.append((row_start, row_start + cell_h - 1, cx, cx + cell_w - 1))

                # Prepare symbol art lines for this cell if scratched
                art_lines = None
                art_r0 = 0
                if is_scr:
                    if use_big_art:
                        art_lines = _ART_BIG[sym]
                    elif use_med_art:
                        art_lines = _ART_MED[sym]
                    else:
                        art_lines = (f" {sym} ({mult_s}x) " if mult_s > 0 else f"  {sym}  ",)
                    art_r0 = (cell_h - len(art_lines)) // 2

                # Precompute base revealed colors
                if is_win_tile:
                    rev_fg = _lerp(fg_s, (255, 255, 255), 0.45 * pulse)
                    rev_bg = _lerp(bg_s, (105, 84, 22), 0.45 * pulse)
                elif is_near_tile:
                    rev_fg = _lerp(fg_s, (255, 255, 255), 0.28 * pulse)
                    rev_bg = _lerp(bg_s, (86, 66, 20), 0.35 * pulse)
                else:
                    rev_fg = fg_s
                    rev_bg = bg_s

                coin_c = _lerp(th["gold"], (255, 255, 220), pulse)
                mid_sub = cell_h // 2

                for sub in range(cell_h):
                    rr = row_start + sub
                    if c == 0:
                        put(rr, card_x0, "║", frame_c, frame_bg, shake=True)
                    put(rr, cx + cell_w, "║", frame_c, frame_bg, shake=True)

                    # Foil sheen for this sub-row
                    sheen = 0.5 + 0.5 * math.sin(foil_phase + r * 0.9 + c * 1.1 + sub * 0.45)
                    foil_fg = _lerp((154, 166, 192), (244, 248, 255), sheen)
                    foil_bg = _lerp((54, 60, 78), (98, 106, 130), sheen)
                    sel_bg = _lerp((72, 62, 38), (104, 88, 46), pulse)

                    if is_scr and prog >= 1.0:
                        # FULLY REVEALED CELL: crisp multi-line art + crown/near-miss highlight!
                        if art_r0 <= sub < art_r0 + len(art_lines):
                            line_s = art_lines[sub - art_r0].center(cell_w)[:cell_w]
                            c_fg = rev_fg
                        elif sub == 0 and cell_h >= 7:
                            if is_win_tile:
                                line_s = f"✦ {sname} WIN ✦".center(cell_w)[:cell_w]
                                c_fg = th["gold"]
                            elif is_near_tile:
                                line_s = "✦ 2/3 NEAR!! ✦".center(cell_w)[:cell_w]
                                c_fg = th["gold"]
                            else:
                                line_s = f" [{key_num}] {sname} ".ljust(cell_w)[:cell_w]
                                c_fg = th["muted"]
                        elif sub == cell_h - 1 and cell_h >= 7 and mult_s > 0:
                            line_s = f"PAY {self.card_cost * mult_s:,} CR".center(cell_w)[:cell_w]
                            c_fg = th["gold"] if (is_win_tile or is_near_tile) else rev_fg
                        else:
                            line_s = " " * cell_w
                            c_fg = rev_fg

                        for i_ch, ch_c in enumerate(line_s):
                            is_rim = (is_win_tile or is_near_tile) and (i_ch == 0 or i_ch == cell_w - 1)
                            put(rr, cx + i_ch, "░" if (is_rim and ch_c == " ") else ch_c, th["gold"] if is_rim else c_fg, rev_bg, shake=True)
                    elif is_scr:
                        # REALISTIC DIAGONAL COIN WIPE-REVEAL!
                        wipe_x = int(prog * (cell_w + 3)) - (sub - mid_sub)
                        art_line = art_lines[sub - art_r0].center(cell_w)[:cell_w] if (art_r0 <= sub < art_r0 + len(art_lines)) else (" " * cell_w)
                        for i_ch in range(cell_w):
                            if i_ch < wipe_x - 1:
                                put(rr, cx + i_ch, art_line[i_ch], rev_fg, rev_bg, shake=True)
                            elif i_ch <= wipe_x:
                                ch_e = "◎" if (sub == mid_sub and i_ch == wipe_x) else ("░" if i_ch < wipe_x else "▒")
                                put(rr, cx + i_ch, ch_e, coin_c if ch_e == "◎" else (245, 248, 255), (80, 74, 56), shake=True)
                            else:
                                put(rr, cx + i_ch, "▓", foil_fg, foil_bg, shake=True)
                    else:
                        # UNSCRATCHED METALLIC HOLOGRAPHIC FOIL + [1-9] NUMBER + COIN CURSOR!
                        if sel:
                            if sub == mid_sub:
                                core = "▸ ◎ ◂" if cell_w >= 9 else "▸◎◂"
                                pad_l = max(0, (cell_w - len(core)) // 2)
                                pad_r = max(0, cell_w - len(core) - pad_l)
                                line_s = ("▓" * pad_l) + core + ("▓" * pad_r)
                            elif sub == 0:
                                tag = f"[{key_num}]"
                                line_s = tag + ("▓" * max(0, cell_w - len(tag)))
                            elif sub == cell_h - 1 and cell_h >= 5:
                                line_s = " SCRATCH ".center(cell_w, "▓")[:cell_w]
                            else:
                                line_s = "▓" * cell_w
                            for i_ch, ch_c in enumerate(line_s):
                                hi_c = ch_c != "▓"
                                put(rr, cx + i_ch, ch_c, coin_c if hi_c else foil_fg, sel_bg, shake=True)
                        else:
                            if sub == 0:
                                tag = f"[{key_num}]"
                                line_s = tag + ("▓" * max(0, cell_w - len(tag)))
                            elif sub == mid_sub and cell_h >= 5:
                                line_s = " ✦ ✦ ".center(cell_w, "▓")[:cell_w]
                            else:
                                line_s = "▓" * cell_w
                            for i_ch, ch_c in enumerate(line_s):
                                is_tag = (sub == 0 and i_ch < 3)
                                put(rr, cx + i_ch, ch_c, th["gold"] if is_tag else foil_fg, th["panel"] if is_tag else foil_bg, shake=True)

            if sep_h and r < 2:
                sep_r = row_start + cell_h
                put_str(sep_r + sh_y, card_x0 + sh_x, mid_b, frame_c, frame_bg, max_x=center_x + center_w)

        bot_r = card_top + 1 + 3 * cell_h + 2 * sep_h
        put_str(bot_r + sh_y, card_x0 + sh_x, bot_b, frame_c, frame_bg, max_x=center_x + center_w)

        # Foil Cleared Progress Bar & Status Banner (ALWAYS INSIDE h ROWS!)
        prog_r = min(h - 3, bot_r + 1)
        if prog_r > bot_r or prog_r == h - 3:
            bar_w = min(max(12, card_total_w - 22), center_w - 24)
            if bar_w >= 8:
                fill = int(round((cleared / 9.0) * bar_w))
                p_lbl = f"FOIL: "
                p_end = f" {cleared}/9 ({int(cleared * 100 / 9)}%)"
                px_start = center_x + max(1, (center_w - (len(p_lbl) + bar_w + len(p_end))) // 2)
                put_str(prog_r, px_start, p_lbl, th["muted"], th["bg"])
                for bi in range(bar_w):
                    if bi < fill:
                        bc = _lerp(th["accent"], th["gold"], bi / float(max(1, bar_w - 1)))
                        put(prog_r, px_start + len(p_lbl) + bi, "━", bc, th["panel"])
                    else:
                        put(prog_r, px_start + len(p_lbl) + bi, "░", th["border"], th["bg2"])
                put_str(prog_r, px_start + len(p_lbl) + bar_w, p_end, th["gold"] if cleared == 9 else th["text"], th["bg"])

        stat_r = h - 2
        st_txt = self.status_txt[: max(1, center_w - 2)]
        put_str(stat_r, center_x + max(1, (center_w - len(st_txt)) // 2), st_txt, self.status_rgb, th["bg"], max_x=center_x + center_w)

        # --- RIGHT ZONE: PRIZE ODDS & PAYTABLE + LIVE MATCH-3 TRACKER + EVENT LOG ---
        rx0 = right_x
        rw = right_w - 1
        cur_rr = 1

        # 1. Prize Odds & Paytable Box
        pt_h = 7 if h >= 22 else 6
        draw_box(cur_rr, rx0, rw, pt_h, "PRIZE ODDS (RTP 93%)", th["gold"], th["panel"], title_fg=th["gold"])
        for pi, sym in enumerate(_PAY_KEYS):
            mult_s, fg_s, _, sname, odds_p = _SYMBOLS[sym]
            pay_v = self.card_cost * mult_s
            if rw >= 30:
                line = f"{sym} {sym} {sym}  {mult_s:2d}x  {pay_v:6,d}CR  ({odds_p:4.1f}%)"
            else:
                line = f"{sym}{sym}{sym} {mult_s:2d}x {pay_v:5d} ({odds_p:.1f}%)"
            put_str(cur_rr + 1 + pi, rx0 + 2, line[: rw - 4], fg_s, th["panel"])
        if pt_h >= 7:
            put_str(cur_rr + 5, rx0 + 2, f"TIER: {tier_name} ({self.card_cost} CR) [z/0]"[: rw - 4], tier_col, th["panel"])
        cur_rr += pt_h

        # 2. Live Match-3 Tracker Box
        tr_h = 6
        if cur_rr + tr_h <= h - 1:
            draw_box(cur_rr, rx0, rw, tr_h, "LIVE MATCH-3 TRACKER", th["accent"], th["bg2"], title_fg=th["accent"])
            for ti, sym in enumerate(_PAY_KEYS):
                cnt = rev_counts[sym]
                _, scol, _, sname, _ = _SYMBOLS[sym]
                pips = ("●" * cnt) + ("○" * (3 - cnt))
                tag = " ★WIN!!" if cnt >= 3 else (" NEAR!!" if cnt == 2 else "")
                line = f" {sym} {pips} {cnt}/3 {sname:<7s}{tag}"
                t_col = th["gold"] if cnt >= 2 else scol
                put_str(cur_rr + 1 + ti, rx0 + 2, line[: rw - 4], t_col, th["bg2"])
            cur_rr += tr_h

        # 3. Session Stats & Persistent Event Log
        rem_h = (h - 1) - cur_rr
        if rem_h >= 4:
            wr = int(round((self.cards_won / max(1, self.cards_played)) * 100)) if self.cards_played else 0
            draw_box(cur_rr, rx0, rw, rem_h, "SESSION & KIOSK LOG", th["border"], th["panel"], title_fg=th["text"])
            s1 = f"CARDS:{self.cards_played} · WIN:{self.cards_won} ({wr}%) · BEST:{self.best_hit}"
            put_str(cur_rr + 1, rx0 + 2, s1[: rw - 4], th["gold"], th["panel"])
            if rem_h >= 6:
                net_s = f"+{self.net_pl}" if self.net_pl >= 0 else f"{self.net_pl}"
                put_str(cur_rr + 2, rx0 + 2, f"NET P&L: {net_s} CR"[: rw - 4], th["good"] if self.net_pl >= 0 else th["bad"], th["panel"])
                put_str(cur_rr + 3, rx0 + 1, "─" * max(0, rw - 2), th["border"], th["panel"])
                for li, (lmsg, lcol) in enumerate(self.log_lines[: rem_h - 5]):
                    put_str(cur_rr + 4 + li, rx0 + 2, lmsg[: rw - 4], lcol, th["panel"])
            else:
                for li, (lmsg, lcol) in enumerate(self.log_lines[: rem_h - 3]):
                    put_str(cur_rr + 2 + li, rx0 + 2, lmsg[: rw - 4], lcol, th["panel"])

        # Particles: MASK OUT revealed cell interiors for foil dust so symbols are NEVER obscured!
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1, is_foil in self.particles:
            pr = int(round(py))
            pc = int(round(px))
            if not (1 <= pr < h - 1 and center_x <= pc < center_x + center_w):
                continue
            blocked = False
            for r0, r1, c0, c1 in revealed_rects:
                if r0 <= pr <= r1 and c0 <= pc <= c1:
                    if is_foil or ch_grid[pr][pc] != " ":
                        blocked = True
                    break
            if blocked:
                continue
            ch_grid[pr][pc] = pch
            fg_grid[pr][pc] = _lerp(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # Popups (clamped cleanly above card)
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(center_x + 1, min(center_x + center_w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp(th["muted"], rgb, min(1.0, ttl * 2.0))
            put_str(ri, ci, txt, col, th["panel"], max_x=center_x + center_w)

        # --- ROW h-1: CONTEXT ACTION BAR ---
        ctrl = "[1-9] SCRATCH CELL · [←→↑↓] MOVE COIN · [Space/Enter] SCRATCH/NEW · [c/x] SCRATCH ALL · [z/0] TIER · [r] RESET · [?] HELP"
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], th["text"], th["bg2"])

        if self.show_help:
            self._render_help_overlay(ch_grid, fg_grid, bg_grid, draw_box, put_str)

        return _encode_rows(ch_grid, fg_grid, bg_grid, use_color)

    def _render_help_overlay(self, ch_grid, fg_grid, bg_grid, draw_box, put_str):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("SCRATCH TTY — GOLDEN TICKET KIOSK (MATCH-3 LOTTERY)", th["gold"]),
            ("", th["text"]),
            ("PRIZE POOL & ODDS (93.0% CALIBRATED RTP, PROVABLY FAIR HMAC-SHA256):", th["accent"]),
            ("  7 7 7  JACKPOT   25x stake   0.8% chance   (e.g. 2,500 CR on Gold)", _SYMBOLS["7"][1]),
            ("  ★ ★ ★  MEGA      10x stake   2.0% chance   (e.g. 1,000 CR on Gold)", _SYMBOLS["★"][1]),
            ("  ◆ ◆ ◆  GEM        5x stake   5.0% chance   (e.g.   500 CR on Gold)", _SYMBOLS["◆"][1]),
            ("  ♣ ♣ ♣  CLOVER     2x stake  14.0% chance   (e.g.   200 CR on Gold)", _SYMBOLS["♣"][1]),
            ("  ✕      BLANK     No prize   — Reveal 3 matching icons anywhere to win!", _SYMBOLS["✕"][1]),
            ("", th["text"]),
            ("TICKET TIERS: SILVER 50 · GOLD 100 · PLATINUM 250 · VIP 500 CR", th["gold"]),
            ("  Switching tier on an unscratched ticket swaps & refunds immediately!", th["muted"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [1-9] Instant scratch cell 1..9    [←→↑↓/WASD] Move golden coin", th["text"]),
            ("  [Space/Enter] Scratch (or auto-next / new card) · [c/x] Cascade All", th["good"]),
            ("  [z/e/f or 0] Switch Tier · [r] Restart · [?/Esc/Space] Close Help", th["text"]),
        ]
        mw = min(w - 4, 76)
        mh = min(h - 2, len(lines) + 4)
        r0 = max(1, (h - mh) // 2)
        c0 = max(2, (w - mw) // 2)
        draw_box(r0, c0, mw, mh, "GOLDEN KIOSK LEGEND [?/Esc/Space to Close]", th["gold"], th["panel"], title_fg=th["gold"])
        for i, (txt, col) in enumerate(lines[: mh - 2]):
            put_str(r0 + 1 + i, c0 + 2, txt[: mw - 4], col, th["panel"])
