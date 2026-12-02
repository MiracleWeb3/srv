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


_GLADIATORS = (
    {
        "name": "BERSERK",
        "trait": "RAGE",
        "rgb": (255, 95, 75),
        "hp": 106,
        "atk": (13, 21),
        "cd": 0.74,
        "crit": 0.22,
        "block": 0.08,
        "style": "rage",
        "art_l": (" ╲◉╱ ", "═▛█▜═", " ╱ ╲ "),
        "art_r": (" ╲◉╱ ", "═▛█▜═", " ╱ ╲ "),
        "big_l": (
            "  ╲▄◉▄╱  ",
            " ╱▟███▙╲ ",
            "═╬█████╬▶",
            "  ▐█▀█▌  ",
            "  ╱   ╲  ",
        ),
        "big_r": (
            "  ╲▄◉▄╱  ",
            " ╱▟███▙╲ ",
            "◀╬█████╬═",
            "  ▐█▀█▌  ",
            "  ╱   ╲  ",
        ),
    },
    {
        "name": "CRYOMANCER",
        "trait": "FROST",
        "rgb": (85, 235, 255),
        "hp": 104,
        "atk": (13, 21),
        "cd": 0.74,
        "crit": 0.24,
        "block": 0.14,
        "style": "frost",
        "art_l": (" ◢✦◣ ", " ▟█▙═", " ╱║╲ "),
        "art_r": (" ◢✦◣ ", "═▟█▙ ", " ╱║╲ "),
        "big_l": (
            "   ◢✦◣   ",
            "  ▟███▙  ",
            "  ▐███▌═✦",
            "  ▟█║█▙  ",
            "  ╱ ║ ╲  ",
        ),
        "big_r": (
            "   ◢✦◣   ",
            "  ▟███▙  ",
            "✦═▐███▌  ",
            "  ▟█║█▙  ",
            "  ╱ ║ ╲  ",
        ),
    },
    {
        "name": "ASSASSIN",
        "trait": "CRIT",
        "rgb": (205, 115, 255),
        "hp": 100,
        "atk": (12, 18),
        "cd": 0.56,
        "crit": 0.32,
        "block": 0.18,
        "style": "shadow",
        "art_l": (" ▄◈▄ ", " ▐█▌╲", " ╱ ╲ "),
        "art_r": (" ▄◈▄ ", "╱▐█▌ ", " ╱ ╲ "),
        "big_l": (
            "   ▄◈▄   ",
            "  ╱███╲  ",
            "  ▐███▌─»",
            "  ╱▐█▌╲  ",
            " ╱     ╲ ",
        ),
        "big_r": (
            "   ▄◈▄   ",
            "  ╱███╲  ",
            "«─▐███▌  ",
            "  ╱▐█▌╲  ",
            " ╱     ╲ ",
        ),
    },
    {
        "name": "TITAN",
        "trait": "ARMOR",
        "rgb": (255, 215, 85),
        "hp": 132,
        "atk": (12, 19),
        "cd": 0.80,
        "crit": 0.16,
        "block": 0.26,
        "style": "armor",
        "art_l": ("▄███▄", "▓███▌", " ▌ ▐ "),
        "art_r": ("▄███▄", "▐███▓", " ▌ ▐ "),
        "big_l": (
            "  ▄███▄  ",
            " ▓█████▓ ",
            " ▓█████║▌",
            "  ██▀██  ",
            "  █▌ ▐█  ",
        ),
        "big_r": (
            "  ▄███▄  ",
            " ▓█████▓ ",
            "▐║█████▓ ",
            "  ██▀██  ",
            "  █▌ ▐█  ",
        ),
    },
)


