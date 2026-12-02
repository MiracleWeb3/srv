import hashlib
import hmac
import math
import random
import secrets
import time


_SENTINEL = object()
MAX_FLOORS = 10
_BET_TIERS = (50, 100, 250, 500, 1000)

_DEFAULT_THEME = {
    "key": "obsidian_tower",
    "name": "OBSIDIAN SKYSCRAPER",
    "bg": (11, 10, 14),
    "bg2": (17, 15, 22),
    "panel": (23, 20, 30),
    "border": (86, 74, 62),
    "text": (244, 238, 228),
    "muted": (146, 136, 124),
    "accent": (238, 188, 82),
    "accent2": (112, 214, 246),
    "good": (88, 240, 158),
    "warn": (248, 196, 76),
    "bad": (246, 76, 102),
    "gold": (255, 226, 106),
}


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(r, g, b):
    return (_clamp(r), _clamp(g), _clamp(b))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


class Game:
    V2_KEYS = True
    TITLE = "TOWER CLIMB"
    CONTROLS = "[1/2/3] Дверь сразу · [←/→ + Space] Шаг · [c] Cash Out · [↑/↓] Ставка · [r] Новая башня · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-obsidian-tower"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:10]

        self.bankroll = 1000
        self.bet_idx = 1  # 100 CR
        self.active_bet = _BET_TIERS[self.bet_idx]
        self.bet_staked = False
        self.best = 1000
        self.score = 1000.0
        self.climbs_total = 0
        self.climbs_won = 0
        self.best_floor = 0

        self.traps = []
        self.picks = []
        self.cur_floor = 0
        self.cur_col = 1
        self.state = "CLIMB"  # CLIMB | WON | TRAP
        self.state_t = 0.0
        self.boom_pos = None
        self.last_payout = 0
        self.last_mult = 1.00

        self.status_msg = "LOBBY ARMED · PRESS [1], [2], OR [3] TO ENTER FLOOR 1"
        self.status_kind = "accent"
        self.delta_txt = ""
        self.delta_kind = "good"
        self.delta_t = 0.0

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.auto_mode = False
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.show_help = False
        self.t = 0.0

        self.log_lines = []
        self.particles = []
        self._ansi_cache = {}
        self.theme = dict(_DEFAULT_THEME)
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self._rebuild_bg()
        self._log("OBSIDIAN TOWER OPEN · 1000 CR · 10 FLOORS", "accent")
        self._new_tower(quiet=True)

    @staticmethod
    def _mult_for(k):
        if k <= 0:
            return 1.00
        # Exact unbiased formula: floor((3/2)^k * 0.99, 2dp) -> 1.48 .. 57.08x
        return math.floor(((1.5 ** k) * 0.99) * 100.0) / 100.0

    def _log(self, text, kind="text"):
        self.log_lines.insert(0, (text, kind))
        if len(self.log_lines) > 24:
            self.log_lines = self.log_lines[:24]

    def _flash_delta(self, text, kind="good"):
        self.delta_txt = text
        self.delta_kind = kind
        self.delta_t = 2.4

    def _set_status(self, msg, kind="accent"):
        self.status_msg = msg
        self.status_kind = kind

    def set_theme(self, theme):
        merged = dict(_DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v[0], v[1], v[2])
                else:
                    merged[k] = v
        self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        nw = max(40, int(width))
        nh = max(12, int(height))
        if nw == self.w and nh == self.h:
            return
        self.w = nw
        self.h = nh
        self.particles = [
            p for p in self.particles if 0 <= p[0] < nw and 1 <= p[1] < nh - 1
        ]
        self._rebuild_bg()

    def _compute_layout(self):
        w, h = self.w, self.h
        wide = w >= 110 and h >= 24
        med = (not wide) and w >= 88 and h >= 20

        # 3 Zones: Elevator Rail | Obsidian Skyscraper Facade | Telemetry HUD
        if wide:
            rail_w = max(22, min(34, int(w * 0.15)))
            hud_w = max(38, min(78, int(w * 0.34)))
        elif med:
            rail_w = 18
            hud_w = 28
        else:
            rail_w = 13
            hud_w = 24

        tower_x0 = rail_w + 1
        tower_w = max(30, w - rail_w - hud_w - 3)
        hud_x0 = tower_x0 + tower_w + 1
        hud_w = max(18, w - hud_x0 - 1)

        # Floor vertical height scales dynamically so ALL 10 floors fill the full skyscraper!
        # Available interior rows: 1 .. h-2 (total = h - 2)
        avail_h = max(10, h - 2)
        if avail_h >= 48:
            floor_h = 4
            crown_h = 4
            base_h = 3
        elif avail_h >= 36:
            floor_h = 3
            crown_h = 3
            base_h = 2
        elif avail_h >= 24:
            floor_h = 2
            crown_h = 2
            base_h = 2
        else:
            floor_h = 1
            crown_h = 2 if avail_h >= 14 else 1
            base_h = 2 if avail_h >= 15 else 1

        tot_tower_h = MAX_FLOORS * floor_h
        # Bottom-most row of Floor 0 (F1) sits cleanly above base_h
        bot_base = (h - 2) - base_h
        top_fl_r = bot_base - tot_tower_h + 1
        # Center vertically if extra vertical margin exists
        extra = top_fl_r - (1 + crown_h)
        if extra > 1:
            shift = extra // 2
            bot_base -= shift
            top_fl_r -= shift
        if top_fl_r < 2:
            top_fl_r = 2
            bot_base = min(h - 3, top_fl_r + tot_tower_h - 1)

        # 3 sculpted doors inside tower_w (leaving 3-col obsidian walls each side)
        wall_pad = 4 if wide else 2
        inner_tw = max(21, tower_w - wall_pad * 2)
        door_gap = 3 if inner_tw >= 64 else (2 if inner_tw >= 36 else 1)
        door_w = max(6, (inner_tw - 2 * door_gap) // 3)
        if door_w > 32:
            door_w = 32
        doors_span = 3 * door_w + 2 * door_gap
        doors_x0 = tower_x0 + max(2, (tower_w - doors_span) // 2)

        return {
            "wide": wide,
            "med": med,
            "rail_w": rail_w,
            "tower_x0": tower_x0,
            "tower_w": tower_w,
            "hud_x0": hud_x0,
            "hud_w": hud_w,
            "floor_h": floor_h,
            "crown_h": crown_h,
            "base_h": base_h,
            "top_fl_r": top_fl_r,
            "bot_base": bot_base,
            "door_w": door_w,
            "door_gap": door_gap,
            "doors_span": doors_span,
            "doors_x0": doors_x0,
        }

    def _floor_top_r(self, fl):
        lay = self._lay
        # fl = 0 is bottom floor F1; fl = 9 is top floor F10
        return lay["bot_base"] - (fl + 1) * lay["floor_h"] + 1

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        accent = th["accent"]

        self._lay = self._compute_layout()
        lay = self._lay
        rail_w = lay["rail_w"]
        tower_x0 = lay["tower_x0"]
        tower_w = lay["tower_w"]
        hud_x0 = lay["hud_x0"]

        ch_buf = [[" "] * w for _ in range(h)]
        fg_buf = [[None] * w for _ in range(h)]
        bg_buf = [[bg] * w for _ in range(h)]

        hud_bg = _lerp_rgb(bg, panel, 0.45)
        rail_bg = _lerp_rgb(bg, panel, 0.35)
        wall_fg = _lerp_rgb(border, accent, 0.25)
        wall_bg = _lerp_rgb(bg, panel, 0.65)
        star_fg = _lerp_rgb(bg, muted, 0.38)

        for r in range(h):
            if r == 0:
                bg_buf[r] = [panel] * w
                continue
            if r == h - 1:
                bg_buf[r] = [bg2] * w
                continue
            frac = r / float(max(1, h - 2))
            sky_bg = _lerp_rgb(bg, bg2, frac)
            br = bg_buf[r]
            for c in range(rail_w):
                br[c] = rail_bg
            br[rail_w] = bg
            for c in range(tower_x0, tower_x0 + tower_w):
                br[c] = sky_bg
            br[tower_x0 + tower_w] = bg
            for c in range(hud_x0, w):
                br[c] = hud_bg

        # Vertical dividers between zones
        for r in range(1, h - 1):
            ch_buf[r][rail_w] = "│"
            fg_buf[r][rail_w] = border
            ch_buf[r][tower_x0 + tower_w] = "║"
            fg_buf[r][tower_x0 + tower_w] = border

        # Night sky stars strictly above skyscraper roof
        rng = random.Random(w * 733 + h * 19)
        fl_left = max(tower_x0 + 1, lay["doors_x0"] - 2)
        fl_right = min(tower_x0 + tower_w - 2, lay["doors_x0"] + lay["doors_span"] + 1)
        sky_bot = max(1, lay["top_fl_r"] - 1)
        for _ in range(18):
            sr = rng.randint(1, sky_bot)
            sc = rng.randint(tower_x0 + 1, max(tower_x0 + 1, tower_x0 + tower_w - 2))
            ch_buf[sr][sc] = rng.choice(("·", "✧", "."))
            fg_buf[sr][sc] = star_fg

        # Obsidian skyscraper architectural side columns framing all 10 floors!
        for r in range(lay["top_fl_r"], lay["bot_base"] + 1):
            if 1 <= r < h - 1:
                if fl_left - 1 >= tower_x0:
                    ch_buf[r][fl_left - 1] = "▓" if (r % 2 == 0) else "▒"
                    fg_buf[r][fl_left - 1] = wall_fg
                    bg_buf[r][fl_left - 1] = wall_bg
                ch_buf[r][fl_left] = "║"
                fg_buf[r][fl_left] = border
                ch_buf[r][fl_right] = "║"
                fg_buf[r][fl_right] = border
                if fl_right + 1 < tower_x0 + tower_w:
                    ch_buf[r][fl_right + 1] = "▓" if (r % 2 == 0) else "▒"
                    fg_buf[r][fl_right + 1] = wall_fg
                    bg_buf[r][fl_right + 1] = wall_bg

        # Massive Granite Lobby Foundation below Floor 1
        base_r = lay["bot_base"] + 1
        if base_r < h - 1:
            for c in range(max(tower_x0, fl_left - 2), min(tower_x0 + tower_w, fl_right + 3)):
                ch_buf[base_r][c] = "═"
                fg_buf[base_r][c] = accent
                bg_buf[base_r][c] = wall_bg
            if base_r + 1 < h - 1:
                lbl = " OBSIDIAN TOWER FOUNDATION · 3 DOORS · 1 PF TRAP PER FLOOR "
                if len(lbl) > tower_w - 4:
                    lbl = " OBSIDIAN LOBBY · 2/3 SAFE "
                lx = tower_x0 + max(1, (tower_w - len(lbl)) // 2)
                for i, ch in enumerate(lbl):
                    if tower_x0 <= lx + i < tower_x0 + tower_w:
                        ch_buf[base_r + 1][lx + i] = ch
                        fg_buf[base_r + 1][lx + i] = muted

        # Elevator Rail Header on row 1
        ehdr = " ELEVATOR RAIL " if rail_w >= 17 else " ELEVATOR "
        ex0 = max(1, (rail_w - len(ehdr)) // 2)
        for i, ch in enumerate(ehdr):
            if ex0 + i < rail_w:
                ch_buf[1][ex0 + i] = ch
                fg_buf[1][ex0 + i] = accent

        self._bg_ch = ch_buf
        self._bg_fg = fg_buf
        self._bg_bg = bg_buf

    def _pf_traps(self):
        """Unbiased rejection-sampled HMAC-SHA256 trap layout committed before climb."""
        self.nonce += 1
        traps = []
        limit = (1 << 64) - ((1 << 64) % 3)
        for fl in range(MAX_FLOORS):
            cursor = 0
            while True:
                msg = f"{self.client_seed}:{self.nonce}:{fl}:{cursor}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:8], "big")
                if v < limit:
                    traps.append(v % 3)
                    break
                cursor += 1
        return traps

    def _ensure_bankroll(self):
        if self.bankroll < _BET_TIERS[0]:
            self.bankroll = 1000
            self.score = float(self.bankroll)
            self._flash_delta("RELOAD +1000 CR", "gold")
            self._log("RELOAD +1000 CR (Skyscraper Credit)", "gold")
            self.border_flash = 0.28
            self.border_flash_col = 226
            self.sfx.play("boost")
        if _BET_TIERS[self.bet_idx] > self.bankroll:
            best_i = 0
            for i, b in enumerate(_BET_TIERS):
                if b <= self.bankroll:
                    best_i = i
            self.bet_idx = best_i
            self._log(f"STAKE AUTO-FIT -> {_BET_TIERS[best_i]} CR", "warn")

    def _new_tower(self, quiet=False):
        if self.state == "CLIMB" and self.bet_staked and self.cur_floor == 0:
            self.bankroll += self.active_bet
            self.bet_staked = False
        self._ensure_bankroll()
        self.active_bet = _BET_TIERS[self.bet_idx]
        self.bet_staked = False
        self.traps = self._pf_traps()
        self.picks = []
        self.cur_floor = 0
        self.cur_col = 1
        self.state = "CLIMB"
        self.state_t = 0.0
        self.boom_pos = None
        self.last_payout = 0
        self.last_mult = 1.00
        if not quiet:
            self._set_status(
                f"TOWER #{self.nonce} ARMED ({self.active_bet} CR) · [1/2/3] FLOOR 1",
                "accent",
            )

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.50)
            self.particles.append([
                float(x) + random.uniform(-2.0, 2.0),
                float(y) + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _climb_door(self, col_idx):
        if self.state != "CLIMB":
            return
        self.cur_col = col_idx
        if not self.bet_staked:
            self._ensure_bankroll()
            self.active_bet = min(self.bankroll, _BET_TIERS[self.bet_idx])
            self.bankroll -= self.active_bet
            self.bet_staked = True
            self.score = float(self.bankroll)
            self._flash_delta(f"-{self.active_bet} CR", "warn")

        fl = self.cur_floor
        lay = self._lay
        rr = self._floor_top_r(fl) + lay["floor_h"] // 2
        cc = lay["doors_x0"] + col_idx * (lay["door_w"] + lay["door_gap"]) + lay["door_w"] // 2
        th = self.theme

        if col_idx == self.traps[fl]:
            self.state = "TRAP"
            self.state_t = 0.0
            self.boom_pos = (fl, col_idx)
            self.climbs_total += 1
            self.hitstop_t = 0.055
            self.shake_t = 0.28
            self.shake_mag = 1.4
            self.border_flash = 0.32
            self.border_flash_col = 196
            self._sparks(cc, rr, 20, th["gold"], th["bad"])
            self.sfx.play("crash")
            self._flash_delta(f"-{self.active_bet} CR TRAP", "bad")
            self._set_status(
                f"TRAP @ FLOOR {fl + 1} DOOR [{col_idx + 1}]! LOST {self.active_bet} CR · [Space] NEW TOWER",
                "bad",
            )
            self._log(f"#{self.nonce} TRAP @F{fl + 1} D{col_idx + 1} -{self.active_bet} CR", "bad")
        else:
            self.picks.append(col_idx)
            self.cur_floor += 1
            self.best_floor = max(self.best_floor, self.cur_floor)
            mult = self._mult_for(self.cur_floor)
            payout = int(round(self.active_bet * mult))
            self.border_flash = 0.16
            self.border_flash_col = 82
            self._sparks(cc, rr, 12, th["good"], th["gold"])
            self.sfx.play("coin")
            self._set_status(
                f"FLOOR {self.cur_floor} CLEARED! {mult:.2f}x ({payout} CR) · [c] CASH OUT · [1/2/3] CLIMB",
                "good",
            )
            if self.cur_floor >= MAX_FLOORS:
                self._cash_out(summit=True)

    def _cash_out(self, summit=False):
        if self.state != "CLIMB":
            return
        if self.cur_floor <= 0:
            self._set_status("CLIMB AT LEAST 1 FLOOR BEFORE CASHING OUT", "warn")
            self.sfx.play("select")
            return
        mult = self._mult_for(self.cur_floor)
        payout = int(round(self.active_bet * mult))
        profit = payout - self.active_bet
        self.bankroll += payout
        self.last_payout = payout
        self.last_mult = mult
        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)
        self.climbs_total += 1
        self.climbs_won += 1
        self.state = "WON"
        self.state_t = 0.0
        self.border_flash = 0.34
        self.border_flash_col = 226
        th = self.theme
        lay = self._lay
        self._sparks(lay["doors_x0"] + lay["doors_span"] // 2, self._floor_top_r(min(MAX_FLOORS - 1, self.cur_floor - 1)), 22, th["gold"], th["good"])
        self.sfx.play("win")
        self._flash_delta(f"+{profit} CR NET", "good")
        tag = "SUMMIT CONQUERED!" if summit else f"CASHED AT FLOOR {self.cur_floor}"
        self._set_status(f"{tag} {mult:.2f}x -> +{payout} CR (NET +{profit}) · [Space] NEW TOWER", "gold")
        self._log(f"#{self.nonce} WON F{self.cur_floor} {mult:.2f}x +{profit} CR (BET {self.active_bet})", "good")

    def on_key(self, action):
        self.last_input_t = time.monotonic()
        if action == "help":
            self.show_help = not self.show_help
            self.sfx.play("select")
            return
        if self.show_help:
            if action in ("esc", "space", "enter", "action"):
                self.show_help = False
                self.sfx.play("select")
            return

        self.ever_played = True
        if action == "restart":
            self._new_tower()
            self.sfx.play("select")
            self._log(f"RESTART -> TOWER #{self.nonce}", "muted")
            return

        # Bet adjustment [↑/↓] — works BEFORE climb, and clearly queues NEXT BET mid-climb!
        if action in ("up", "jump"):
            self.bet_idx = min(len(_BET_TIERS) - 1, self.bet_idx + 1)
            nb = _BET_TIERS[self.bet_idx]
            self.sfx.play("select")
            if self.state == "CLIMB" and self.cur_floor == 0:
                if nb <= self.bankroll:
                    self.active_bet = nb
                    self._set_status(f"STAKE SET -> {nb} CR", "accent")
                else:
                    self._set_status(f"BANK {self.bankroll} CR < {nb} CR (WILL FIT ON START)", "warn")
            else:
                self._set_status(f"NEXT TOWER STAKE -> {nb} CR (ACTIVE LOCKED: {self.active_bet})", "accent")
            self._log(f"STAKE -> {nb} CR", "accent")
            return
        if action == "down":
            self.bet_idx = max(0, self.bet_idx - 1)
            nb = _BET_TIERS[self.bet_idx]
            self.sfx.play("select")
            if self.state == "CLIMB" and self.cur_floor == 0:
                self.active_bet = min(self.bankroll, nb)
                self._set_status(f"STAKE SET -> {self.active_bet} CR", "accent")
            else:
                self._set_status(f"NEXT TOWER STAKE -> {nb} CR (ACTIVE LOCKED: {self.active_bet})", "accent")
            self._log(f"STAKE -> {nb} CR", "accent")
            return

        # After TRAP or WON: hold cleanly until [Space]/[Enter] starts a new tower (NO auto-reset click-through!)
        if self.state != "CLIMB":
            if action in ("space", "enter", "action"):
                self._new_tower()
                self.sfx.play("select")
            return

        # Direct 1-tap door entry [1], [2], [3]!!
        if action in ("1", "2", "3"):
            self._climb_door(int(action) - 1)
            return

        # Cursor stepping [←/→] + confirm [Space]/[Enter]/[action]
        if action == "left":
            self.cur_col = (self.cur_col - 1) % 3
            self.sfx.play("select")
            return
        if action == "right":
            self.cur_col = (self.cur_col + 1) % 3
            self.sfx.play("select")
            return
        if action in ("space", "enter", "action"):
            self._climb_door(self.cur_col)
            return

        # [c]/[x] Cash Out
        if action == "slow":
            self._cash_out()
            return

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.particles:
            w, h = self.w, self.h
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1 <= nx < w - 1 and 1 <= ny < h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        if self.state != "CLIMB":
            self.state_t += dt

    def _put_str(self, ch_buf, fg_buf, bg_buf, r, c, txt, fg, bg=None, max_x=None):
        if r < 0 or r >= self.h or not txt:
            return
        lim = self.w if max_x is None else min(self.w, max_x)
        if c >= lim:
            return
        cr = ch_buf[r]
        fr = fg_buf[r]
        br = bg_buf[r]
        i0 = 0
        if c < 0:
            i0 = -c
            c = 0
        n = min(len(txt) - i0, lim - c)
        if n <= 0:
            return
        for k in range(n):
            col = c + k
            cr[col] = txt[i0 + k]
            fr[col] = fg
            if bg is not None:
                br[col] = bg

    def _render_box(self, ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, title, border_fg, title_fg, fill_bg):
        w, h = self.w, self.h
        if bh < 2 or bw < 4:
            return
        r1 = min(h - 2, r0 + bh - 1)
        c1 = min(w - 1, c0 + bw - 1)
        if r1 <= r0 or c1 <= c0:
            return
        for r in range(r0, r1 + 1):
            cr = ch_buf[r]
            fr = fg_buf[r]
            br = bg_buf[r]
            if r == r0:
                cr[c0] = "╭"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = "─"
                    fr[c] = border_fg
                    br[c] = fill_bg
                cr[c1] = "╮"
                fr[c1] = border_fg
                br[c1] = fill_bg
            elif r == r1:
                cr[c0] = "╰"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = "─"
                    fr[c] = border_fg
                    br[c] = fill_bg
                cr[c1] = "╯"
                fr[c1] = border_fg
                br[c1] = fill_bg
            else:
                cr[c0] = "│"
                fr[c0] = border_fg
                br[c0] = fill_bg
                for c in range(c0 + 1, c1):
                    cr[c] = " "
                    fr[c] = None
                    br[c] = fill_bg
                cr[c1] = "│"
                fr[c1] = border_fg
                br[c1] = fill_bg
        if title:
            t_str = f" {title} "[: max(0, (c1 - c0) - 2)]
            cr = ch_buf[r0]
            fr = fg_buf[r0]
            for i, ch in enumerate(t_str):
                cr[c0 + 2 + i] = ch
                fr[c0 + 2 + i] = title_fg

    def _draw_door(self, ch_buf, fg_buf, bg_buf, rr, cc, dw, dh, kind, door_num, pulse):
        th = self.theme
        bg0 = th["bg"]
        panel = th["panel"]
        border = th["border"]
        good = th["good"]
        bad = th["bad"]
        gold = th["gold"]
        accent = th["accent"]
        accent2 = th["accent2"]
        text = th["text"]
        muted = th["muted"]

        if kind == "PICKED":
            fg_b, fg_c, bg_c, dbl = good, _lerp_rgb(good, text, 0.35), _lerp_rgb(bg0, good, 0.18), False
            lbl = "◆ SAFE ◆" if dw >= 12 else "◆"
        elif kind == "BOOM":
            fg_b, fg_c, bg_c, dbl = _lerp_rgb(bad, gold, 0.35 * pulse), gold, _lerp_rgb(bg0, bad, 0.36), True
            lbl = "✕ BOOM! ✕" if dw >= 13 else "✕!"
        elif kind == "TRAP_REV":
            fg_b, fg_c, bg_c, dbl = _lerp_rgb(border, bad, 0.72), bad, _lerp_rgb(bg0, bad, 0.18), False
            lbl = "✕ TRAP ✕" if dw >= 12 else "✕"
        elif kind == "SAFE_OLD":
            fg_b, fg_c, bg_c, dbl = _lerp_rgb(bg0, border, 0.65), muted, _lerp_rgb(bg0, panel, 0.55), False
            lbl = "· OPEN ·" if dw >= 12 else "·"
        elif kind == "SEL":
            sel_c = _lerp_rgb(accent2, gold, pulse)
            fg_b, fg_c, bg_c, dbl = sel_c, text, _lerp_rgb(panel, accent, 0.24), True
            lbl = f"▸ [{door_num}] ENTER ◂" if dw >= 15 else (f"▸[{door_num}]▲◂" if dw >= 9 else "▸▲◂")
        elif kind == "ACTIVE":
            fg_b, fg_c, bg_c, dbl = _lerp_rgb(border, accent, 0.55), text, _lerp_rgb(panel, accent, 0.08), False
            lbl = f"[{door_num}]  ◇  DOOR" if dw >= 15 else (f"[{door_num}] ?" if dw >= 8 else "?")
        else:
            # Future locked floor door
            fg_b, fg_c, bg_c, dbl = _lerp_rgb(bg0, border, 0.72), muted, _lerp_rgb(bg0, panel, 0.65), False
            lbl = "░  ▪  ░" if dw >= 11 else "▪"

        # 1-row compact door (80x20)
        if dh <= 1:
            if kind == "SEL":
                tok = f"▸{lbl[:dw - 2].center(dw - 2)}◂"
            elif kind in ("PICKED", "BOOM", "TRAP_REV", "ACTIVE"):
                tok = f"[{lbl[:dw - 2].center(dw - 2)}]"
            else:
                tok = f" {lbl[:dw - 2].center(dw - 2)} "
            self._put_str(ch_buf, fg_buf, bg_buf, rr, cc, tok[:dw], fg_c, bg_c)
            return

        # 2-row compact framed door
        if dh == 2:
            tl, tr, hz, vt = ("╔", "╗", "═", "║") if dbl else ("╭", "╮", "─", "│")
            in_w = dw - 2
            top_s = tl + (hz * in_w) + tr
            if dw >= 9:
                tag = f" [{door_num}] "
                p0 = max(1, (dw - len(tag)) // 2)
                top_s = top_s[:p0] + tag + top_s[p0 + len(tag):]
            mid_s = vt + lbl[:in_w].center(in_w) + vt
            self._put_str(ch_buf, fg_buf, bg_buf, rr, cc, top_s[:dw], fg_b, bg_c)
            self._put_str(ch_buf, fg_buf, bg_buf, rr + 1, cc, mid_s[:dw], fg_c, bg_c)
            return

        # 3-row (or 4-row with gap) Sculpted Obsidian Architectural Portal!
        box_h = 3
        tl, tr, bl, br_c, hz, vt = ("╔", "╗", "╚", "╝", "═", "║") if dbl else ("╭", "╮", "╰", "╯", "─", "│")
        in_w = dw - 2
        top_s = tl + (hz * in_w) + tr
        bot_s = bl + (hz * in_w) + br_c
        mid_s = vt + lbl[:in_w].center(in_w) + vt

        self._put_str(ch_buf, fg_buf, bg_buf, rr, cc, top_s, fg_b, bg_c)
        self._put_str(ch_buf, fg_buf, bg_buf, rr + 1, cc, mid_s, fg_c, bg_c)
        # Re-color vertical borders on mid row
        if 0 <= rr + 1 < self.h:
            if 0 <= cc < self.w:
                fg_buf[rr + 1][cc] = fg_b
            if 0 <= cc + dw - 1 < self.w:
                fg_buf[rr + 1][cc + dw - 1] = fg_b
        self._put_str(ch_buf, fg_buf, bg_buf, rr + box_h - 1, cc, bot_s, fg_b, bg_c)

        # Stamp gilded door number lintel plate on top cornice!
        if dw >= 10:
            tag = f" DOOR {door_num} " if dw >= 16 else f" [{door_num}] "
            tx = cc + max(1, (dw - len(tag)) // 2)
            tcol = gold if kind == "SEL" else (good if kind == "PICKED" else (bad if kind in ("BOOM", "TRAP_REV") else muted))
            self._put_str(ch_buf, fg_buf, bg_buf, rr, tx, tag, tcol, bg_c)

    def _draw_help_overlay(self, ch_buf, fg_buf, bg_buf):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("TOWER CLIMB — OBSIDIAN SKYSCRAPER ASCENT", th["gold"]),
            ("", th["text"]),
            ("GOAL: Ascend 10 architectural floors. Each floor has 3 doors:", th["text"]),
            ("2 SAFE vaults (◆) and 1 hidden TRAP (✕) — 66.7% safe per floor!", th["text"]),
            ("Each cleared floor multiplies stake by (3/2)^k × 0.99 up to 57.08x!", th["gold"]),
            ("", th["text"]),
            ("SYMBOLS:", th["accent"]),
            ("  ╔═ DOOR ═╗  Selected door on active floor", th["gold"]),
            ("  ◆ SAFE ◆    Cleared vault door on passed floor", th["good"]),
            ("  ✕ TRAP ✕    Revealed Provably Fair trap door", th["bad"]),
            ("  ▶══╣        Multiplier Elevator cab on left rail", th["accent"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [1] / [2] / [3]  Instant 1-tap enter Door 1, 2, or 3!", th["gold"]),
            ("  [← / →]          Move selector left/right", th["text"]),
            ("  [Space / Enter]  Enter selected door  /  Start new tower", th["text"]),
            ("  [c / x]          Cash Out winnings (requires >=1 floor)", th["good"]),
            ("  [↑ / ↓]          Adjust stake (50 / 100 / 250 / 500 / 1000)", th["accent2"]),
            ("  [r] New tower    [t] Theme    [?] Close Manual", th["muted"]),
            ("", th["text"]),
            ("PROVABLY FAIR: Rejection-sampled HMAC-SHA256 (zero modulo bias).", th["muted"]),
        ]
        bw = min(w - 4, 68)
        bh = min(h - 2, len(lines) + 2)
        r0 = max(1, (h - bh) // 2)
        c0 = max(2, (w - bw) // 2)
        modal_bg = _lerp_rgb(th["bg"], th["panel"], 0.92)
        self._render_box(ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, "SKYSCRAPER CLIMB MANUAL [?]", th["accent"], th["gold"], modal_bg)
        for i, (txt, col) in enumerate(lines[: bh - 2]):
            self._put_str(ch_buf, fg_buf, bg_buf, r0 + 1 + i, c0 + 2, txt, col, modal_bg, max_x=c0 + bw - 2)

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0.0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0.0 else 0

        pulse = 0.5 + 0.5 * math.sin(self.t * 7.5)
        reveal_traps = self.state != "CLIMB"
        rail_w = lay["rail_w"]
        tower_x0 = lay["tower_x0"]
        tower_w = lay["tower_w"]
        fl_h = lay["floor_h"]
        dw = lay["door_w"]
        dg = lay["door_gap"]
        dx0 = lay["doors_x0"]
        dspan = lay["doors_span"]

        # 1) SUMMIT BEACON CROWN above Floor 10!
        crown_r = lay["top_fl_r"] - 1
        t_mid = dx0 + dspan // 2
        if crown_r >= 1:
            beacon_c = _lerp_rgb(th["accent"], th["gold"], pulse)
            summit_s = f"▲ SUMMIT {self._mult_for(MAX_FLOORS):.2f}x ▲"
            self._put_str(ch_buf, fg_buf, bg_buf, crown_r, t_mid - len(summit_s) // 2, summit_s, beacon_c, max_x=tower_x0 + tower_w)
            if crown_r - 1 >= 1:
                spire = "╱─────✦─────╲" if dspan >= 24 else "╱──✦──╲"
                self._put_str(ch_buf, fg_buf, bg_buf, crown_r - 1, t_mid - len(spire) // 2, spire, th["accent2"], max_x=tower_x0 + tower_w)
            if crown_r - 2 >= 1:
                rays = "╲  │  ╱" if pulse > 0.5 else " · │ · "
                self._put_str(ch_buf, fg_buf, bg_buf, crown_r - 2, t_mid - len(rays) // 2, rays, th["gold"], max_x=tower_x0 + tower_w)

        # 2) Background particles (drawn BEFORE active doors so cursor/doors are NEVER erased!)
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            ri = int(round(py))
            ci = int(round(px))
            if 1 <= ri < h - 1 and tower_x0 <= ci < tower_x0 + tower_w:
                ch_buf[ri][ci] = pch
                fg_buf[ri][ci] = _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # 3) ALL 10 SKYSCRAPER FLOORS + ALIGNED MULTIPLIER ELEVATOR RAIL!
        active_band_bg = _lerp_rgb(th["bg"], th["accent"], 0.12)
        cleared_band_bg = _lerp_rgb(th["bg"], th["good"], 0.06)
        fl_left = max(tower_x0 + 1, dx0 - 2)
        fl_right = min(tower_x0 + tower_w - 2, dx0 + dspan + 1)

        for fl in range(MAX_FLOORS):
            f_top = self._floor_top_r(fl)
            f_mid = f_top + (1 if fl_h >= 3 else 0)
            if f_top < 1 or f_top >= h - 1:
                continue

            fm = self._mult_for(fl + 1)
            fpay = int(round(self.active_bet * fm))
            is_active = (fl == self.cur_floor and self.state == "CLIMB")
            is_cleared = fl < self.cur_floor

            # Full-width floor highlight band on active or cleared floor!
            if is_active or is_cleared:
                band_bg = active_band_bg if is_active else cleared_band_bg
                for dr in range(min(fl_h, 3)):
                    rr = f_top + dr
                    if 1 <= rr < h - 1:
                        br = bg_buf[rr]
                        for c in range(fl_left + 1, fl_right):
                            br[c] = band_bg

            # Left Zone: MULTIPLIER ELEVATOR RAIL entry aligned EXACTLY with this floor!
            if 1 <= f_mid < h - 1:
                if is_active:
                    el_fg = th["gold"]
                    el_bg = _lerp_rgb(th["panel"], th["gold"], 0.22)
                    cab = "▶"
                elif is_cleared:
                    el_fg = th["good"]
                    el_bg = _lerp_rgb(th["bg"], th["good"], 0.14)
                    cab = "◆"
                else:
                    el_fg = th["muted"]
                    el_bg = None
                    cab = "·"

                if rail_w >= 27:
                    odds_pct = ((2.0 / 3.0) ** (fl + 1)) * 100.0
                    el_txt = f"{cab}F{fl + 1:<2d} {fm:5.2f}x {fpay:5d}CR {odds_pct:3.0f}%"
                elif rail_w >= 22:
                    odds_pct = ((2.0 / 3.0) ** (fl + 1)) * 100.0
                    el_txt = f"{cab}F{fl + 1:<2d} {fm:5.2f}x {fpay:5d} {odds_pct:2.0f}%"
                elif rail_w >= 17:
                    el_txt = f"{cab}F{fl + 1:<2d} {fm:5.2f}x {fpay:5d}"
                else:
                    el_txt = f"{cab}F{fl + 1:<2d} {fm:5.2f}x"
                self._put_str(ch_buf, fg_buf, bg_buf, f_mid, 1, el_txt[: rail_w - 1], el_fg, el_bg, max_x=rail_w)

                # Highlight rail connector arrow into active floor!
                if is_active and rail_w < tower_x0:
                    ch_buf[f_mid][rail_w] = "╠"
                    fg_buf[f_mid][rail_w] = th["gold"]

            # Render the 3 sculpted obsidian doors on this floor
            for col in range(3):
                cc = dx0 + col * (dw + dg) + (sh_x if self.boom_pos == (fl, col) else 0)
                rr = f_top + (sh_y if self.boom_pos == (fl, col) else 0)
                is_trap = (col == self.traps[fl])
                is_boom = (self.boom_pos == (fl, col))

                if is_cleared:
                    if col == self.picks[fl]:
                        kind = "PICKED"
                    elif is_trap:
                        kind = "TRAP_REV"
                    else:
                        kind = "SAFE_OLD"
                elif is_boom:
                    kind = "BOOM"
                elif reveal_traps and is_trap:
                    kind = "TRAP_REV"
                elif is_active and col == self.cur_col:
                    kind = "SEL"
                elif is_active:
                    kind = "ACTIVE"
                else:
                    kind = "LOCKED"

                self._draw_door(ch_buf, fg_buf, bg_buf, rr, cc, dw, fl_h, kind, col + 1, pulse)

        # === RIGHT ASCENT TELEMETRY & LOG WING ===
        hx0 = lay["hud_x0"]
        hw = lay["hud_w"]
        hud_bg = _lerp_rgb(th["bg"], th["panel"], 0.72)
        cur_m = self._mult_for(self.cur_floor)
        nxt_m = self._mult_for(min(MAX_FLOORS, self.cur_floor + 1))
        payout = int(round(self.active_bet * cur_m)) if self.cur_floor > 0 else 0
        next_bet = _BET_TIERS[self.bet_idx]

        if h >= 22:
            cur_y = 1
            # 1) ASCENT COMMAND BOX
            b1_h = 9 if h >= 30 else 8
            self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b1_h, hw, "ASCENT COMMAND", th["border"], th["accent"], hud_bg)
            ix, imax = hx0 + 2, hx0 + hw - 2

            bk_s = f"BANK  {self.bankroll:6d} CR"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, bk_s, th["gold"], hud_bg, max_x=imax)
            if self.delta_t > 0.0 and self.delta_txt:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, self.delta_txt, th.get(self.delta_kind, th["good"]), hud_bg, max_x=imax)
            else:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bk_s) + 2, f"PEAK {self.best}", th["muted"], hud_bg, max_x=imax)

            self._put_str(
                ch_buf, fg_buf, bg_buf, cur_y + 2, ix,
                f"FLOOR {self.cur_floor:2d}/{MAX_FLOORS}  │  MULT {cur_m:5.2f}x -> {nxt_m:5.2f}x",
                th["text"], hud_bg, max_x=imax,
            )
            bet_note = f"ACTIVE {self.active_bet:4d} CR │ NEXT {next_bet:4d} CR [↑↓]"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, ix, bet_note, th["accent2"], hud_bg, max_x=imax)

            if self.cur_floor > 0 and self.state == "CLIMB":
                act_txt = f" ★ [c] CASH OUT {payout} CR (+{payout - self.active_bet}) "
                ac, ab = th["good"], _lerp_rgb(hud_bg, th["good"], 0.24)
            elif self.state == "WON":
                act_txt = f" ★ WON {self.last_payout} CR ({self.last_mult:.2f}x) · [Space] NEW "
                ac, ab = th["gold"], _lerp_rgb(hud_bg, th["gold"], 0.22)
            elif self.state == "TRAP":
                act_txt = f" ✕ TRAP SPRUNG -{self.active_bet} CR · [Space] NEW TOWER "
                ac, ab = th["bad"], _lerp_rgb(hud_bg, th["bad"], 0.24)
            else:
                act_txt = " ▶ PRESS [1] [2] OR [3] TO ENTER FLOOR 1 "
                ac, ab = th["accent"], _lerp_rgb(hud_bg, th["accent"], 0.18)
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 4, ix, act_txt, ac, ab, max_x=imax)

            st_col = th.get(self.status_kind, th["accent"])
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 5, ix, self.status_msg, st_col, hud_bg, max_x=imax)
            if b1_h >= 9:
                wr = (self.climbs_won / float(self.climbs_total) * 100.0) if self.climbs_total > 0 else 0.0
                self._put_str(
                    ch_buf, fg_buf, bg_buf, cur_y + 7, ix,
                    f"RUNS {self.climbs_total} · WON {self.climbs_won} ({wr:4.1f}%) · HIGHEST F{self.best_floor}",
                    th["muted"], hud_bg, max_x=imax,
                )
            cur_y += b1_h

            # 2) PROBABILITY & PROVABLY FAIR BOX
            b2_h = 6 if h >= 28 else 5
            if cur_y + b2_h < h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, b2_h, hw, "ODDS & PROVABLY FAIR", th["border"], th["warn"], hud_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, "PER FLOOR: 66.7% SAFE (2) │ 33.3% TRAP (1)", th["good"], hud_bg, max_x=imax)
                bar_len = max(12, imax - ix - 1)
                sn = (bar_len * 2) // 3
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, "█" * sn, th["good"], hud_bg, max_x=imax)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix + sn, "▓" * (bar_len - sn), th["bad"], hud_bg, max_x=imax)
                sum_pay = int(round(self.active_bet * self._mult_for(MAX_FLOORS)))
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, ix, f"FORMULA (3/2)^k × 0.99 │ SUMMIT {sum_pay} CR", th["gold"], hud_bg, max_x=imax)
                if b2_h >= 6:
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 4, ix, f"PF SHA-256 {self.commit_short}.. · TOWER #{self.nonce}", th["muted"], hud_bg, max_x=imax)
                cur_y += b2_h

            # 3) PERSISTENT ASCENT EVENT LOG
            log_h = (h - 1) - cur_y
            if log_h >= 4:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, log_h, hw, "ASCENT EVENT LOG", th["border"], th["gold"], hud_bg)
                for li, (ltxt, lkind) in enumerate(self.log_lines[: log_h - 2]):
                    lcol = th.get(lkind, th["text"])
                    if li >= 3:
                        lcol = _lerp_rgb(lcol, th["muted"], 0.35)
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1 + li, ix, f"▸ {ltxt}", lcol, hud_bg, max_x=imax)
        else:
            # Compact HUD for 80x20
            ix, imax = hx0 + 1, w - 1
            act_s = (
                f"[c] CASH {payout} CR" if (self.state == "CLIMB" and self.cur_floor > 0)
                else ("TRAP! [Space] NEW" if self.state == "TRAP"
                      else ("WON! [Space] NEW" if self.state == "WON" else "[1/2/3] ENTER F1"))
            )
            compact = [
                (f"BANK {self.bankroll} CR", th["gold"]),
                (f"FLOOR {self.cur_floor}/{MAX_FLOORS} · {cur_m:.2f}x", th["accent"]),
                (f"NEXT  {nxt_m:.2f}x (2/3 SAFE)", th["good"]),
                (f"BET {self.active_bet} · NXT {next_bet}", th["accent2"]),
                (act_s, th["gold"] if self.cur_floor > 0 or self.state == "WON" else (th["bad"] if self.state == "TRAP" else th["accent"])),
                (f"PF {self.commit_short[:8]} #{self.nonce}", th["muted"]),
                ("─" * max(8, imax - ix), th["border"]),
            ]
            for ltxt, lkind in self.log_lines[:10]:
                compact.append((f"▸ {ltxt}", th.get(lkind, th["text"])))
            for li, (txt, col) in enumerate(compact):
                if 1 + li < h - 1:
                    self._put_str(ch_buf, fg_buf, bg_buf, 1 + li, ix, txt, col, hud_bg, max_x=imax)

        # === TOP HUD BAR (Row 0) ===
        left_h = f" ▲ OBSIDIAN SKYSCRAPER ASCENT │ FLOOR {self.cur_floor}/{MAX_FLOORS} │ PF #{self.nonce}"
        delta_s = f" ({self.delta_txt})" if (self.delta_t > 0.0 and self.delta_txt) else ""
        right_h = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} │ [?] HELP "
        rhx = max(2, w - len(right_h))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, 0, left_h, th["accent"], th["panel"], max_x=max(2, rhx - 1))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, rhx, right_h, th["gold"], th["panel"], max_x=w)

        # === BOTTOM ALTITUDE PROGRESS RAIL (Row h-1, strictly INSIDE h!) ===
        bot_r = h - 1
        lbl_l = f" ALTITUDE F{self.cur_floor:02d}/{MAX_FLOORS} ({cur_m:.2f}x) "
        lbl_r = " [1/2/3]Door [c]CashOut [↑↓]Bet [r]New [?]Help "
        bx0 = len(lbl_l)
        bx1 = max(bx0 + 6, w - len(lbl_r))
        span = max(0, bx1 - bx0)
        fill = int(round((self.cur_floor / float(MAX_FLOORS)) * span))
        self._put_str(ch_buf, fg_buf, bg_buf, bot_r, 0, lbl_l, th["gold"] if self.cur_floor > 0 else th["accent"], th["bg2"], max_x=w)
        if span > 0:
            rail_c = th["gold"] if self.cur_floor >= 5 else th["good"]
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bx0, "━" * fill, rail_c, th["bg2"], max_x=bx1)
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bx0 + fill, "─" * (span - fill), th["border"], th["bg2"], max_x=bx1)
        if bx1 < w:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bx1, lbl_r, th["muted"], th["bg2"], max_x=w)

        if self.show_help:
            self._draw_help_overlay(ch_buf, fg_buf, bg_buf)

        return self._encode_rle(ch_buf, fg_buf, bg_buf, use_color)

    def _encode_rle(self, ch_buf, fg_buf, bg_buf, use_color):
        if not use_color:
            return ["".join(row) for row in ch_buf]
        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()
        w = self.w
        rows = []
        for r in range(self.h):
            cr = ch_buf[r]
            fr = fg_buf[r]
            br = bg_buf[r]
            out = []
            append = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = fr[c]
                bg = br[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg or bg != cur_bg:
                        if c > run_start:
                            append("".join(cr[run_start:c]))
                        run_start = c
                        key = (fg, bg)
                        seq = cache.get(key)
                        if seq is None:
                            if fg is None:
                                seq = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            else:
                                seq = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                            cache[key] = seq
                        append(seq)
                        cur_fg = fg
                        cur_bg = bg
            if run_start < w:
                append("".join(cr[run_start:w]))
            append("\x1b[0m")
            rows.append("".join(out))
        return rows
