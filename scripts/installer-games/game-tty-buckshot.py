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


_STAGES = [
    {"stage": 1, "hp": 3, "pot": 200, "shells": (3, 5), "items": 2, "tag": "CELLAR"},
    {"stage": 2, "hp": 4, "pot": 500, "shells": (4, 7), "items": 3, "tag": "HIGH STAKES"},
    {"stage": 3, "hp": 5, "pot": 1500, "shells": (5, 8), "items": 4, "tag": "FINAL BOSS"},
]

_ITEM_POOL = ["GLASS", "SAW", "BEER", "CIGS", "CUFFS"]
_ITEM_DESC = {
    "GLASS": "PEEK NEXT SHELL",
    "SAW": "2x DMG NEXT LIVE",
    "BEER": "EJECT TOP SHELL",
    "CIGS": "HEAL +1 HP",
    "CUFFS": "SKIP DEALER TURN",
}
_ITEM_RGB = {
    "GLASS": (105, 238, 255),
    "SAW": (255, 165, 65),
    "BEER": (255, 215, 95),
    "CIGS": (115, 250, 165),
    "CUFFS": (205, 165, 255),
}

_YOU_BIG = (
    "  ╭─────╮  ",
    " ╱ ▄███▄ ╲ ",
    " │ ▀═══▀ │ ",
    " ╲  ╲_╱  ╱ ",
    " ╭▀█████▀╮ ",
    " │ █   █ │ ",
)
_YOU_MED = (
    "  ╭───╮  ",
    " │▀═══▀│ ",
    " ╭▀███▀╮ ",
    " │█   █│ ",
)
_DEALER_BIG = (
    "  ◢█████◣  ",
    " ██▀   ▀██ ",
    " █ ◉   ◉ █ ",
    " █  ▲▲▲  █ ",
    " ▀█ ═══ █▀ ",
    "◢█████████◣",
)
_DEALER_MED = (
    " ◢█████◣ ",
    " █◉   ◉█ ",
    " ▀█═══█▀ ",
    "◢███████◣",
)