def _sim_matchup_prob(f0, f1, runs=120):
    """Fast headless Monte Carlo matchup evaluator for authentic bookmaker implied odds."""
    wins0 = 0
    for _ in range(runs):
        hp0, hp1 = float(f0["max_hp"]), float(f1["max_hp"])
        t0, t1 = f0["cd"] * random.uniform(0.6, 1.0), f1["cd"] * random.uniform(0.6, 1.0)
        ch0, ch1 = 0.0, 0.0
        for _ in range(60):
            if t0 <= t1:
                dt = t0
                t1 -= dt
                ch0 = max(0.0, ch0 - dt)
                ch1 = max(0.0, ch1 - dt)
                t0 = f0["cd"] * (1.30 if ch0 > 0 else 1.0)
                dmg = random.randint(f0["atk"][0], f0["atk"][1])
                if f0["style"] == "rage" and hp0 < f0["max_hp"] * 0.45:
                    dmg = int(dmg * 1.35)
                if random.random() < f0["crit"]:
                    dmg = int(dmg * 1.75)
                if random.random() < f1["block"]:
                    dmg = int(dmg * 0.35)
                if f0["style"] == "frost":
                    ch1 = 1.2
                hp1 -= max(1, dmg)
                if hp1 <= 0:
                    wins0 += 1
                    break
            else:
                dt = t1
                t0 -= dt
                ch0 = max(0.0, ch0 - dt)
                ch1 = max(0.0, ch1 - dt)
                t1 = f1["cd"] * (1.30 if ch1 > 0 else 1.0)
                dmg = random.randint(f1["atk"][0], f1["atk"][1])
                if f1["style"] == "rage" and hp1 < f1["max_hp"] * 0.45:
                    dmg = int(dmg * 1.35)
                if random.random() < f1["crit"]:
                    dmg = int(dmg * 1.75)
                if random.random() < f0["block"]:
                    dmg = int(dmg * 0.35)
                if f1["style"] == "frost":
                    ch0 = 1.2
                hp0 -= max(1, dmg)
                if hp0 <= 0:
                    break
    return max(0.16, min(0.84, wins0 / float(runs)))


