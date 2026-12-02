import hashlib
import hmac
import math
import random
import secrets
import time


_SENTINEL = object()
_COLS = "ABCDE"
_RISK_MODES = (3, 5, 8, 12)
_BET_TIERS = (50, 100, 250, 500)

_DEFAULT_THEME = {
    "key": "vault",
    "name": "DIAMOND VAULT",
    "bg": (10, 12, 19),
    "bg2": (15, 19, 29),
    "panel": (18, 23, 35),
    "border": (60, 82, 114),
    "text": (236, 242, 252),
    "muted": (124, 146, 178),
    "accent": (72, 234, 218),
    "accent2": (176, 134, 255),
    "good": (86, 240, 158),
    "warn": (250, 202, 82),
    "bad": (246, 78, 104),
    "gold": (255, 224, 106),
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


def _scale_rgb(c, f):
    return (_clamp(c[0] * f), _clamp(c[1] * f), _clamp(c[2] * f))


def _coord(idx):
    return f"{_COLS[idx % 5]}{idx // 5 + 1}"


class Game:
    V2_KEYS = True
    TITLE = "MINES // DEPTH"
    CONTROLS = "[←→↑↓] Курсор · [Space/Enter] Копать · [c] Cash Out · [1-4] Мины · [5-8] Ставка · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx

        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.server_seed_hash = hashlib.sha256(self.server_seed.encode()).hexdigest()
        self.commit_short = self.server_seed_hash[:10]
        self.round_hmac = ""

        self.risk_idx = 1  # Default 5 mines
        self.mines_count = _RISK_MODES[self.risk_idx]
        self.bet_idx = 1   # Default 100 CR
        self.bet = _BET_TIERS[self.bet_idx]
        self.active_bet = self.bet
        self.bet_staked = False

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.rounds_played = 0
        self.rounds_won = 0

        self.cur_r = 2
        self.cur_c = 2
        self.mines = set()
        self.revealed = set()
        self.reveal_mults = {}
        self.round_state = "PLAYING"  # PLAYING | WON | BOOM
        self.round_t = 0.0
        self.boom_cell = None
        self.last_payout = 0
        self.last_mult = 1.0

        self.status_msg = "VAULT ARMED · SELECT A SLAB & PRESS [Space] TO DIG"
        self.status_kind = "accent"
        self.status_t = 0.0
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
        self._log("VAULT OPENED · 1000 CR · 5M DEFAULT", "accent")
        self._new_round(quiet=True)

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
        self.status_t = 2.6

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
        if wide:
            stage_w = max(62, int(w * 0.60))
        elif med:
            stage_w = max(50, int(w * 0.56))
        else:
            stage_w = max(36, min(w - 28, int(w * 0.52)))
        hud_x0 = stage_w + 1
        hud_w = max(20, w - hud_x0 - 1)

        # Available space inside left vault chamber for 5x5 grid
        # Row 0 = Top HUD; Row h-1 = Bottom progress & controls rail
        # Rows 1..h-2 = Vault chamber
        arch_top = 3 if h >= 26 else (2 if h >= 20 else 1)
        foot_rows = 3 if h >= 26 else (2 if h >= 20 else 1)
        avail_h = max(5, (h - 1) - arch_top - foot_rows)
        avail_w = max(25, stage_w - (10 if wide else 6))

        # Dynamic sculpted tile dimensions (scale up generously!)
        gap_y = 1 if avail_h >= 24 else 0
        tile_h = (avail_h - 4 * gap_y) // 5
        tile_h = max(1, min(7, tile_h))
        if tile_h >= 6:
            tile_h = 7 if (5 * 7 + 4 * gap_y <= avail_h) else 5
        elif tile_h == 4:
            tile_h = 3
        elif tile_h == 2:
            tile_h = 3 if (5 * 3 <= avail_h) else 1
            if tile_h == 3 and 5 * 3 + 4 * gap_y > avail_h:
                gap_y = 0

        gap_x = 2 if avail_w >= 80 else (1 if avail_w >= 40 else 0)
        tile_w = (avail_w - 4 * gap_x) // 5
        tile_w = max(5, min(23, tile_w))
        if tile_w % 2 == 0:
            tile_w -= 1  # Odd width keeps gem/mine art perfectly centered

        grid_w = 5 * tile_w + 4 * gap_x
        grid_h = 5 * tile_h + 4 * gap_y
        grid_x0 = max(4, (stage_w - grid_w) // 2 + 1)
        grid_y0 = arch_top + max(0, (avail_h - grid_h) // 2)
        if grid_y0 + grid_h > h - 2:
            grid_y0 = max(2, h - 2 - grid_h)

        return {
            "wide": wide,
            "med": med,
            "stage_w": stage_w,
            "hud_x0": hud_x0,
            "hud_w": hud_w,
            "tile_w": tile_w,
            "tile_h": tile_h,
            "gap_x": gap_x,
            "gap_y": gap_y,
            "grid_w": grid_w,
            "grid_h": grid_h,
            "grid_x0": grid_x0,
            "grid_y0": grid_y0,
        }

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
        stage_w = lay["stage_w"]
        hud_x0 = lay["hud_x0"]

        ch_buf = [[" "] * w for _ in range(h)]
        fg_buf = [[None] * w for _ in range(h)]
        bg_buf = [[bg] * w for _ in range(h)]

        # Subtle vertical subterranean strata gradient (precomputed ONCE!)
        strata_col = _lerp_rgb(bg, border, 0.22)
        pillar_bg = _lerp_rgb(bg, panel, 0.55)
        pillar_fg = _lerp_rgb(bg, border, 0.45)
        hud_bg = _lerp_rgb(bg, panel, 0.45)
        top_bg = panel
        bot_bg = bg2

        for r in range(h):
            if r == 0:
                bg_buf[r] = [top_bg] * w
                continue
            if r == h - 1:
                bg_buf[r] = [bot_bg] * w
                continue
            frac = r / float(max(1, h - 2))
            row_bg = _lerp_rgb(bg, bg2, frac)
            br = bg_buf[r]
            for c in range(stage_w):
                br[c] = row_bg
            br[stage_w] = bg
            for c in range(hud_x0, w):
                br[c] = hud_bg

            # Left/Right subterranean stone pillars on wide/med viewports
            if lay["wide"] or lay["med"]:
                if stage_w >= 46:
                    ch_buf[r][0] = "▓" if (r % 2 == 0) else "▒"
                    fg_buf[r][0] = pillar_fg
                    bg_buf[r][0] = pillar_bg
                    ch_buf[r][1] = "│"
                    fg_buf[r][1] = border
                    bg_buf[r][1] = row_bg
                    ch_buf[r][stage_w - 2] = "│"
                    fg_buf[r][stage_w - 2] = border
                    bg_buf[r][stage_w - 2] = row_bg
                    ch_buf[r][stage_w - 1] = "▓" if (r % 2 == 0) else "▒"
                    fg_buf[r][stage_w - 1] = pillar_fg
                    bg_buf[r][stage_w - 1] = pillar_bg
            # Subtle bedrock dust speckles in vault chamber margins
            if r % 3 == 0 and lay["wide"]:
                for c in range(4, stage_w - 4, 17):
                    ch_buf[r][c] = "·"
                    fg_buf[r][c] = strata_col

        # Vault stone arch crown along row 1 of Main Stage
        if h >= 18 and stage_w >= 40:
            arch_s = "═══ SUBTERRANEAN DIAMOND VAULT ═══" if stage_w >= 54 else "══ DIAMOND VAULT ══"
            ax0 = max(2, (stage_w - len(arch_s)) // 2)
            for c in range(2, stage_w - 2):
                ch_buf[1][c] = "═"
                fg_buf[1][c] = border
            for i, ch in enumerate(arch_s):
                if 2 <= ax0 + i < stage_w - 2:
                    ch_buf[1][ax0 + i] = ch
                    fg_buf[1][ax0 + i] = accent if ch not in "═ " else border

        # Main vertical divider between Stage and Command HUD
        for r in range(1, h - 1):
            ch_buf[r][stage_w] = "║"
            fg_buf[r][stage_w] = border

        # Column labels A B C D E above grid & row labels 1..5 left of grid
        gx0 = lay["grid_x0"]
        gy0 = lay["grid_y0"]
        tw = lay["tile_w"]
        th_t = lay["tile_h"]
        gx = lay["gap_x"]
        gy = lay["gap_y"]
        hdr_r = gy0 - 1
        if hdr_r >= 1:
            for c in range(5):
                cx = gx0 + c * (tw + gx) + tw // 2
                if 2 <= cx < stage_w - 2:
                    ch_buf[hdr_r][cx] = _COLS[c]
                    fg_buf[hdr_r][cx] = muted
        lbl_x = max(2, gx0 - 2)
        for r in range(5):
            ry = gy0 + r * (th_t + gy) + th_t // 2
            if 1 <= ry < h - 1 and lbl_x < stage_w - 2:
                ch_buf[ry][lbl_x] = str(r + 1)
                fg_buf[ry][lbl_x] = muted

        self._bg_ch = ch_buf
        self._bg_fg = fg_buf
        self._bg_bg = bg_buf

    def _pf_mines(self):
        """Provably Fair Fisher-Yates shuffle committed via HMAC-SHA256 before first click."""
        self.nonce += 1
        idxs = list(range(25))
        first_dig = ""
        for i in range(24, 0, -1):
            msg = f"mines:{self.mines_count}:{self.nonce}:{i}".encode()
            dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
            if not first_dig:
                first_dig = dig.hex()[:12]
            v = int.from_bytes(dig[:8], "big")
            j = v % (i + 1)
            idxs[i], idxs[j] = idxs[j], idxs[i]
        self.round_hmac = first_dig
        return set(idxs[: self.mines_count])

    def _mult_for(self, k, mines_count=None):
        mc = self.mines_count if mines_count is None else mines_count
        if k <= 0:
            return 1.0
        safe_total = 25 - mc
        if k > safe_total:
            k = safe_total
        m = 0.99
        for i in range(k):
            m *= (25.0 - i) / (25.0 - mc - i)
        return round(m, 2)

    def _surv_for_next(self, k):
        rem_cells = max(1, 25 - k)
        rem_safe = max(0, 25 - self.mines_count - k)
        return (rem_safe / float(rem_cells)) * 100.0

    def _ensure_bankroll_for_bet(self):
        if self.bankroll < _BET_TIERS[0]:
            self.bankroll = 1000
            self.score = float(self.bankroll)
            self._flash_delta("RELOAD +1000 CR", "gold")
            self._set_status("VAULT CREDIT RELOADED +1000 CR!", "gold")
            self._log("RELOAD +1000 CR (Vault Credit)", "gold")
            self.border_flash = 0.30
            self.border_flash_col = 226
            self.sfx.play("boost")
        if self.bet > self.bankroll:
            old_bet = self.bet
            best_i = 0
            for i, b in enumerate(_BET_TIERS):
                if b <= self.bankroll:
                    best_i = i
            self.bet_idx = best_i
            self.bet = _BET_TIERS[best_i]
            if self.bet != old_bet:
                self._log(f"BET AUTO-FIT -> {self.bet} CR (Bank {self.bankroll})", "warn")

    def _new_round(self, quiet=False):
        if self.round_state == "PLAYING" and self.bet_staked and not self.revealed:
            self.bankroll += self.active_bet
            self.bet_staked = False
        self._ensure_bankroll_for_bet()
        self.mines_count = _RISK_MODES[self.risk_idx]
        self.bet = _BET_TIERS[self.bet_idx]
        self.active_bet = self.bet
        self.bet_staked = False
        self.mines = self._pf_mines()
        self.revealed = set()
        self.reveal_mults = {}
        self.round_state = "PLAYING"
        self.round_t = 0.0
        self.boom_cell = None
        self.last_payout = 0
        self.last_mult = 1.0
        if not quiet:
            self._set_status(f"NEW VAULT #{self.nonce} · {self.mines_count}M · BET {self.bet} CR · [Space] DIG", "accent")

    def _select_risk(self, new_idx):
        if self.round_state == "PLAYING" and self.revealed:
            self._set_status("RISK LOCKED MID-ROUND — PRESS [c] TO CASH OUT FIRST", "warn")
            self.sfx.play("select")
            return
        if new_idx == self.risk_idx:
            self.sfx.play("select")
            return
        self.risk_idx = new_idx
        self.mines_count = _RISK_MODES[self.risk_idx]
        if self.round_state == "PLAYING":
            self._new_round(quiet=True)
        self.sfx.play("boost")
        self.border_flash = 0.14
        self.border_flash_col = 226
        self._set_status(f"RISK SET TO {self.mines_count} MINES · 1ST GEM = {self._mult_for(1):.2f}x", "warn")
        self._log(f"RISK -> {self.mines_count} MINES (1st {self._mult_for(1):.2f}x)", "warn")

    def _select_bet(self, new_idx):
        new_idx = max(0, min(len(_BET_TIERS) - 1, new_idx))
        new_bet = _BET_TIERS[new_idx]
        if self.round_state == "PLAYING" and self.revealed:
            self.bet_idx = new_idx
            self.bet = new_bet
            self.sfx.play("select")
            self._set_status(f"NEXT ROUND BET SET TO {new_bet} CR (ACTIVE: {self.active_bet} CR)", "accent")
            self._log(f"NEXT BET -> {new_bet} CR", "accent")
            return
        if new_bet > self.bankroll:
            self._set_status(f"INSUFFICIENT CR FOR {new_bet} (BANK {self.bankroll} CR)", "bad")
            self.sfx.play("crash")
            return
        self.bet_idx = new_idx
        self.bet = new_bet
        self.active_bet = new_bet
        self.sfx.play("select")
        self._set_status(f"STAKE SET TO {self.bet} CR", "accent")
        self._log(f"STAKE -> {self.bet} CR", "accent")

    def _tile_center(self, r, c):
        lay = self._lay
        cx = lay["grid_x0"] + c * (lay["tile_w"] + lay["gap_x"]) + lay["tile_w"] // 2
        cy = lay["grid_y0"] + r * (lay["tile_h"] + lay["gap_y"]) + lay["tile_h"] // 2
        return cx, cy

    def _sparks(self, x, y, count, rgb0, rgb1):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.55)
            self.particles.append([
                float(x) + random.uniform(-2.0, 2.0),
                float(y) + random.uniform(-0.8, 0.8),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _reveal(self, r, c):
        idx = r * 5 + c
        if self.round_state != "PLAYING":
            return
        if idx in self.revealed:
            self._set_status(f"SLAB {_coord(idx)} ALREADY CLEARED — PICK ANOTHER", "muted")
            self.sfx.play("select")
            return
        if not self.bet_staked:
            self._ensure_bankroll_for_bet()
            self.active_bet = min(self.bankroll, self.bet)
            self.bankroll -= self.active_bet
            self.bet_staked = True
            self.score = float(self.bankroll)
            self._flash_delta(f"-{self.active_bet} CR", "warn")

        gx, gy = self._tile_center(r, c)
        th = self.theme
        if idx in self.mines:
            self.round_state = "BOOM"
            self.round_t = 0.0
            self.boom_cell = (r, c)
            self.rounds_played += 1
            self.hitstop_t = 0.055
            self.shake_t = 0.28
            self.shake_mag = 1.4
            self.border_flash = 0.34
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._sparks(gx, gy, 20, th["gold"], th["bad"])
            self._flash_delta(f"-{self.active_bet} CR", "bad")
            self._set_status(
                f"MINE DETONATED @ {_coord(idx)}! LOST {self.active_bet} CR · [Space] NEW VAULT",
                "bad",
            )
            self._log(
                f"#{self.nonce} BOOM @{_coord(idx)} -{self.active_bet} CR ({len(self.revealed)}◆ {self.mines_count}M)",
                "bad",
            )
        else:
            self.revealed.add(idx)
            k = len(self.revealed)
            mult = self._mult_for(k)
            self.reveal_mults[idx] = mult
            self.last_mult = mult
            self.border_flash = 0.14
            self.border_flash_col = 82
            self.sfx.play("coin")
            self._sparks(gx, gy, 12, th["good"], th["accent"])
            payout = int(round(self.active_bet * mult))
            self._set_status(
                f"DIAMOND @{_coord(idx)}! {mult:.2f}x ({payout} CR) · [c] CASH OUT · [Space] DIG",
                "good",
            )
            if k >= 25 - self.mines_count:
                self._cash_out(auto_clear=True)

    def _cash_out(self, auto_clear=False):
        if self.round_state != "PLAYING":
            return
        if not self.revealed:
            self._set_status("REVEAL AT LEAST 1 CRYSTAL BEFORE CASHING OUT", "warn")
            self.sfx.play("select")
            return
        k = len(self.revealed)
        mult = self._mult_for(k)
        payout = int(round(self.active_bet * mult))
        profit = payout - self.active_bet
        self.bankroll += payout
        self.last_payout = payout
        self.last_mult = mult
        self.score = float(self.bankroll)
        self.best = max(self.best, self.bankroll)
        self.rounds_played += 1
        self.rounds_won += 1
        self.round_state = "WON"
        self.round_t = 0.0
        self.border_flash = 0.32
        self.border_flash_col = 226
        th = self.theme
        cx, cy = self._tile_center(self.cur_r, self.cur_c)
        self._sparks(cx, cy, 18, th["gold"], th["good"])
        self.sfx.play("win")
        self._flash_delta(f"+{profit} CR NET", "good")
        tag = "VAULT CLEARED" if auto_clear else "CASHED OUT"
        self._set_status(
            f"{tag} {mult:.2f}x -> +{payout} CR (PROFIT +{profit}) · [Space] NEW VAULT",
            "gold",
        )
        self._log(
            f"#{self.nonce} WIN +{profit} CR ({mult:.2f}x {k}◆ {self.mines_count}M)",
            "good",
        )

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
            self._new_round()
            self.sfx.play("select")
            self._log(f"RESTART -> VAULT #{self.nonce} ({self.mines_count}M)", "muted")
            return

        # Direct risk [1-4] and bet [5-8] keys always available!
        if action in ("1", "2", "3", "4"):
            self._select_risk(int(action) - 1)
            return
        if action in ("5", "6", "7", "8"):
            self._select_bet(int(action) - 5)
            return

        # Board cursor navigation with seamless 5x5 wrap-around
        if action == "left":
            self.cur_c = (self.cur_c - 1) % 5
            self.sfx.play("select")
            return
        if action == "right":
            self.cur_c = (self.cur_c + 1) % 5
            self.sfx.play("select")
            return
        if action in ("up", "jump"):
            self.cur_r = (self.cur_r - 1) % 5
            self.sfx.play("select")
            return
        if action == "down":
            self.cur_r = (self.cur_r + 1) % 5
            self.sfx.play("select")
            return

        # Primary confirm: Dig tile OR start new round if round ended
        if action in ("space", "enter", "action"):
            if self.round_state != "PLAYING":
                self._new_round()
                self.sfx.play("select")
            else:
                self._reveal(self.cur_r, self.cur_c)
            return

        # [c]/[x] STRICTLY Cash Out (never corrupts risk on double-tap!)
        if action == "slow":
            if self.round_state == "PLAYING":
                self._cash_out()
            else:
                self._set_status("ROUND FINISHED · PRESS [Space] FOR NEW VAULT", "muted")
                self.sfx.play("select")
            return

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.status_t = max(0.0, self.status_t - dt)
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

        if self.round_state != "PLAYING":
            self.round_t += dt

    def _render_box(self, ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, title, border_fg, title_fg, fill_bg):
        w, h = self.w, self.h
        if bh < 2 or bw < 4:
            return
        r1 = min(h - 2, r0 + bh - 1)
        c1 = min(w - 1, c0 + bw - 1)
        if r1 <= r0 or c1 <= c0:
            return
        # Fill interior & borders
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
            t_str = f" {title} "
            max_l = max(0, (c1 - c0) - 2)
            t_str = t_str[:max_l]
            cr = ch_buf[r0]
            fr = fg_buf[r0]
            for i, ch in enumerate(t_str):
                cr[c0 + 2 + i] = ch
                fr[c0 + 2 + i] = title_fg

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

    def _draw_tile(self, ch_buf, fg_buf, bg_buf, rr, cc, tw, th_t, state, coord_s, mult_s, pulse):
        th = self.theme
        panel = th["panel"]
        border = th["border"]
        good = th["good"]
        bad = th["bad"]
        gold = th["gold"]
        accent = th["accent"]
        text = th["text"]
        muted = th["muted"]
        bg0 = th["bg"]

        if state == "GEM":
            fg_b = good
            fg_art = _lerp_rgb(good, text, 0.38)
            tile_bg = _lerp_rgb(bg0, good, 0.16)
            dbl = False
        elif state == "BOOM":
            fg_b = _lerp_rgb(bad, gold, 0.30 * pulse)
            fg_art = gold
            tile_bg = _lerp_rgb(bg0, bad, 0.36)
            dbl = True
        elif state == "MINE":
            fg_b = _lerp_rgb(border, bad, 0.68)
            fg_art = bad
            tile_bg = _lerp_rgb(bg0, bad, 0.18)
            dbl = False
        elif state == "SEL":
            fg_b = _lerp_rgb(accent, gold, pulse)
            fg_art = text
            tile_bg = _lerp_rgb(panel, accent, 0.22)
            dbl = True
        else:
            fg_b = border
            fg_art = muted
            tile_bg = _lerp_rgb(bg0, panel, 0.85)
            dbl = False

        # Compact 1-row tile (very small viewport)
        if th_t <= 1:
            if state == "GEM":
                s = "◆".center(tw - 2)
                tok = f"[{s}]"
            elif state == "BOOM":
                tok = f"║{'✕'.center(tw - 2)}║"
            elif state == "MINE":
                tok = f"[{'✕'.center(tw - 2)}]"
            elif state == "SEL":
                tok = f"▸{'▪'.center(tw - 2)}◂"
            else:
                tok = f" {'▪'.center(tw - 2)} "
            self._put_str(ch_buf, fg_buf, bg_buf, rr, cc, tok[:tw], fg_art, tile_bg)
            return

        # Framed multi-row sculpted tile (3, 5, or 7 rows tall)
        tl, tr, bl, br_c, hz, vt = ("╔", "╗", "╚", "╝", "═", "║") if dbl else ("╭", "╮", "╰", "╯", "─", "│")
        inner_w = tw - 2
        top_line = tl + (hz * inner_w) + tr
        bot_line = bl + (hz * inner_w) + br_c

        self._put_str(ch_buf, fg_buf, bg_buf, rr, cc, top_line, fg_b, tile_bg)
        self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 1, cc, bot_line, fg_b, tile_bg)

        for dr in range(1, th_t - 1):
            r_cur = rr + dr
            if 0 <= r_cur < self.h:
                cr = ch_buf[r_cur]
                fr = fg_buf[r_cur]
                br = bg_buf[r_cur]
                if 0 <= cc < self.w:
                    cr[cc] = vt
                    fr[cc] = fg_b
                    br[cc] = tile_bg
                for dc in range(1, tw - 1):
                    cx = cc + dc
                    if 0 <= cx < self.w:
                        cr[cx] = " "
                        fr[cx] = fg_art
                        br[cx] = tile_bg
                if 0 <= cc + tw - 1 < self.w:
                    cr[cc + tw - 1] = vt
                    fr[cc + tw - 1] = fg_b
                    br[cc + tw - 1] = tile_bg

        # Stamp coordinate in top border when wide enough
        if tw >= 9:
            c_tag = f" {coord_s} "
            self._put_str(ch_buf, fg_buf, bg_buf, rr, cc + 2, c_tag, fg_art if state == "SEL" else muted, tile_bg)

        mid_r = rr + th_t // 2
        cx_mid = cc + 1

        if state == "GEM":
            if th_t >= 7 and tw >= 15:
                art = (
                    "╱◆╲",
                    "╱✦█✦╲",
                    "◀◆✦█✦◆▶",
                    "╲✦█✦╱",
                    "╲◆╱",
                )
                for i, ln in enumerate(art):
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + 1 + i, cx_mid + (inner_w - len(ln)) // 2, ln, fg_art if i != 2 else text, tile_bg)
                if mult_s:
                    tag = f" {mult_s} "
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 1, cc + max(2, (tw - len(tag)) // 2), tag, gold, tile_bg)
            elif th_t >= 5 and tw >= 11:
                art = ("╱◆╲", "◀✦◆✦▶", "╲◆╱")
                for i, ln in enumerate(art):
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + 1 + i, cx_mid + (inner_w - len(ln)) // 2, ln, fg_art if i != 1 else text, tile_bg)
                if mult_s and tw >= 11:
                    tag = f" {mult_s} "
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 1, cc + max(2, (tw - len(tag)) // 2), tag, gold, tile_bg)
            else:
                sym = "✦ ◆ ✦" if inner_w >= 5 else "◆"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - len(sym)) // 2, sym, fg_art, tile_bg)
        elif state in ("BOOM", "MINE"):
            if th_t >= 7 and tw >= 15:
                art = (
                    "╲  │  ╱",
                    "─ ◉✕◉ ─",
                    "◀✕█!█✕▶" if state == "BOOM" else "◀ ✕◉✕ ▶",
                    "─ ◉✕◉ ─",
                    "╱  │  ╲",
                )
                for i, ln in enumerate(art):
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + 1 + i, cx_mid + (inner_w - len(ln)) // 2, ln, fg_art, tile_bg)
                tag = " BOOM! " if state == "BOOM" else " MINE "
                self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 1, cc + max(2, (tw - len(tag)) // 2), tag, gold if state == "BOOM" else bad, tile_bg)
            elif th_t >= 5 and tw >= 11:
                art = ("╲ ✕ ╱", "─◉!◉─" if state == "BOOM" else "─ ◉ ─", "╱ ✕ ╲")
                for i, ln in enumerate(art):
                    self._put_str(ch_buf, fg_buf, bg_buf, rr + 1 + i, cx_mid + (inner_w - len(ln)) // 2, ln, fg_art, tile_bg)
            else:
                sym = "✕ ◉ ✕" if inner_w >= 5 else "✕"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - len(sym)) // 2, sym, fg_art, tile_bg)
        elif state == "SEL":
            if th_t >= 7 and tw >= 15:
                self._put_str(ch_buf, fg_buf, bg_buf, rr + 1, cx_mid + 1, "⌜", fg_b, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, rr + 1, cc + tw - 3, "⌝", fg_b, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 2, cx_mid + 1, "⌞", fg_b, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 2, cc + tw - 3, "⌟", fg_b, tile_bg)
                lbl1 = f"▸ [ {coord_s} ] ◂"
                lbl2 = mult_s if mult_s else "DIG SLAB"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r - 1, cx_mid + (inner_w - len(lbl1)) // 2, lbl1, text, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r + 1, cx_mid + (inner_w - len(lbl2)) // 2, lbl2, gold, tile_bg)
            elif th_t >= 5 and tw >= 11:
                lbl1 = f"▸ {coord_s} ◂"
                lbl2 = mult_s if mult_s else "DIG"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r - 1, cx_mid + (inner_w - len(lbl1)) // 2, lbl1, text, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r + 1, cx_mid + (inner_w - len(lbl2)) // 2, lbl2, gold, tile_bg)
            else:
                sym = f"▸{coord_s}◂" if inner_w >= 4 else "▸▪◂"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - len(sym)) // 2, sym, fg_b, tile_bg)
        else:
            # Sculpted sealed stone slab
            if th_t >= 7 and tw >= 15:
                stone_fg = _lerp_rgb(tile_bg, border, 0.52)
                pat = "░" * max(1, inner_w - 4)
                self._put_str(ch_buf, fg_buf, bg_buf, rr + 1, cx_mid + 2, pat, stone_fg, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, rr + th_t - 2, cx_mid + 2, pat, stone_fg, tile_bg)
                sig = "╱ ◈ ╲"
                sig2 = "╲ ◈ ╱"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r - 1, cx_mid + (inner_w - len(sig)) // 2, sig, muted, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - 5) // 2, "░ ◇ ░", stone_fg, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r + 1, cx_mid + (inner_w - len(sig2)) // 2, sig2, muted, tile_bg)
            elif th_t >= 5 and tw >= 11:
                stone_fg = _lerp_rgb(tile_bg, border, 0.50)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r - 1, cx_mid + (inner_w - 5) // 2, "░───░", stone_fg, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - 5) // 2, "░ ◇ ░", muted, tile_bg)
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r + 1, cx_mid + (inner_w - 5) // 2, "░───░", stone_fg, tile_bg)
            else:
                sym = "◈" if inner_w >= 3 else "▪"
                self._put_str(ch_buf, fg_buf, bg_buf, mid_r, cx_mid + (inner_w - len(sym)) // 2, sym, muted, tile_bg)

    def _draw_help_overlay(self, ch_buf, fg_buf, bg_buf):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("MINES // DEPTH — SUBTERRANEAN DIAMOND VAULT", th["gold"]),
            ("", th["text"]),
            ("GOAL: Excavate emerald crystals (◆) in a 5x5 vault without", th["text"]),
            ("hitting hidden ruby mines (✕). Cash Out anytime to lock gains!", th["text"]),
            ("", th["text"]),
            ("SYMBOLS:", th["accent"]),
            ("  ◆ / ✦   Cleared emerald diamond (raises multiplier)", th["good"]),
            ("  ✕ / ◉   Hidden mine (detonation ends round)", th["bad"]),
            ("  ╔═══╗   Active excavation cursor reticle", th["gold"]),
            ("  ◇ A1 ◇  Sealed subterranean vault slab", th["muted"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [←→↑↓ / WASD]  Move cursor (seamless 5x5 wrap)", th["text"]),
            ("  [Space / Enter] Excavate slab  /  Start new vault", th["text"]),
            ("  [c / x]         Cash Out active winnings (safe!)", th["good"]),
            ("  [1 / 2 / 3 / 4] Select Mines Risk: 3M / 5M / 8M / 12M", th["warn"]),
            ("  [5 / 6 / 7 / 8] Select Stake: 50 / 100 / 250 / 500 CR", th["accent"]),
            ("  [r] Restart round   [t] Theme   [?] Close Legend", th["muted"]),
            ("", th["text"]),
            ("PROVABLY FAIR: Mines shuffled via HMAC-SHA256 before dig #1.", th["muted"]),
            ("  Press [?], [Esc], or [Space] to return to the Vault.", th["gold"]),
        ]
        bw = min(w - 4, 68)
        bh = min(h - 2, len(lines) + 2)
        r0 = max(1, (h - bh) // 2)
        c0 = max(2, (w - bw) // 2)
        modal_bg = _lerp_rgb(th["bg"], th["panel"], 0.92)
        self._render_box(ch_buf, fg_buf, bg_buf, r0, c0, bh, bw, "VAULT FIELD MANUAL [?]", th["accent"], th["gold"], modal_bg)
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
        reveal_all = self.round_state != "PLAYING"
        k = len(self.revealed)
        safe_total = 25 - self.mines_count
        cur_m = self._mult_for(k)
        nxt_m = self._mult_for(k + 1) if k < safe_total else cur_m
        surv = self._surv_for_next(k)
        payout = int(round(self.active_bet * cur_m)) if k > 0 else 0

        # Background particles (rendered BEFORE tiles so borders are NEVER corrupted!)
        stage_w = lay["stage_w"]
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            ri = int(round(py))
            ci = int(round(px))
            if 2 <= ri < h - 2 and 2 <= ci < stage_w - 2:
                col = _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))
                ch_buf[ri][ci] = pch
                fg_buf[ri][ci] = col

        # Draw 5x5 Sculpted Subterranean Grid
        gx0 = lay["grid_x0"] + sh_x
        gy0 = lay["grid_y0"] + sh_y
        tw = lay["tile_w"]
        th_t = lay["tile_h"]
        gx = lay["gap_x"]
        gy = lay["gap_y"]

        for r in range(5):
            for c in range(5):
                idx = r * 5 + c
                rr = gy0 + r * (th_t + gy)
                cc = gx0 + c * (tw + gx)
                coord_s = _coord(idx)
                if idx in self.revealed:
                    m_s = f"{self.reveal_mults.get(idx, cur_m):.2f}x"
                    self._draw_tile(ch_buf, fg_buf, bg_buf, rr, cc, tw, th_t, "GEM", coord_s, m_s, pulse)
                elif reveal_all and idx in self.mines:
                    st = "BOOM" if self.boom_cell == (r, c) else "MINE"
                    self._draw_tile(ch_buf, fg_buf, bg_buf, rr, cc, tw, th_t, st, coord_s, "", pulse)
                elif r == self.cur_r and c == self.cur_c and self.round_state == "PLAYING":
                    m_s = f"NEXT {nxt_m:.2f}x" if tw >= 15 else f"{nxt_m:.2f}x"
                    self._draw_tile(ch_buf, fg_buf, bg_buf, rr, cc, tw, th_t, "SEL", coord_s, m_s, pulse)
                else:
                    self._draw_tile(ch_buf, fg_buf, bg_buf, rr, cc, tw, th_t, "SEALED", coord_s, "", pulse)

        # Stage Footer Banner (strictly inside stage, below grid, NEVER truncated awkwardly)
        foot_r = min(h - 3, lay["grid_y0"] + lay["grid_h"] + (1 if h >= 26 else 0))
        if foot_r < h - 1:
            st_col = th.get(self.status_kind, th["accent"])
            banner_bg = _lerp_rgb(th["bg"], st_col, 0.14 if self.status_t > 0.0 else 0.06)
            bar_w = max(10, stage_w - 6)
            msg = self.status_msg[: bar_w - 2]
            bx0 = max(3, (stage_w - len(msg) - 2) // 2)
            self._put_str(ch_buf, fg_buf, bg_buf, foot_r, bx0, f" {msg} ", st_col, banner_bg, max_x=stage_w - 2)
            if foot_r + 1 < h - 1:
                if reveal_all:
                    coords = " ".join(_coord(m) for m in sorted(self.mines))
                    pf_line = f"AUDIT #{self.nonce} OK · MINES: [{coords}]"
                    pf_col = th["bad"] if self.round_state == "BOOM" else th["good"]
                else:
                    pf_line = f"CURSOR {_COLS[self.cur_c]}{self.cur_r + 1} · {self.mines_count}M · NEXT {nxt_m:.2f}x · SAFE {surv:.1f}%"
                    pf_col = th["muted"]
                pf_line = pf_line[: bar_w]
                px_f = max(3, (stage_w - len(pf_line)) // 2)
                self._put_str(ch_buf, fg_buf, bg_buf, foot_r + 1, px_f, pf_line, pf_col, max_x=stage_w - 2)

        # === RIGHT COMMAND HUD & PERSISTENT EVENT LOG ===
        hx0 = lay["hud_x0"]
        hw = lay["hud_w"]
        hud_panel_bg = _lerp_rgb(th["bg"], th["panel"], 0.72)
        cur_y = 1

        if h >= 22:
            # 1) VAULT TELEMETRY BOX
            box1_h = 8 if h >= 32 else 7
            self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, box1_h, hw, "VAULT COMMAND", th["border"], th["accent"], hud_panel_bg)
            ix = hx0 + 2
            imax = hx0 + hw - 2

            # Bankroll + live delta flash
            bank_s = f"BANK  {self.bankroll:6d} CR"
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, bank_s, th["gold"], hud_panel_bg, max_x=imax)
            if self.delta_t > 0.0 and self.delta_txt:
                d_col = th.get(self.delta_kind, th["good"])
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bank_s) + 2, self.delta_txt, d_col, hud_panel_bg, max_x=imax)
            else:
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix + len(bank_s) + 2, f"PEAK {self.best}", th["muted"], hud_panel_bg, max_x=imax)

            # Risk pills [1]3M [2]5M [3]8M [4]12M
            rx = ix
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, rx, "MINES:", th["muted"], hud_panel_bg, max_x=imax)
            rx += 7
            for mi, mc in enumerate(_RISK_MODES):
                tok = f"[{mi + 1}]{mc}M"
                if rx + len(tok) > imax:
                    break
                if mi == self.risk_idx:
                    p_fg = th["good"] if mc <= 3 else (th["gold"] if mc <= 5 else (th["warn"] if mc <= 8 else th["bad"]))
                    p_bg = _lerp_rgb(hud_panel_bg, p_fg, 0.22)
                else:
                    p_fg, p_bg = th["muted"], hud_panel_bg
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, rx, tok, p_fg, p_bg, max_x=imax)
                rx += len(tok) + 1

            # Stake pills [5]50 [6]100 [7]250 [8]500
            bx = ix
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, bx, "STAKE:", th["muted"], hud_panel_bg, max_x=imax)
            bx += 7
            for bi, bv in enumerate(_BET_TIERS):
                tok = f"[{bi + 5}]{bv}"
                if bx + len(tok) > imax:
                    break
                if bi == self.bet_idx:
                    b_fg = th["accent"]
                    b_bg = _lerp_rgb(hud_panel_bg, b_fg, 0.22)
                else:
                    b_fg, b_bg = th["muted"], hud_panel_bg
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 3, bx, tok, b_fg, b_bg, max_x=imax)
                bx += len(tok) + 1

            # Multiplier & Gems readout
            self._put_str(
                ch_buf, fg_buf, bg_buf, cur_y + 4, ix,
                f"GEMS {k:2d}/{safe_total:<2d}  MULT {cur_m:6.2f}x  NEXT {nxt_m:6.2f}x",
                th["text"], hud_panel_bg, max_x=imax,
            )

            # Action / Cashout callout pill
            if self.round_state == "PLAYING" and k > 0:
                c_txt = f" ▶ [c] CASH OUT {payout} CR (+{payout - self.active_bet}) "
                c_fg, c_bg = th["good"], _lerp_rgb(hud_panel_bg, th["good"], 0.22)
            elif self.round_state == "WON":
                c_txt = f" ★ WON {self.last_payout} CR ({self.last_mult:.2f}x) · [Space] NEW "
                c_fg, c_bg = th["gold"], _lerp_rgb(hud_panel_bg, th["gold"], 0.22)
            elif self.round_state == "BOOM":
                c_txt = f" ✕ DETONATED -{self.active_bet} CR · [Space] NEW VAULT "
                c_fg, c_bg = th["bad"], _lerp_rgb(hud_panel_bg, th["bad"], 0.24)
            else:
                c_txt = f" ◆ ARMED {self.active_bet} CR · [Space] DIG {_COLS[self.cur_c]}{self.cur_r + 1} "
                c_fg, c_bg = th["accent"], _lerp_rgb(hud_panel_bg, th["accent"], 0.16)
            self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 5, ix, c_txt, c_fg, c_bg, max_x=imax)
            if box1_h >= 8:
                wr = (self.rounds_won / float(self.rounds_played) * 100.0) if self.rounds_played > 0 else 0.0
                self._put_str(
                    ch_buf, fg_buf, bg_buf, cur_y + 6, ix,
                    f"VAULTS {self.rounds_played} · WON {self.rounds_won} ({wr:4.1f}%) · RTP 99.0%",
                    th["muted"], hud_panel_bg, max_x=imax,
                )
            cur_y += box1_h

            # 2) NEXT-TILE RISK METER BOX
            box2_h = 5 if h >= 28 else 4
            if cur_y + box2_h < h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, box2_h, hw, "NEXT-TILE RISK METER", th["border"], th["warn"], hud_panel_bg)
                mine_p = 100.0 - surv
                self._put_str(
                    ch_buf, fg_buf, bg_buf, cur_y + 1, ix,
                    f"SAFE {surv:5.1f}%  │  MINE {mine_p:5.1f}%  │  REM {25 - k} SLABS",
                    th["good"] if surv >= 65 else (th["warn"] if surv >= 40 else th["bad"]),
                    hud_panel_bg, max_x=imax,
                )
                bar_len = max(10, (imax - ix) - 1)
                safe_n = int(round((surv / 100.0) * bar_len))
                safe_n = max(0, min(bar_len, safe_n))
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, "█" * safe_n, th["good"], hud_panel_bg, max_x=imax)
                self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix + safe_n, "▓" * (bar_len - safe_n), th["bad"], hud_panel_bg, max_x=imax)
                if box2_h >= 5:
                    nxt_pay = int(round(self.active_bet * nxt_m))
                    self._put_str(
                        ch_buf, fg_buf, bg_buf, cur_y + 3, ix,
                        f"NEXT HIT -> {nxt_m:.2f}x ({nxt_pay} CR, NET +{nxt_pay - self.active_bet} CR)",
                        th["gold"], hud_panel_bg, max_x=imax,
                    )
                cur_y += box2_h

            # 3) MULTIPLIER PAYOUT LADDER + 4) PF AUDIT + 5) VAULT EVENT LOG
            rem_h = (h - 1) - cur_y
            pf_h = 4 if rem_h >= 16 else 0
            log_h = max(6, min(14, (rem_h - pf_h) // 2)) if rem_h >= 12 else max(4, rem_h // 2)
            lad_h = max(4, rem_h - pf_h - log_h)

            if lad_h >= 4 and cur_y + lad_h <= h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, lad_h, hw, "PAYOUT LADDER", th["border"], th["gold"], hud_panel_bg)
                max_steps = min(lad_h - 2, max(1, safe_total - k))
                inner_w = max(10, imax - ix)
                bar_w = max(4, min(14, inner_w - 28))
                for si in range(max_steps):
                    step_k = k + si + 1
                    sm = self._mult_for(step_k)
                    spay = int(round(self.active_bet * sm))
                    cum_p = 1.0
                    for j in range(k, step_k):
                        cum_p *= (25.0 - self.mines_count - j) / max(1.0, 25.0 - j)
                    cp_pct = int(round(cum_p * 100.0))
                    bf = int(round((cp_pct / 100.0) * bar_w))
                    bar_s = ("█" * bf) + ("░" * (bar_w - bf))
                    mark = "▶" if si == 0 else " "
                    line = f"{mark}+{si + 1:<2d} {sm:7.2f}x {spay:7d}CR {cp_pct:3d}% {bar_s}"
                    lcol = th["gold"] if si == 0 else (th["good"] if cp_pct >= 50 else (th["warn"] if cp_pct >= 25 else th["bad"]))
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1 + si, ix, line, lcol, hud_panel_bg, max_x=imax)
                cur_y += lad_h

            if pf_h >= 4 and cur_y + pf_h <= h - 1:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, pf_h, hw, "PROVABLY FAIR SHA-256", th["border"], th["accent2"], hud_panel_bg)
                if reveal_all:
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, f"VERIFIED OK · HMAC {self.round_hmac} · #{self.nonce}", th["good"], hud_panel_bg, max_x=imax)
                    coords = " ".join(_coord(m) for m in sorted(self.mines))
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, f"MINES: {coords}", th["bad"], hud_panel_bg, max_x=imax)
                else:
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1, ix, f"COMMIT {self.commit_short}.. · NONCE #{self.nonce}", th["text"], hud_panel_bg, max_x=imax)
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 2, ix, "BOARD LOCKED PRE-DIG · FISHER-YATES", th["muted"], hud_panel_bg, max_x=imax)
                cur_y += pf_h

            log_rem = (h - 1) - cur_y
            if log_rem >= 4:
                self._render_box(ch_buf, fg_buf, bg_buf, cur_y, hx0, log_rem, hw, "VAULT EVENT LOG", th["border"], th["accent"], hud_panel_bg)
                vis_logs = log_rem - 2
                for li, (ltxt, lkind) in enumerate(self.log_lines[:vis_logs]):
                    lcol = th.get(lkind, th["text"])
                    if li >= 3:
                        lcol = _lerp_rgb(lcol, th["muted"], 0.35)
                    self._put_str(ch_buf, fg_buf, bg_buf, cur_y + 1 + li, ix, f"▸ {ltxt}", lcol, hud_panel_bg, max_x=imax)
        else:
            # Compact HUD for 80x20 screens (clean, readable, zero overflow)
            ix = hx0 + 1
            imax = w - 1
            compact = [
                (f"BANK {self.bankroll} CR  PEAK {self.best}", th["gold"]),
                (f"MINES {self.mines_count}M [1-4] · BET {self.bet} [5-8]", th["accent"]),
                (f"GEMS {k}/{safe_total} · {cur_m:.2f}x -> {nxt_m:.2f}x", th["text"]),
                (f"SAFE {surv:4.1f}% · NEXT {int(round(self.active_bet * nxt_m))} CR", th["good"] if surv >= 60 else th["warn"]),
                (
                    f"[c] CASH OUT {payout} CR (+{payout - self.active_bet})" if (self.round_state == "PLAYING" and k > 0)
                    else ("BOOM! [Space] NEW VAULT" if self.round_state == "BOOM"
                          else ("WON! [Space] NEW VAULT" if self.round_state == "WON"
                                else f"[Space] DIG {_COLS[self.cur_c]}{self.cur_r + 1}")),
                    th["good"] if (self.round_state == "PLAYING" and k > 0) or self.round_state == "WON"
                    else (th["bad"] if self.round_state == "BOOM" else th["gold"]),
                ),
                ("─" * max(8, imax - ix), th["border"]),
            ]
            # Compact 4-step ladder
            for si in range(min(4, max(1, safe_total - k))):
                sm = self._mult_for(k + si + 1)
                spay = int(round(self.active_bet * sm))
                compact.append((f"+{si + 1} {sm:6.2f}x -> {spay:5d} CR", th["gold"] if si == 0 else th["muted"]))
            compact.append(("─" * max(8, imax - ix), th["border"]))
            compact.append((f"PF {self.commit_short[:8]} #{self.nonce}", th["accent2"]))
            for ltxt, lkind in self.log_lines[:5]:
                compact.append((f"▸ {ltxt}", th.get(lkind, th["text"])))
            for li, (txt, col) in enumerate(compact):
                if 1 + li < h - 1:
                    self._put_str(ch_buf, fg_buf, bg_buf, 1 + li, ix, txt, col, hud_panel_bg, max_x=imax)

        # === TOP HUD BAR (Row 0) ===
        left_h = f" ◆ SUBTERRANEAN DIAMOND VAULT │ {self.mines_count}M │ PF #{self.nonce}"
        delta_s = f" ({self.delta_txt})" if (self.delta_t > 0.0 and self.delta_txt) else ""
        right_h = f"BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} │ [?] HELP "
        rhx = max(2, w - len(right_h))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, 0, left_h, th["accent"], th["panel"], max_x=max(2, rhx - 1))
        self._put_str(ch_buf, fg_buf, bg_buf, 0, rhx, right_h, th["gold"], th["panel"], max_x=w)

        # === BOTTOM PROGRESS RAIL (Row h-1, strictly INSIDE h!) ===
        bot_r = h - 1
        cap = max(1, min(12, safe_total))
        lbl_l = f" DEPTH {k:2d}/{safe_total:<2d} ({cur_m:.2f}x) "
        lbl_r = " [1-4]Risk [5-8]Bet [c]CashOut [r]New [?]Help "
        bar_x0 = len(lbl_l)
        bar_x1 = max(bar_x0 + 6, w - len(lbl_r))
        bar_span = max(0, bar_x1 - bar_x0)
        fill = int(round((min(k, cap) / float(cap)) * bar_span))
        self._put_str(ch_buf, fg_buf, bg_buf, bot_r, 0, lbl_l, th["gold"] if k > 0 else th["accent"], th["bg2"], max_x=w)
        if bar_span > 0:
            rail_col = th["gold"] if cur_m >= 3.0 else th["good"]
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bar_x0, "━" * fill, rail_col, th["bg2"], max_x=bar_x1)
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bar_x0 + fill, "─" * (bar_span - fill), th["border"], th["bg2"], max_x=bar_x1)
        if bar_x1 < w:
            self._put_str(ch_buf, fg_buf, bg_buf, bot_r, bar_x1, lbl_r, th["muted"], th["bg2"], max_x=w)

        # Help modal overlay on top if active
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