class Game:
    TITLE = "TTY BUCKSHOT"
    CONTROLS = "[←/→] Цель · [Space] Выстрел · [↓] Предмет · [↑] Юз · [c] Забрать"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7..20 rows
        self.sfx = sfx
        self.bankroll = 1000
        self.stage_idx = 0  # 0=Stage 1, 1=Stage 2, 2=Stage 3
        self.pot = _STAGES[0]["pot"]
        self.clears = 0
        self.best = 1000
        self.score = 1000.0

        self.max_hp = 3
        self.player_hp = 3
        self.dealer_hp = 3
        self.shells = []
        self.preview_shells = []
        self.init_live = 0
        self.init_blank = 0
        self.known_top = None
        self.sawed = False
        self.dealer_cuffed = False
        self.player_cuffed = False

        self.items = []
        self.sel_item = 0
        self.dealer_items = []
        self.aim = "dealer"
        self.dealer_aim = "player"
        self.turn = "player"  # player | dealer | round_end
        self.load_anim_t = 0.0
        self.wait_t = 0.0
        self.banner = "LOAD CHAMBER"
        self.banner_rgb = (255, 225, 110)
        self.muzzle_t = 0.0
        self.muzzle_live = False
        self.muzzle_dir = "right"
        self.hit_side = None
        self.hit_flash_t = 0.0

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

    def _stage_cfg(self):
        return _STAGES[self.stage_idx]

    def _deal_items(self, count):
        for _ in range(count):
            if len(self.items) < 4:
                self.items.append(random.choice(_ITEM_POOL))
        for _ in range(max(1, count - 1)):
            if len(self.dealer_items) < 3:
                self.dealer_items.append(random.choice(_ITEM_POOL))
        if self.items:
            self.sel_item = min(self.sel_item, len(self.items) - 1)
        else:
            self.sel_item = 0

    def _load_magazine(self, fresh_match=False):
        cfg = self._stage_cfg()
        if fresh_match:
            self.max_hp = cfg["hp"]
            self.player_hp = self.max_hp
            self.dealer_hp = self.max_hp
            self.pot = cfg["pot"]
            self.turn = "player"
            self.aim = "dealer"
            self.dealer_aim = "player"
            self.items = []
            self.dealer_items = []
            self.sel_item = 0
            self.dealer_cuffed = False
            self.player_cuffed = False
        lo_n, hi_n = cfg["shells"]
        n = random.randint(lo_n, hi_n)
        live = random.randint(1, max(1, n - 1))
        blank = n - live
        self.preview_shells = [True] * live + [False] * blank
        self.shells = list(self.preview_shells)
        random.shuffle(self.shells)
        self.init_live = live
        self.init_blank = blank
        self.known_top = None
        self.sawed = False
        self._deal_items(cfg["items"])
        self.load_anim_t = 1.15
        self.banner = f"STAGE {cfg['stage']}/3 LOAD: {live} LIVE / {blank} BLANK"
        self.banner_rgb = (255, 222, 102)

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 22, 35)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.52)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.5, 6.5),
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
            self.stage_idx = 0
            self.clears = 0
            self.best = 1000
            self._load_magazine(fresh_match=True)

    def on_key(self, action):
        self._take_control()
        if self.load_anim_t > 0:
            if action == "action":
                self.load_anim_t = 0.0
                self.sfx.play("select")
            return
        if self.turn == "round_end":
            if action == "slow":
                self.bankroll += self.pot
                self.best = max(self.best, self.bankroll)
                self.score = float(self.bankroll)
                self.stage_idx = 0
                self.sfx.play("win")
                self._load_magazine(fresh_match=True)
            elif action in ("action", "jump"):
                if self.stage_idx < len(_STAGES) - 1:
                    self.stage_idx += 1
                    self.sfx.play("boost")
                else:
                    self.bankroll += self.pot
                    self.best = max(self.best, self.bankroll)
                    self.score = float(self.bankroll)
                    self.stage_idx = 0
                    self.sfx.play("win")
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
        elif action == "down":
            if self.items:
                self.sel_item = (self.sel_item + 1) % len(self.items)
                self.sfx.play("select")
        elif action == "jump":
            self._use_player_item()
        elif action == "action":
            self._fire(shooter="player", target=self.aim, from_user=True)
        elif action == "slow":
            if self.stage_idx > 0:
                payout = _STAGES[self.stage_idx - 1]["pot"]
                self.bankroll += payout
                self.best = max(self.best, self.bankroll)
                self.score = float(self.bankroll)
                self.stage_idx = 0
                self.sfx.play("coin")
                self._load_magazine(fresh_match=True)

    def _use_player_item(self):
        if not self.items or not self.shells:
            return
        self.sel_item = min(self.sel_item, len(self.items) - 1)
        it = self.items[self.sel_item]
        if it == "CIGS" and self.player_hp >= self.max_hp:
            self.banner = "CIGS: HP ALREADY FULL!"
            self.banner_rgb = (180, 195, 220)
            self.sfx.play("select")
            return
        if it == "CUFFS" and self.dealer_cuffed:
            self.banner = "DEALER ALREADY HANDCUFFED!"
            self.banner_rgb = (205, 165, 255)
            self.sfx.play("select")
            return
        if it == "SAW" and self.sawed:
            self.banner = "BARREL ALREADY SAWED (2x DMG)!"
            self.banner_rgb = (255, 175, 65)
            self.sfx.play("select")
            return

        self.items.pop(self.sel_item)
        if self.items:
            self.sel_item = min(self.sel_item, len(self.items) - 1)
        else:
            self.sel_item = 0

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
            self._sparks(self.w * 0.5, max(3.0, self.h * 0.45), 10, (255, 120, 95) if ej else (115, 235, 255))
            self.banner = f"BEER EJECTED: {'LIVE' if ej else 'BLANK'} SHELL!"
            self.banner_rgb = (255, 110, 95) if ej else (120, 225, 255)
            self.sfx.play("deflect")
            if not self.shells:
                self._load_magazine(fresh_match=False)
        elif it == "CIGS":
            self.player_hp = min(self.max_hp, self.player_hp + 1)
            self._sparks(self.w * 0.16, max(3.0, self.h * 0.42), 12, (125, 255, 175), (40, 160, 110))
            self.banner = f"CIGS: RESTORED +1 HP ({self.player_hp}/{self.max_hp})!"
            self.banner_rgb = (120, 255, 170)
            self.sfx.play("coin")
        elif it == "CUFFS":
            self.dealer_cuffed = True
            self._sparks(self.w * 0.84, max(3.0, self.h * 0.42), 12, (215, 175, 255), (105, 75, 195))
            self.banner = "HANDCUFFS LOCKED! DEALER SKIPS NEXT TURN!"
            self.banner_rgb = (210, 170, 255)
            self.sfx.play("deflect")

    def _fire(self, shooter, target, from_user=False):
        if not self.shells:
            self._load_magazine(fresh_match=False)
            return
        live = self.shells.pop(0)
        self.known_top = None
        dmg = 2 if self.sawed else 1
        self.sawed = False
        self.muzzle_t = 0.30
        self.muzzle_live = live
        self.muzzle_dir = "right" if target == "dealer" else "left"

        if live:
            self.hitstop_t = 0.058
            self.shake_t = 0.30
            self.shake_mag = 1.6
            self.border_flash = 0.30
            self.border_flash_col = 196 if target == "player" else 82
            self.hit_side = target
            self.hit_flash_t = 0.35
            bx = self.w * (0.18 if target == "player" else 0.82)
            self._sparks(bx, max(3.0, self.h * 0.45), 22, (255, 245, 170), (245, 35, 65))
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
            self._sparks(self.w * 0.5, max(3.0, self.h * 0.45), 6, (145, 245, 255), (45, 125, 195))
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
            self.border_flash = 0.34
            self.border_flash_col = 226
            if self.stage_idx < len(_STAGES) - 1:
                nxt_pot = _STAGES[self.stage_idx + 1]["pot"]
                self.banner = f"STAGE {self.stage_idx + 1} WON! [Space] STAGE {self.stage_idx + 2} ({nxt_pot}CR) · [c] CASH {self.pot}"
            else:
                self.clears += 1
                self.banner = f"STAGE 3 BOSS CLEARED! JACKPOT +{self.pot} CR! [Space/c] COLLECT"
            self.banner_rgb = (255, 235, 95)
            if not self.auto_mode:
                self.sfx.play("win")
            return
        if self.player_hp <= 0:
            self.stage_idx = 0
            self.pot = _STAGES[0]["pot"]
            self.bankroll = max(200, self.bankroll - 200)
            self.crash_timer = 0.45
            self.banner = "FLATLINED! RESETTING TO STAGE 1..."
            self.banner_rgb = (255, 70, 95)
            if not self.auto_mode:
                self.sfx.play("crash")
            self._load_magazine(fresh_match=True)
            self.wait_t = 0.9
            return

        # Handcuffs skip check!
        if next_turn == "dealer" and self.dealer_cuffed:
            self.dealer_cuffed = False
            next_turn = "player"
            self.banner = "DEALER CUFFED! YOUR TURN AGAIN!"
            self.banner_rgb = (210, 170, 255)
        elif next_turn == "player" and self.player_cuffed:
            self.player_cuffed = False
            next_turn = "dealer"
            self.banner = "YOU ARE CUFFED! DEALER GOES AGAIN!"
            self.banner_rgb = (255, 115, 135)

        if not self.shells:
            self._load_magazine(fresh_match=False)
        self.turn = next_turn
        self.wait_t = 0.72 if self.turn == "dealer" else 0.18

    def _dealer_ai_step(self):
        """Combinatorial-optimal AI Dealer with full 5-item tactics."""
        if not self.shells:
            self._load_magazine(fresh_match=False)
            return
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem

        if "CIGS" in self.dealer_items and self.dealer_hp < self.max_hp:
            self.dealer_items.remove("CIGS")
            self.dealer_hp = min(self.max_hp, self.dealer_hp + 1)
            self.banner = "DEALER SMOKES CIGS (+1 HP)!"
            self.banner_rgb = (255, 145, 120)
            self.wait_t = 0.55
            return

        if "CUFFS" in self.dealer_items and not self.player_cuffed and live_rem >= 1 and len(self.shells) >= 2:
            self.dealer_items.remove("CUFFS")
            self.player_cuffed = True
            self.banner = "DEALER HANDCUFFS YOU!"
            self.banner_rgb = (255, 110, 155)
            self.wait_t = 0.55
            return

        if "GLASS" in self.dealer_items and live_rem > 0 and blank_rem > 0:
            self.dealer_items.remove("GLASS")
            known = self.shells[0]
            if known:
                if "SAW" in self.dealer_items and not self.sawed:
                    self.dealer_items.remove("SAW")
                    self.sawed = True
                self.dealer_aim = "player"
                self._fire("dealer", "player", False)
            else:
                self.dealer_aim = "dealer"
                self._fire("dealer", "dealer", False)
            return

        if "BEER" in self.dealer_items and live_rem == blank_rem and len(self.shells) > 1:
            self.dealer_items.remove("BEER")
            ej = self.shells.pop(0)
            self.banner = f"DEALER DRINKS BEER -> EJECTED {'LIVE' if ej else 'BLANK'}"
            self.banner_rgb = (255, 185, 105)
            self.wait_t = 0.55
            if not self.shells:
                self._load_magazine(fresh_match=False)
            return

        if "SAW" in self.dealer_items and not self.sawed and live_rem >= blank_rem:
            self.dealer_items.remove("SAW")
            self.sawed = True

        if live_rem > blank_rem:
            self.dealer_aim = "player"
            self._fire("dealer", "player", False)
        elif blank_rem > live_rem:
            self.dealer_aim = "dealer"
            self._fire("dealer", "dealer", False)
        else:
            tgt = random.choice(["player", "dealer"])
            self.dealer_aim = tgt
            self._fire("dealer", tgt, False)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.muzzle_t = max(0.0, self.muzzle_t - dt)
        self.hit_flash_t = max(0.0, self.hit_flash_t - dt)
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

        if self.load_anim_t > 0:
            self.load_anim_t = max(0.0, self.load_anim_t - dt)
            return

        if self.wait_t > 0:
            self.wait_t = max(0.0, self.wait_t - dt)
            return

        if self.turn == "dealer":
            self._dealer_ai_step()
        elif self.turn == "round_end" and self.auto_mode:
            if self.stage_idx < len(_STAGES) - 1:
                self.stage_idx += 1
            else:
                self.stage_idx = 0
            self._load_magazine(fresh_match=True)
            self.wait_t = 0.55
        elif self.turn == "player" and self.auto_mode:
            if self.items and random.random() < 0.35:
                self.sel_item = 0
                self._use_player_item()
                self.wait_t = 0.45
                return
            live_rem = sum(1 for s in self.shells if s)
            blank_rem = len(self.shells) - live_rem
            if self.known_top is not None:
                self.aim = "dealer" if self.known_top else "self"
            else:
                self.aim = "dealer" if live_rem >= blank_rem else "self"
            self._fire("player", self.aim, False)
            self.wait_t = 0.72

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        # Stage-tinted atmospheric cellar -> high stakes -> blood-red boss lighting
        st_r = self.stage_idx * 4
        bgs = [[[10 + st_r, 8, 16] if r == 0 else [8 + st_r, 7, 14 + min(12, r)] for _ in range(w)] for r in range(h)]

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

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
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

        pulse = 0.5 + 0.5 * math.sin(self.t * 6.0)
        mid = w // 2
        live_rem = sum(1 for s in self.shells if s)
        blank_rem = len(self.shells) - live_rem
        gun_dir = ("right" if self.aim == "dealer" else "left") if self.turn == "player" else ("left" if self.dealer_aim == "player" else "right")

        # Row 1: Center Tactical Banner
        b_txt = self.banner[: max(1, w - 4)]
        bx = max(1, (w - len(b_txt)) // 2)
        put_str(1, bx, b_txt, self.banner_rgb, max_x=w - 1)

        if h >= 12:
            # --- TALL CINEMATIC DUEL VIEWPORT (h = 12..20) ---
            use_big = h >= 16 and w >= 72
            you_art = _YOU_BIG if use_big else _YOU_MED
            dlr_art = _DEALER_BIG if use_big else _DEALER_MED
            art_h = len(you_art)
            art_w = len(you_art[0])
            top_r = 4 if h >= 18 else 3

            lx = 4 if w >= 76 else 2
            rx = w - art_w - (4 if w >= 76 else 2)

            # Ambient character glow halos
            you_col = (255, 95, 115) if (self.hit_side == "player" and self.hit_flash_t > 0) else ((255, 200, 82) if self.aim == "self" and self.turn == "player" else (92, 238, 255))
            dlr_eye_col = _lerp_rgb((220, 35, 55), (255, 110, 120), pulse if self.turn == "dealer" else pulse * 0.45)
            add_glow(top_r + art_h // 2, lx + art_w // 2, you_col, 3, 7, 0.22 if self.turn == "player" else 0.10)
            add_glow(top_r + 2, rx + art_w // 2, (255, 35, 65), 3, 8, 0.34 if self.turn == "dealer" else (0.18 + 0.08 * self.stage_idx))

            # Left: YOU Header + HP + Portrait (header strictly >= row 2!)
            y_hearts = ("♥" * self.player_hp) + ("·" * (self.max_hp - self.player_hp))
            put_str(top_r - 1, lx, f"YOU [{y_hearts}]", (110, 245, 255) if self.turn == "player" else (140, 155, 185))
            for hi, ch in enumerate(y_hearts):
                if ch == "♥":
                    put(top_r - 1, lx + 5 + hi, ch, (255, 78, 108), shake=False)
            for ri, line in enumerate(you_art):
                for ci, ch in enumerate(line):
                    if ch != " ":
                        c_fg = (255, 255, 255) if ch == "═" else you_col
                        put(top_r + ri, lx + ci, ch, c_fg)
            if self.player_cuffed and top_r + art_h < h - 3:
                put_str(top_r + art_h, lx, "[CUFFED!]", (255, 115, 145))
            elif self.turn == "player" and self.aim == "self" and top_r + art_h < h - 3:
                put_str(top_r + art_h, lx, "▲ SELF AIM", (255, 220, 95))

            # Right: DEALER Header + HP + Portrait with Glowing Red Eyes
            d_hearts = ("♥" * self.dealer_hp) + ("·" * (self.max_hp - self.dealer_hp))
            dh_lbl = f"DEALER [{d_hearts}]"
            dh_x = min(w - len(dh_lbl) - 1, rx)
            put_str(top_r - 1, dh_x, dh_lbl, (255, 115, 128) if self.turn == "dealer" else (165, 130, 148))
            for hi, ch in enumerate(d_hearts):
                if ch == "♥":
                    put(top_r - 1, dh_x + 8 + hi, ch, (255, 72, 102), shake=False)
            dlr_body_c = (255, 215, 195) if (self.hit_side == "dealer" and self.hit_flash_t > 0) else (195, 65, 85)
            for ri, line in enumerate(dlr_art):
                for ci, ch in enumerate(line):
                    if ch != " ":
                        c_fg = dlr_eye_col if ch == "◉" else ((255, 225, 180) if ch == "▲" else dlr_body_c)
                        put(top_r + ri, rx + ci, ch, c_fg)
            if self.dealer_cuffed and top_r + art_h < h - 3:
                put_str(top_r + art_h, rx, "[CUFFED!]", (210, 170, 255))
            elif self.turn == "player" and self.aim == "dealer" and top_r + art_h < h - 3:
                put_str(top_r + art_h, rx, "◀ TARGET", (255, 232, 95))
            if self.dealer_items and top_r + art_h + 1 < h - 3:
                di_s = "AI:" + "/".join(it[:3] for it in self.dealer_items[:3])
                put_str(top_r + art_h + 1, max(mid + 8, rx - 2), di_s, (165, 115, 135), max_x=w - 1)

            # Center: Large Detailed Double-Barrel Shotgun Sprite (visibly tilts LEFT/RIGHT!)
            gun_r = top_r + max(0, (art_h - 3) // 2)
            if gun_dir == "right":
                if self.sawed:
                    g_lines = ("▄▄▄████████═════▸", "████▀▀▀████═════▸", "▀▀      ╰─╯  [2x]")
                else:
                    g_lines = ("▄▄▄████████══════════▶", "████▀▀▀████══════════▶", "▀▀      ╰─╯           ")
            else:
                if self.sawed:
                    g_lines = ("◂═════████████▄▄▄", "◂═════████▀▀▀████", "[2x]  ╰─╯      ▀▀")
                else:
                    g_lines = ("◀══════════████████▄▄▄", "◀══════════████▀▀▀████", "           ╰─╯      ▀▀")

            gw = len(g_lines[0])
            gx0 = mid - gw // 2
            g_col = (255, 175, 72) if self.sawed else (210, 222, 240)
            stock_col = (145, 98, 62)
            for ri, gl in enumerate(g_lines):
                for ci, ch in enumerate(gl):
                    if ch != " ":
                        is_barrel = ch in ("═", "▶", "◀", "▸", "◂")
                        is_stock = (gun_dir == "right" and ci < 11) or (gun_dir == "left" and ci >= gw - 11)
                        c_fg = g_col if is_barrel else (stock_col if is_stock and ri < 2 else (145, 158, 185))
                        put(gun_r + ri, gx0 + ci, ch, c_fg)

            # Muzzle flash eruption at barrel tip!
            if self.muzzle_t > 0:
                mf = self.muzzle_t / 0.30
                mcol = (255, 195, 65) if self.muzzle_live else (95, 235, 255)
                tip_c = (gx0 + gw + 1) if self.muzzle_dir == "right" else (gx0 - 2)
                add_glow(gun_r, tip_c, mcol, 3, 9, 0.65 * mf)
                burst = "✦▓▒" if self.muzzle_dir == "right" else "▒▓✦"
                if not self.muzzle_live:
                    burst = "·°*"
                put_str(gun_r, tip_c if self.muzzle_dir == "right" else tip_c - 2, burst, (255, 250, 195) if self.muzzle_live else (145, 245, 255))

            # Shell Load Preview Animation OR Aim & Odds Strip below gun!
            info_r = gun_r + 3
            if self.load_anim_t > 0:
                shuf = self.load_anim_t < 0.42
                lbl = "SHUFFLING INTO CHAMBER..." if shuf else f"LOADING {self.init_live} LIVE / {self.init_blank} BLANK:"
                put_str(info_r, max(lx + 2, mid - len(lbl) // 2), lbl, (255, 232, 105), max_x=rx - 1)
                if info_r + 1 < h - 3:
                    shells_vis = self.shells if shuf else self.preview_shells
                    tray_w = len(shells_vis) * 4
                    tx0 = max(lx + 2, mid - tray_w // 2)
                    for si, is_live in enumerate(shells_vis):
                        sx = tx0 + si * 4
                        if shuf:
                            put_str(info_r + 1, sx, "[?]", (175, 185, 215), bg_override=(28, 28, 46))
                        elif is_live:
                            put_str(info_r + 1, sx, "[▮]", (255, 78, 98), bg_override=(58, 16, 26))
                        else:
                            put_str(info_r + 1, sx, "[▯]", (95, 235, 255), bg_override=(14, 38, 54))
            else:
                if self.turn == "player":
                    aim_s = "AIM: SELF (BLANK = EXTRA TURN!)" if self.aim == "self" else ("AIM: DEALER [2x SAWED!]" if self.sawed else "AIM: DEALER ([←/→] SWITCH)")
                    aim_c = (115, 242, 255) if self.aim == "self" else (255, 222, 95)
                elif self.turn == "dealer":
                    aim_s = "DEALER CALCULATING ODDS..."
                    aim_c = (255, 110, 130)
                else:
                    aim_s = f"POT {self.pot} CR READY · [Space] NEXT STAGE · [c] CASH OUT"
                    aim_c = (255, 238, 105)
                put_str(info_r, max(2, mid - len(aim_s) // 2), aim_s, aim_c, max_x=w - 2)
                if info_r + 1 < h - 3:
                    p_live = int(round((live_rem / max(1, len(self.shells))) * 100))
                    rem_s = f"CHAMBER: {live_rem} LIVE ({p_live}%) · {blank_rem} BLANK"
                    if self.known_top is not None:
                        rem_s += " · TOP=" + ("LIVE!" if self.known_top else "BLANK")
                    put_str(info_r + 1, max(2, mid - len(rem_s) // 2), rem_s, (255, 125, 140) if live_rem > blank_rem else (125, 210, 238), max_x=w - 2)

            # Framed Metallic Duel Table & Live Chamber Odds Box on tall viewports (h >= 16)
            tbl_top = max(top_r + art_h + 1, info_r + 2)
            tbl_bot = h - 4
            if tbl_bot - tbl_top >= 2:
                tw = min(w - 8, 62)
                tx0 = mid - tw // 2
                tbl_bg = (14, 15, 24)
                bdr_c = (68, 74, 106)
                put_str(tbl_top, tx0, "╭" + ("─" * (tw - 2)) + "╮", bdr_c, bg_override=tbl_bg)
                for tr in range(tbl_top + 1, tbl_bot):
                    put_str(tr, tx0, "│" + (" " * (tw - 2)) + "│", bdr_c, bg_override=tbl_bg)
                put_str(tbl_bot, tx0, "╰" + ("─" * (tw - 2)) + "╯", bdr_c, bg_override=tbl_bg)
                p_live = int(round((live_rem / max(1, len(self.shells))) * 100))
                bar_n = 12
                lf = int(round((p_live / 100.0) * bar_n))
                odds_s = f"LIVE RISK [{'█' * lf}{'░' * (bar_n - lf)}] {p_live:3d}%  ·  POT {self.pot} CR"
                put_str(tbl_top + 1, mid - len(odds_s) // 2, odds_s, (255, 115, 130) if p_live >= 50 else (115, 225, 245), bg_override=tbl_bg, max_x=tx0 + tw - 1)
                if tbl_bot - tbl_top >= 3:
                    # Visual chamber slots right on the iron table!
                    slots_w = len(self.shells) * 4
                    sx0 = mid - slots_w // 2
                    for si in range(len(self.shells)):
                        if si == 0 and self.known_top is not None:
                            tok = "[▮]" if self.known_top else "[▯]"
                            sc = (255, 80, 102) if self.known_top else (95, 238, 255)
                            sb = (58, 16, 26) if self.known_top else (14, 38, 54)
                        else:
                            tok = "[?]"
                            sc, sb = (165, 175, 208), (24, 24, 40)
                        put_str(tbl_top + 2, sx0 + si * 4, tok, sc, bg_override=sb, max_x=tx0 + tw - 1)

            # Bottom 4-Slot Tactical Inventory Rack (rows h-3 .. h-1)
            inv_r = h - 3
            if inv_r > info_r:
                # Stage progression pill line on h-3
                st_str = "  ".join(
                    (f"▸STG{s['stage']}:{s['pot']}CR◂" if i == self.stage_idx else f"STG{s['stage']}:{s['pot']}CR")
                    for i, s in enumerate(_STAGES)
                )
                put_str(inv_r, max(2, mid - len(st_str) // 2), st_str, (255, 210, 95), max_x=w - 2)
            slot_r = h - 2
            slot_w = 11 if w >= 72 else 9
            rack_w = 4 * (slot_w + 1) - 1
            ix0 = max(2, mid - rack_w // 2)
            for si in range(4):
                sx = ix0 + si * (slot_w + 1)
                if si < len(self.items):
                    it = self.items[si]
                    is_sel = si == self.sel_item and self.turn == "player"
                    fg_i = (255, 255, 255) if is_sel else _ITEM_RGB[it]
                    bg_i = (42, 62, 96) if is_sel else (20, 22, 38)
                    lbl = f"▸{si + 1}:{it}◂" if is_sel else f" {si + 1}:{it} "
                    lbl = lbl[:slot_w].center(slot_w)
                    put_str(slot_r, sx, lbl, fg_i, bg_override=bg_i, max_x=w - 1)
                else:
                    lbl = f" {si + 1}:--- ".center(slot_w)[:slot_w]
                    put_str(slot_r, sx, lbl, (62, 70, 96), bg_override=(14, 15, 26), max_x=w - 1)
            # Item help hint on h-1
            if self.items:
                cur_it = self.items[min(self.sel_item, len(self.items) - 1)]
                hint = f"[↑] USE {cur_it}: {_ITEM_DESC[cur_it]}  ·  [↓] NEXT ITEM"
                hcol = _ITEM_RGB[cur_it]
            else:
                hint = "INVENTORY EMPTY · REFILLS NEXT MAGAZINE"
                hcol = (105, 118, 150)
            put_str(h - 1, max(2, mid - len(hint) // 2), hint, hcol, max_x=w - 2)
        else:
            # --- COMPACT MODE (h = 7..11) ---
            lx = 3
            you_hearts = ("♥" * self.player_hp) + ("·" * (self.max_hp - self.player_hp))
            put_str(2, lx, f"YOU [{you_hearts}]", (85, 240, 255) if self.turn == "player" else (130, 145, 175))
            for ri, art in enumerate(["  ▄█▄  ", " ▀▛█▜▀ "]):
                for i, ch in enumerate(art):
                    if ch != " ":
                        put(3 + ri, lx + i, ch, (95, 240, 255) if self.aim != "self" else (255, 195, 75))
            if self.items:
                cur_it = self.items[min(self.sel_item, len(self.items) - 1)]
                put_str(5, lx, f"[↑]{cur_it}({len(self.items)})", _ITEM_RGB[cur_it], max_x=mid - 4)
            else:
                put_str(5, lx, "[↑] EMPTY", (75, 85, 115), max_x=mid - 4)

            rx = max(lx + 30, w - 16)
            dlr_hearts = ("♥" * self.dealer_hp) + ("·" * (self.max_hp - self.dealer_hp))
            put_str(2, rx, f"DLR [{dlr_hearts}]", (255, 110, 120) if self.turn == "dealer" else (155, 130, 145), max_x=w - 1)
            for ri, art in enumerate(["  ◢◉◣  ", " ▄███▄ "]):
                for i, ch in enumerate(art):
                    if ch != " ":
                        put(3 + ri, rx + 2 + i, ch, (255, 85, 105))
            if self.dealer_cuffed:
                put_str(5, rx, "[CUFFED]", (210, 170, 255), max_x=w - 1)
            elif self.turn == "player" and self.aim == "dealer":
                put_str(5, rx + 1, "◀ TARGET", (255, 225, 85), max_x=w - 1)

            if self.muzzle_t > 0:
                mf = self.muzzle_t / 0.30
                add_glow(3, mid, (255, 185, 55) if self.muzzle_live else (95, 225, 255), 2, 7, 0.55 * mf)
            gun = "═══╦━━▶" if gun_dir == "right" else "◀━━╦═══"
            put_str(3, mid - len(gun) // 2, gun, (255, 165, 65) if self.sawed else (215, 225, 240))
            if self.load_anim_t > 0:
                s_lbl = f"LOAD: {self.init_live}L / {self.init_blank}B"
            elif self.aim == "self" and self.turn == "player":
                s_lbl = "AIM: SELF (+1 TURN)"
            else:
                s_lbl = "AIM: DEALER" + (" [2x]" if self.sawed else "")
            put_str(4, max(lx + 9, mid - len(s_lbl) // 2), s_lbl, (255, 220, 95) if self.aim == "dealer" else (115, 240, 255), max_x=rx - 1)
            rem_lbl = f"STG{self.stage_idx + 1} · {live_rem}L/{blank_rem}B"
            put_str(5, max(lx + 11, mid - len(rem_lbl) // 2), rem_lbl, (215, 125, 135) if live_rem > blank_rem else (130, 200, 225), max_x=rx - 1)

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        cfg = self._stage_cfg()
        left_h = f"STAGE {cfg['stage']}/3 · POT {self.pot} CR" if not self.auto_mode else f"AUTO DEMO · STAGE {cfg['stage']}/3"
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(1, w - len(right_h) - 1)
        put_str(0, 1, left_h, (255, 195, 85) if not self.auto_mode else (105, 210, 245), max_x=max(2, rhx - 1))
        put_str(0, rhx, right_h, (255, 235, 110), max_x=w)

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

        # Bottom shell tube visual bar
        tube = []
        for idx in range(len(self.shells)):
            if idx == 0 and self.known_top is not None:
                tube.append(("▮", (255, 65, 85) if self.known_top else (95, 235, 255)))
            else:
                tube.append(("▯", (155, 165, 195)))
        if not use_color:
            s = (f" CHAMBER: {' '.join(c for c, _ in tube)}  ({live_rem}L/{blank_rem}B · STG {cfg['stage']}/3)").ljust(w)[:w]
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
                bar_cells[pos] = (ch, col, (26, 18, 34))
                bar_cells[pos + 1] = (" ", col, (11, 10, 18))
                pos += 2
        tail = f"  {live_rem} LIVE / {blank_rem} BLANK · {cfg['tag']} "
        t_pos = max(pos + 1, w - len(tail) - 1)
        for i, ch in enumerate(tail):
            if t_pos + i < w:
                bar_cells[t_pos + i] = (ch, (235, 185, 105), (18, 14, 24))
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in bar_cells:
            if fg != cur_fg or bg != cur_bg:
                out.append(
                    f"\x1b[38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])};"
                    f"48;2;{_clamp(bg[0])};{_clamp(bg[1])};{_clamp(bg[2])}m"
                )
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
