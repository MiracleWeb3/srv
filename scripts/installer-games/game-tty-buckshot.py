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


class Game:
    TITLE = "TTY BUCKSHOT"
    CONTROLS = "[←/→] Цель · [Space] Выстрел · [↑] Предмет · [c] Забрать"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.bankroll = 1000
        self.pot = 200
        self.streak = 1
        self.best = 1000
        self.score = 1000.0

        self.player_hp = 3
        self.dealer_hp = 3
        self.shells = []       # list of bool: True=LIVE, False=BLANK
        self.init_live = 0
        self.init_blank = 0
        self.known_top = None  # None | True | False (revealed by Magnifier!)
        self.sawed = False
        self.item = "GLASS"    # GLASS | SAW | BEER | None
        self.dealer_item = "GLASS"
        self.aim = "dealer"    # "dealer" | "self"
        self.turn = "player"   # "player" | "dealer" | "round_end"
        self.wait_t = 0.0
        self.banner = "LOAD CHAMBER"
        self.banner_rgb = (255, 225, 110)
        self.muzzle_t = 0.0
        self.muzzle_live = False

        self.hitstop_t = 0.0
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
        self.particles = []
        self._load_magazine(fresh_match=True)

    def _load_magazine(self, fresh_match=False):
        if fresh_match:
            self.player_hp = 3
            self.dealer_hp = 3
            self.turn = "player"
            self.aim = "dealer"
        n = random.randint(3, 6)
        live = random.randint(1, max(1, n - 1))
        blank = n - live
        self.shells = [True] * live + [False] * blank
        random.shuffle(self.shells)
        self.init_live = live
        self.init_blank = blank
        self.known_top = None
        self.sawed = False
        self.item = random.choice(["GLASS", "SAW", "BEER"])
        self.dealer_item = random.choice(["GLASS", "SAW", "BEER"])
        self.banner = f"LOADED: {live} LIVE / {blank} BLANK"
        self.banner_rgb = (255, 220, 105)

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 22, 35)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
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
            self.bankroll = 1000
            self.pot = 200
            self.streak = 1
            self.best = 1000
            self._load_magazine(fresh_match=True)

    def on_key(self, action):
        self._take_control()
        if self.turn == "round_end":
            if action == "slow":
                self.bankroll += self.pot
                self.best = max(self.best, self.bankroll)
                self.pot = 200
                self.streak = 1
                self.sfx.play("win")
                self._load_magazine(fresh_match=True)
            elif action in ("action", "jump"):
                self.pot *= 2
                self.streak += 1
                self.sfx.play("boost")
                self._load_magazine(fresh_match=True)
            return
        if self.turn != "player" or self.wait_t > 0:
            return
        if action == "left":
            self.aim = "self"
            self.sfx.play("select")
        elif action == "right":
            self.aim = "dealer"
            self.sfx.play("select")
        elif action == "jump":
            self._use_player_item()
        elif action == "action":
            self._fire(shooter="player", target=self.aim, from_user=True)
        elif action == "slow":
            if self.streak > 1:
                self.bankroll += self.pot // 2
                self.best = max(self.best, self.bankroll)
                self.pot = 200
                self.streak = 1
                self.sfx.play("coin")
                self._load_magazine(fresh_match=True)

    def _use_player_item(self):
        if not self.item or not self.shells:
            return
        it = self.item
        self.item = None
        if it == "GLASS":
            self.known_top = self.shells[0]
            self.banner = "MAGNIFIER: NEXT SHELL IS LIVE!" if self.known_top else "MAGNIFIER: NEXT SHELL IS BLANK"
            self.banner_rgb = (255, 75, 95) if self.known_top else (95, 240, 255)
            self.sfx.play("select")
        elif it == "SAW":
            self.sawed = True
            self.banner = "HACKSAW: NEXT LIVE SHOT = 2x DMG!"
            self.banner_rgb = (255, 175, 65)
            self.sfx.play("slash")
        elif it == "BEER":
            ej = self.shells.pop(0)
            self.known_top = None
            self.banner = f"BEER EJECTED: {'LIVE' if ej else 'BLANK'} SHELL"
            self.banner_rgb = (255, 110, 95) if ej else (120, 225, 255)
            self.sfx.play("deflect")
            if not self.shells:
                self._load_magazine(fresh_match=False)

    def _fire(self, shooter, target, from_user=False):
        if not self.shells:
            self._load_magazine(fresh_match=False)
            return
        live = self.shells.pop(0)
        self.known_top = None
        dmg = 2 if self.sawed else 1
        self.sawed = False
        self.muzzle_t = 0.28
        self.muzzle_live = live

        if live:
            self.hitstop_t = 0.058
            self.shake_t = 0.28
            self.shake_mag = 1.5
            self.border_flash = 0.28
            self.border_flash_col = 196 if target == "player" else 82
            bx = self.w * (0.22 if target == "player" else 0.78)
            self._sparks(bx, 3.4, 20, (255, 245, 170), (245, 35, 65))
            if from_user or not self.auto_mode:
                self.sfx.play("crash" if target == "player" else "boost")
            if target == "dealer":
                self.dealer_hp = max(0, self.dealer_hp - dmg)
                self.banner = f"BOOM! DEALER -{dmg} HP!"
                self.banner_rgb = (120, 255, 165)
            else:
                self.player_hp = max(0, self.player_hp - dmg)
                self.banner = f"BOOM! YOU TOOK -{dmg} HP!"
                self.banner_rgb = (255, 75, 100)
            next_turn = "dealer" if shooter == "player" else "player"
        else:
            self._sparks(self.w * 0.5, 3.4, 5, (145, 245, 255), (45, 125, 195))
            if from_user or not self.auto_mode:
                self.sfx.play("select")
            if shooter == target:
                self.banner = f"*CLICK* BLANK! {shooter.upper()} EXTRA TURN!"
                self.banner_rgb = (115, 245, 255)
                next_turn = shooter
            else:
                self.banner = "*CLICK* BLANK SHELL!"
                self.banner_rgb = (145, 185, 225)
                next_turn = "dealer" if shooter == "player" else "player"

        # Check win/loss
        if self.dealer_hp <= 0:
            self.turn = "round_end"
            self.wait_t = 0.4
            self.score = float(self.bankroll + self.pot)
            self.best = max(self.best, self.bankroll + self.pot)
            self.border_flash = 0.30
            self.border_flash_col = 226
            self.banner = f"DEALER DOWN! [Space] 2x ({self.pot*2}) · [c] CASH {self.pot}"
            self.banner_rgb = (255, 235, 95)
            if not self.auto_mode:
                self.sfx.play("win")
            return
        if self.player_hp <= 0:
            self.pot = 200
            self.streak = 1
            self.bankroll = max(200, self.bankroll - 200)
            self.crash_timer = 0.45
            self.banner = "FLATLINED! RELOADING NEW DUEL..."
            self.banner_rgb = (255, 70, 95)
            if not self.auto_mode:
                self.sfx.play("crash")
            self._load_magazine(fresh_match=True)
            self.wait_t = 1.0
            return

        if not self.shells:
            self._load_magazine(fresh_match=False)
        self.turn = next_turn
        self.wait_t = 0.65 if self.turn == "dealer" else 0.18

    def _dealer_ai_step(self):
        """Combinatorial-optimal AI Dealer: tracks remaining live/blank shells & uses items."""
        if not self.shells:
            self._load_magazine(fresh_match=False)
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem

        # Use dealer item tactically when uncertain or guaranteed live
        if self.dealer_item == "GLASS" and live_rem > 0 and blank_rem > 0:
            self.dealer_item = None
            known = self.shells[0]
            if known:
                if self.dealer_item == "SAW":
                    self.sawed = True
                self._fire("dealer", "player", False)
            else:
                self._fire("dealer", "dealer", False)
            return
        if self.dealer_item == "SAW" and live_rem >= blank_rem:
            self.dealer_item = None
            self.sawed = True

        if live_rem > blank_rem:
            self._fire("dealer", "player", False)
        elif blank_rem > live_rem:
            self._fire("dealer", "dealer", False)
        else:
            self._fire("dealer", random.choice(["player", "dealer"]), False)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.muzzle_t = max(0.0, self.muzzle_t - dt)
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

        if self.wait_t > 0:
            self.wait_t = max(0.0, self.wait_t - dt)
            return

        if self.turn == "dealer":
            self._dealer_ai_step()
        elif self.turn == "round_end" and self.auto_mode:
            self._load_magazine(fresh_match=True)
            self.wait_t = 0.6
        elif self.turn == "player" and self.auto_mode:
            live_rem = sum(1 for s in self.shells if s)
            blank_rem = len(self.shells) - live_rem
            self.aim = "dealer" if live_rem >= blank_rem else "self"
            self._fire("player", self.aim, False)
            self.wait_t = 0.75

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[10, 9, 17] if r == 0 else [8, 8, 15 + r] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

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

        def put(r, c, ch, fg, shake=True):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg

        # Center tactical banner (row 1)
        bx = max(1, (w - len(self.banner)) // 2)
        for i, ch in enumerate(self.banner):
            put(1, bx + i, ch, self.banner_rgb, shake=False)

        # Left fighter: YOU
        lx = 4
        you_hearts = ("♥" * self.player_hp) + ("·" * (3 - self.player_hp))
        y_hdr = f"YOU [{you_hearts}]"
        for i, ch in enumerate(y_hdr):
            col = (255, 75, 105) if ch == "♥" else ((85, 240, 255) if self.turn == "player" else (130, 145, 175))
            put(2, lx + i, ch, col)
        for ri, art in enumerate(["  ▄█▄  ", " ▀▛█▜▀ "]):
            for i, ch in enumerate(art):
                if ch != " ":
                    put(3 + ri, lx + i, ch, (95, 240, 255) if self.aim != "self" else (255, 195, 75))
        it_lbl = f"[↑] {self.item}" if self.item else "[↑] EMPTY"
        for i, ch in enumerate(it_lbl):
            put(5, lx + i, ch, (255, 225, 95) if self.item else (75, 85, 115))

        # Right fighter: DEALER AI
        rx = max(lx + 32, w - 16)
        dlr_hearts = ("♥" * self.dealer_hp) + ("·" * (3 - self.dealer_hp))
        d_hdr = f"DEALER [{dlr_hearts}]"
        for i, ch in enumerate(d_hdr):
            col = (255, 75, 105) if ch == "♥" else ((255, 110, 120) if self.turn == "dealer" else (155, 130, 145))
            put(2, rx + i, ch, col)
        for ri, art in enumerate(["  ◢◉◣  ", " ▄███▄ "]):
            for i, ch in enumerate(art):
                if ch != " ":
                    put(3 + ri, rx + 2 + i, ch, (255, 85, 105))
        if self.turn == "player":
            aim_hint = "◀ TARGET" if self.aim == "dealer" else ""
            for i, ch in enumerate(aim_hint):
                put(5, rx + 1 + i, ch, (255, 225, 85))

        # Center Shotgun + Muzzle Flash + Chamber Display
        mid = w // 2
        if self.muzzle_t > 0:
            mf = self.muzzle_t / 0.28
            mcol = (255, 185, 55) if self.muzzle_live else (95, 225, 255)
            add_glow(3, mid, mcol, 2, 8, 0.55 * mf)
        gun = "═══╦━━▶" if self.aim == "dealer" else "◀━━╦═══"
        gcol = (255, 165, 65) if self.sawed else (215, 225, 240)
        for i, ch in enumerate(gun):
            put(3, mid - len(gun) // 2 + i, ch, gcol)
        if self.aim == "self" and self.turn == "player":
            s_lbl = "AIM: SELF (BLANK = +1 TURN)"
        else:
            s_lbl = "AIM: DEALER" + (" [2x SAW]" if self.sawed else "")
        for i, ch in enumerate(s_lbl):
            put(4, max(lx + 10, mid - len(s_lbl) // 2) + i, ch, (255, 220, 95) if self.aim == "dealer" else (115, 240, 255), shake=False)

        # Remaining unknown shells visual row (row 5 center)
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem
        rem_lbl = f"REM: {live_rem} LIVE · {blank_rem} BLANK"
        for i, ch in enumerate(rem_lbl):
            put(5, max(lx + 11, mid - len(rem_lbl) // 2) + i, ch, (215, 125, 135) if live_rem > blank_rem else (130, 200, 225), shake=False)

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        left_h = f"STREAK x{self.streak} · POT {self.pot} CR" if not self.auto_mode else "AUTO DEMO · OPTIMAL AI"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (255, 190, 85) if not self.auto_mode else (105, 205, 245), shake=False)
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rhx + i, ch, (255, 235, 110), shake=False)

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

        # Bottom shell tube visual bar
        tube = []
        for idx in range(len(self.shells)):
            if idx == 0 and self.known_top is not None:
                tube.append(("▮", (255, 65, 85) if self.known_top else (95, 235, 255)))
            else:
                tube.append(("▯", (155, 165, 195)))
        if not use_color:
            s = ("CHAMBER: " + " ".join(c for c, _ in tube)).ljust(w)[:w]
            rows.append(s)
            return rows
        bar_cells = [("─", (48, 52, 78), (11, 10, 18)) for _ in range(w)]
        lbl = " CHAMBER: "
        pos = 1
        for ch in lbl:
            if pos < w:
                bar_cells[pos] = (ch, (150, 160, 190), (11, 10, 18))
                pos += 1
        for ch, col in tube:
            if pos + 1 < w:
                bar_cells[pos] = (ch, col, (24, 18, 32))
                bar_cells[pos + 1] = (" ", col, (11, 10, 18))
                pos += 2
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in bar_cells:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