class Game:
    TITLE = "TTY GLADIATOR ARENA"
    CONTROLS = "[←/→] Боец · [Space] Ставка/Бой · [↑/↓] Сумма · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales: compact 3-row duel at h=7, large 5-row Colosseum + combat log at h>=14!
        self.sfx = sfx

        self.bankroll = 1000
        self.bet_tiers = (50, 100, 250, 500)
        self.bet_idx = 1
        self.best = 1000
        self.score = 1000.0

        self.bout_num = 0
        self.fighters = []
        self.odds = [1.90, 1.90]
        self.win_probs = [0.50, 0.50]
        self.pick = 0
        self.backed = None
        self.active_bet = 0
        self.state = "BETTING"  # BETTING | FIGHTING | DONE
        self.state_t = 0.0
        self.winner = None
        self.log_txt = "[←/→] PICK GLADIATOR · [Space] BET & FIGHT!"
        self.log_rgb = (130, 225, 250)
        self.combat_log = []  # [(txt, rgb)]

        self.projectiles = []
        self.slashes = []
        self.popups = []

        self.hitstop_t = 0.0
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

        self._new_bout(auto_start=True)

    def _stage_layout(self):
        # Dynamic Colosseum stage geometry!
        if self.h >= 14:
            use_big = True
            stage_top = 4
            stage_h = 5
            floor_r = stage_top + stage_h
            log_top = floor_r + 1
            mid_y = stage_top + 2
        elif self.h >= 10:
            use_big = False
            stage_top = 4
            stage_h = 3
            floor_r = stage_top + stage_h
            log_top = floor_r + 1
            mid_y = stage_top + 1
        else:
            use_big = False
            stage_top = 3
            stage_h = 3
            floor_r = None
            log_top = self.h - 1
            mid_y = 4
        return use_big, stage_top, stage_h, floor_r, log_top, mid_y

    def _make_fighter(self, spec):
        form = random.uniform(0.94, 1.07)
        max_hp = int(round(spec["hp"] * form))
        return {
            "name": spec["name"],
            "trait": spec["trait"],
            "rgb": spec["rgb"],
            "max_hp": max_hp,
            "hp": max_hp,
            "atk": (int(round(spec["atk"][0] * form)), int(round(spec["atk"][1] * form))),
            "cd": spec["cd"],
            "cd_t": spec["cd"] * random.uniform(0.45, 0.85),
            "crit": spec["crit"],
            "block": spec["block"],
            "style": spec["style"],
            "art_l": spec["art_l"],
            "art_r": spec["art_r"],
            "big_l": spec["big_l"],
            "big_r": spec["big_r"],
            "lunge": 0.0,
            "flash": 0.0,
            "chill": 0.0,
        }

    def _push_log(self, txt, rgb):
        self.log_txt = txt
        self.log_rgb = rgb
        self.combat_log.insert(0, (txt, rgb))
        self.combat_log = self.combat_log[:8]

    def _new_bout(self, auto_start=False):
        self.bout_num += 1
        a, b = random.sample(_GLADIATORS, 2)
        f0 = self._make_fighter(a)
        f1 = self._make_fighter(b)
        self.fighters = [f0, f1]
        p0 = _sim_matchup_prob(f0, f1, runs=120)
        p1 = 1.0 - p0
        self.win_probs = [p0, p1]
        self.odds = [
            max(1.12, round(0.96 / p0, 2)),
            max(1.12, round(0.96 / p1, 2)),
        ]
        self.backed = None
        self.active_bet = 0
        self.winner = None
        self.projectiles.clear()
        self.slashes.clear()
        self.popups.clear()
        self.combat_log.clear()
        self.state = "BETTING"
        self.state_t = 0.0
        self._push_log(
            f"BOUT #{self.bout_num}: {f0['name']} ({self.odds[0]:.2f}x) vs {f1['name']} ({self.odds[1]:.2f}x)",
            (255, 230, 105),
        )
        if auto_start:
            self.pick = random.randint(0, 1)
            self._start_fight(from_user=False)

    def _sparks(self, x, y, count, rgb0, rgb1=(245, 45, 70)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-16.0, 16.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.90, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self._new_bout(auto_start=False)

    def _start_fight(self, from_user=False):
        if self.state != "BETTING":
            return
        bet = self.bet_tiers[self.bet_idx]
        if self.bankroll < bet:
            self.bankroll = 1000
        self.active_bet = min(self.bankroll, bet)
        self.bankroll -= self.active_bet
        self.backed = self.pick
        self.state = "FIGHTING"
        self.state_t = 0.0
        fn = self.fighters[self.backed]["name"]
        self._push_log(f"FIGHT! BACKING {fn} @ {self.odds[self.backed]:.2f}x!", self.fighters[self.backed]["rgb"])
        if from_user:
            self.sfx.play("boost")

    def on_key(self, action):
        self._take_control()
        if self.state == "DONE":
            if action in ("action", "slow"):
                self._new_bout(auto_start=False)
                self.sfx.play("select")
            elif action in ("left", "right"):
                self.pick = 0 if action == "left" else 1
                self.sfx.play("select")
            return
        if self.state == "BETTING":
            if action == "left":
                self.pick = 0
                self.sfx.play("select")
            elif action == "right":
                self.pick = 1
                self.sfx.play("select")
            elif action == "jump":
                self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
                self.sfx.play("select")
            elif action == "down":
                self.bet_idx = max(0, self.bet_idx - 1)
                self.sfx.play("select")
            elif action in ("action", "slow"):
                self._start_fight(from_user=True)

    def _resolve_attack(self, atk_i, download_done):
        def_i = 1 - atk_i
        att = self.fighters[atk_i]
        dfn = self.fighters[def_i]
        att["lunge"] = 1.0

        dmg = random.randint(att["atk"][0], att["atk"][1])
        is_rage = att["style"] == "rage" and att["hp"] < att["max_hp"] * 0.45
        if is_rage:
            dmg = int(dmg * 1.35)
        is_crit = random.random() < att["crit"]
        if is_crit:
            dmg = int(dmg * 1.75)
        is_block = random.random() < dfn["block"]
        if is_block:
            dmg = max(2, int(dmg * 0.35))
        if att["style"] == "frost":
            dfn["chill"] = 1.4

        dfn["hp"] = max(0, dfn["hp"] - dmg)
        dfn["flash"] = 0.22

        _, _, _, _, _, mid_y = self._stage_layout()
        mid_x = self.w // 2
        offset = max(12, min(26, self.w // 4))
        tgt_x = (mid_x + offset) if def_i == 1 else (mid_x - offset)
        src_x = (mid_x - offset + 4) if atk_i == 0 else (mid_x + offset - 4)

        if att["style"] == "frost":
            vx = 52.0 if atk_i == 0 else -52.0
            self.projectiles.append([float(src_x), float(mid_y), vx, "✦", (105, 245, 255), atk_i])
            if not self.auto_mode:
                self.sfx.play("laser")
        elif att["style"] == "shadow":
            vx = 60.0 if atk_i == 0 else -60.0
            self.projectiles.append([float(src_x), float(mid_y - 0.3), vx, "»" if atk_i == 0 else "«", (225, 135, 255), atk_i])
            if not self.auto_mode:
                self.sfx.play("slash")
        else:
            s_ch = "╲" if atk_i == 0 else "╱"
            self.slashes.append([mid_x + (3 if atk_i == 0 else -3), mid_y, 0.24, 0.24, s_ch, att["rgb"]])
            if not self.auto_mode:
                self.sfx.play("deflect" if is_block else "slash")

        ts = f"[{self.state_t:04.1f}s]"
        if is_block:
            self._sparks(tgt_x, mid_y, 10, (255, 240, 145), (145, 185, 255))
            self._popup(tgt_x, mid_y - 1.2, f"BLOCK -{dmg}", (165, 215, 255))
            self._push_log(f"{ts} {dfn['name']} PARRIES {att['name']}! (-{dmg} HP)", (165, 215, 255))
        elif is_crit:
            self.hitstop_t = 0.048
            self.shake_t = 0.25
            self.shake_mag = 1.6
            self._sparks(tgt_x, mid_y, 20, (255, 248, 165), att["rgb"])
            self._popup(tgt_x, mid_y - 1.4, f"CRIT -{dmg}!", (255, 235, 95))
            self._push_log(f"{ts} CRITICAL! {att['name']} SLAMS {dfn['name']} FOR {dmg} DMG!", (255, 235, 95))
        else:
            self._sparks(tgt_x, mid_y, 11, (255, 225, 155), att["rgb"])
            self._popup(tgt_x, mid_y - 1.0, f"-{dmg}", att["rgb"])
            tag = " [RAGE]" if is_rage else (" [CHILL]" if att["style"] == "frost" else "")
            self._push_log(f"{ts} {att['name']} HITS {dfn['name']} FOR {dmg} DMG{tag}", att["rgb"])

        if dfn["hp"] <= 0:
            self.state = "DONE"
            self.state_t = 0.0
            self.winner = atk_i
            self.hitstop_t = 0.06
            self.shake_t = 0.30
            self.shake_mag = 1.7
            self._sparks(tgt_x, mid_y, 26, (255, 245, 160), (255, 45, 75))
            if self.backed == atk_i:
                payout = int(round(self.active_bet * self.odds[atk_i]))
                profit = payout - self.active_bet
                self.bankroll += payout
                self.score = float(self.bankroll)
                self.border_flash = 0.34
                self.border_flash_col = 226
                self._push_log(f"KO! {att['name']} WINS! +{profit} CR · [Space] NEXT BOUT", (120, 255, 165))
                if not self.auto_mode:
                    self.best = max(self.best, self.bankroll)
                    self.sfx.play("win")
            else:
                self.score = float(self.bankroll)
                self.border_flash = 0.26
                self.border_flash_col = 196
                self._push_log(f"KO! {att['name']} WINS ({self.odds[atk_i]:.2f}x) · [Space] NEXT", (255, 95, 115))
                if not self.auto_mode:
                    self.sfx.play("crash")
                    if download_done and self.bankroll < self.bet_tiers[0]:
                        self.crashed_after_done = True

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.state_t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        for f in self.fighters:
            f["lunge"] = max(0.0, f["lunge"] - dt * 4.5)
            f["flash"] = max(0.0, f["flash"] - dt)
            f["chill"] = max(0.0, f["chill"] - dt)

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.projectiles = [
            [p[0] + p[2] * dt, p[1], p[2], p[3], p[4], p[5]]
            for p in self.projectiles if 6 <= p[0] <= self.w - 7
        ]
        self.slashes = [
            [s[0], s[1], s[2] - dt, s[3], s[4], s[5]]
            for s in self.slashes if s[2] - dt > 0
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.1, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.state == "BETTING":
            if self.auto_mode and self.state_t >= 1.1:
                self.pick = random.randint(0, 1)
                self._start_fight(from_user=False)
            return
        if self.state == "DONE":
            if self.auto_mode and self.state_t >= 1.9:
                self._new_bout(auto_start=True)
            return

        for idx, f in enumerate(self.fighters):
            slow_mult = 0.76 if f["chill"] > 0.0 else 1.0
            f["cd_t"] -= dt * slow_mult
            if f["cd_t"] <= 0.0:
                f["cd_t"] = f["cd"] * random.uniform(0.88, 1.12)
                self._resolve_attack(idx, download_done)
                if self.state != "FIGHTING":
                    break

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[10, 9, 19] if r == 0 else [8, 8, 15 + min(10, r)] for _ in range(w)] for r in range(h)]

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
                    bgs[r][c] = list(bg_override)

        use_big, stage_top, stage_h, floor_r, log_top, mid_y = self._stage_layout()
        f0, f1 = self.fighters[0], self.fighters[1]
        mid = w // 2
        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)

        # Row 1: Fighter names, traits & Bookmaker implied odds
        l_sel = (self.pick == 0 and self.state == "BETTING") or self.backed == 0
        r_sel = (self.pick == 1 and self.state == "BETTING") or self.backed == 1
        t0 = f"[{f0['trait']}] " if w >= 72 else ""
        t1 = f" [{f1['trait']}]" if w >= 72 else ""
        l_hdr = f"{'▸' if l_sel else ' '}{f0['name']} {t0}({self.odds[0]:.2f}x)"
        r_hdr = f"({self.odds[1]:.2f}x){t1} {f1['name']}{'◂' if r_sel else ' '}"
        lc = _lerp_rgb(f0["rgb"], (255, 255, 255), 0.35 * pulse) if l_sel else f0["rgb"]
        rc = _lerp_rgb(f1["rgb"], (255, 255, 255), 0.35 * pulse) if r_sel else f1["rgb"]
        for i, ch in enumerate(l_hdr):
            put(1, 1 + i, ch, lc, shake=False)
        for i, ch in enumerate(r_hdr):
            put(1, w - 1 - len(r_hdr) + i, ch, rc, shake=False)
        for i, ch in enumerate("VS"):
            put(1, mid - 1 + i, ch, (255, 225, 110), shake=False)

        # Row 2: Wide live RGB HP Bars
        bar_len = max(10, min(28, mid - 11))
        for side, f in ((0, f0), (1, f1)):
            ratio = max(0.0, min(1.0, f["hp"] / float(max(1, f["max_hp"]))))
            filled = int(round(ratio * bar_len))
            hp_col = (
                _lerp_rgb((255, 65, 85), (255, 210, 65), ratio * 2.0)
                if ratio < 0.5
                else _lerp_rgb((255, 210, 65), (95, 250, 155), (ratio - 0.5) * 2.0)
            )
            num_s = f"{f['hp']}/{f['max_hp']}" if w >= 74 else f"{f['hp']:3d}"
            if side == 0:
                x0 = 2
                for bi in range(bar_len):
                    put(2, x0 + bi, "█" if bi < filled else "░", hp_col if bi < filled else (48, 56, 82), shake=False)
                for ni, ch in enumerate(num_s):
                    put(2, x0 + bar_len + 1 + ni, ch, hp_col, shake=False)
            else:
                x1 = w - 2 - bar_len
                for ni, ch in enumerate(num_s):
                    put(2, x1 - len(num_s) - 1 + ni, ch, hp_col, shake=False)
                for bi in range(bar_len):
                    is_f = (bar_len - 1 - bi) < filled
                    put(2, x1 + bi, "█" if is_f else "░", hp_col if is_f else (48, 56, 82), shake=False)

        # Row 3 (Expanded h >= 10): Attack Cooldown Charge Gauges + Status Tags!
        if stage_top >= 4:
            cd_len = max(8, min(16, bar_len - 2))
            for side, f in ((0, f0), (1, f1)):
                prog = 1.0 - max(0.0, min(1.0, f["cd_t"] / max(0.1, f["cd"])))
                cf = int(round(prog * cd_len))
                st = "CHILL" if f["chill"] > 0 else ("RAGE!" if f["style"] == "rage" and f["hp"] < f["max_hp"] * 0.45 else "READY")
                st_c = (95, 235, 255) if st == "CHILL" else ((255, 95, 85) if st == "RAGE!" else (130, 150, 185))
                if side == 0:
                    s_txt = f"ATK {'▓' * cf}{'░' * (cd_len - cf)} {st}"
                    for i, ch in enumerate(s_txt):
                        put(3, 2 + i, ch, f["rgb"] if ch == "▓" else st_c, shake=False)
                else:
                    s_txt = f"{st} {'░' * (cd_len - cf)}{'▓' * cf} ATK"
                    x1 = w - 2 - len(s_txt)
                    for i, ch in enumerate(s_txt):
                        put(3, x1 + i, ch, f["rgb"] if ch == "▓" else st_c, shake=False)

        # Colosseum Side Pillars & Floor (h >= 10)
        if floor_r is not None:
            for r in range(stage_top, floor_r):
                put(r, 1, "║", (48, 56, 86), shake=False)
                put(r, w - 2, "║", (48, 56, 86), shake=False)
            for c in range(1, w - 1):
                ch = "╩" if c in (1, w - 2) else ("═" if c % 4 != 0 else "╬")
                put(floor_r, c, ch, (64, 76, 114), shake=False)

        # Animated Multi-Row ASCII Gladiators (3-row compact or 5-row COLOSSEUM!)
        spr_w = 9 if use_big else 5
        offset = max(12, min(26, w // 4))
        l_x = int(round(max(3, mid - offset - spr_w // 2) + f0["lunge"] * 7.0))
        r_x = int(round(min(w - spr_w - 3, mid + offset - spr_w // 2) - f1["lunge"] * 7.0))
        for side, f, fx in ((0, f0, l_x), (1, f1, r_x)):
            if f["hp"] <= 0:
                ko_s = " ✕_▄▄▄_✕ " if use_big else "✕_▄_✕"
                for i, ch in enumerate(ko_s):
                    put(stage_top + stage_h - 1, fx + i, ch, (150, 55, 72))
                continue
            base_c = f["rgb"]
            if f["flash"] > 0.0:
                base_c = (255, 255, 255)
            elif f["chill"] > 0.0:
                base_c = _lerp_rgb(base_c, (95, 235, 255), 0.55)
            add_glow(mid_y, fx + spr_w // 2, base_c, 2 if use_big else 1, 5 if use_big else 4, 0.36 if (self.backed == side or f["lunge"] > 0.2) else 0.18)
            if use_big:
                art = f["big_l"] if side == 0 else f["big_r"]
            else:
                art = f["art_l"] if side == 0 else f["art_r"]
            for ri, line in enumerate(art):
                draw_r = stage_top + ri
                if floor_r is not None and draw_r + sh_y >= floor_r:
                    draw_r = floor_r - 1 - sh_y
                for ci, ch in enumerate(line):
                    if ch != " ":
                        put(draw_r, fx + ci, ch, base_c)

        # Glowing projectiles & slashes in center arena
        for px, py, vx, ch, rgb, _ in self.projectiles:
            ri, ci = max(stage_top, min(stage_top + stage_h - 1, int(round(py)))), int(round(px))
            add_glow(ri, ci, rgb, 1, 4, 0.48)
            put(ri, ci, ch, (255, 255, 255))
            tail = "═" if abs(vx) < 55 else "─"
            put(ri, ci + (-1 if vx > 0 else 1), tail, rgb)
            put(ri, ci + (-2 if vx > 0 else 2), "·", rgb)
        for sx, sy, ttl, mttl, ch, rgb in self.slashes:
            f_s = ttl / max(0.01, mttl)
            add_glow(sy, sx, rgb, 2, 5, 0.52 * f_s)
            sc = _lerp_rgb(rgb, (255, 255, 255), f_s)
            put(sy - 1, sx - 1, ch, sc)
            put(sy, sx, "✦", (255, 255, 255))
            put(sy + 1, sx + 1, ch, sc)
            if use_big:
                put(sy - 2, sx - 2, ch, rgb)
                put(sy + 2, sx + 2, ch, rgb)

        # Combat Log / Bookmaker Scout Report Area!
        if floor_r is None:
            # Compact 7-row: single line on row 6
            if self.state == "BETTING":
                cur_bet = self.bet_tiers[self.bet_idx]
                sel_f = self.fighters[self.pick]
                msg = f"BACK {sel_f['name']} ({self.odds[self.pick]:.2f}x) · BET {cur_bet} CR [↑/↓] · [Space] FIGHT!"
                msg_c = (255, 235, 105)
            else:
                msg = self.log_txt
                msg_c = self.log_rgb
            mx0 = max(1, (w - len(msg)) // 2)
            for i, ch in enumerate(msg[: w - 2]):
                put(log_top, mx0 + i, ch, msg_c, shake=False)
        else:
            # Tall viewport: multi-line combat log + Bookmaker Monte Carlo Scout Report!
            if self.state == "BETTING":
                cur_bet = self.bet_tiers[self.bet_idx]
                sel_f = self.fighters[self.pick]
                prompt = f"▸ BACK {sel_f['name']} ({self.odds[self.pick]:.2f}x) · BET {cur_bet} CR [↑/↓] · [Space] LOCK & FIGHT! ◂"
                px_p = max(1, (w - len(prompt)) // 2)
                for i, ch in enumerate(prompt[: w - 2]):
                    put(log_top, px_p + i, ch, (255, 235, 105), shake=False)
                scout_lines = [
                    (f"BOOKMAKER 120-SIM SCOUT:  {f0['name']} {self.win_probs[0]*100:4.1f}%  vs  {f1['name']} {self.win_probs[1]*100:4.1f}%  (4% VIG)", (125, 215, 250)),
                    (f"ATK {f0['atk'][0]}-{f0['atk'][1]}  CRIT {int(f0['crit']*100)}%  BLK {int(f0['block']*100)}%   │   ATK {f1['atk'][0]}-{f1['atk'][1]}  CRIT {int(f1['crit']*100)}%  BLK {int(f1['block']*100)}%", (165, 185, 220)),
                ]
                for si, (stxt, scol) in enumerate(scout_lines):
                    if log_top + 1 + si < h:
                        sx = max(1, (w - len(stxt)) // 2)
                        for i, ch in enumerate(stxt[: w - 2]):
                            put(log_top + 1 + si, sx + i, ch, scol, shake=False)
            else:
                avail = max(1, h - log_top)
                for li, (ltxt, lrgb) in enumerate(self.combat_log[:avail]):
                    rr = log_top + li
                    fade = 1.0 if li == 0 else max(0.38, 1.0 - li * 0.16)
                    col = _lerp_rgb((35, 42, 68), lrgb, fade)
                    prefix = "▸ " if li == 0 else "  "
                    full = (prefix + ltxt)[: w - 2]
                    for i, ch in enumerate(full):
                        put(rr, 1 + i, ch, col, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"ARENA BOUT #{self.bout_num} · 4% VIG" if not self.auto_mode else "AUTO DEMO · GLADIATOR ARENA"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (120, 225, 250), shake=False)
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

        # Bottom arena HP tug-of-war balance bar
        tot_hp = max(1, f0["hp"] + f1["hp"])
        l_cols = int(round((f0["hp"] / float(tot_hp)) * w))
        rail = []
        for i in range(w):
            c = f0["rgb"] if i < l_cols else f1["rgb"]
            rail.append(("━", c, (c[0] // 5, c[1] // 5, c[2] // 5)))

        if not use_color:
            rows.append("".join(ch for ch, _, _ in rail))
            return rows
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in rail:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
