import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _mix(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


DEFAULT_THEME = {
    "key": "clockwork",
    "name": "ALCHEMICAL SLOT-VAULT",
    "bg": (11, 10, 17),
    "bg2": (19, 16, 26),
    "panel": (24, 21, 32),
    "border": (132, 102, 58),
    "text": (244, 236, 220),
    "muted": (146, 136, 152),
    "accent": (238, 190, 82),
    "accent2": (108, 224, 242),
    "good": (94, 236, 164),
    "warn": (250, 186, 76),
    "bad": (244, 78, 104),
    "gold": (255, 224, 102),
}

# Symbol catalog: id -> (glyph, big_icon, name, base_val, color_key, desc)
# Strictly width-1 safe ASCII/Unicode glyphs!
SYMBOLS = {
    "K": ("K", "╭K═╤", "KEY",    2,  "gold",    "Opens ▣ +50"),
    "B": ("▣", "╔▣═╗", "CHEST",  3,  "warn",    "+50 w/ Key K"),
    "C": ("C", "▲C▲ ", "CAT",    3,  "accent2", "Drinks M +25"),
    "M": ("M", "▐M▌ ", "MILK",   2,  "text",    "+25 w/ Cat C"),
    "S": ("★", "✦★✦ ", "SUN",    4,  "gold",    "x2 adj ✦ Flwr"),
    "F": ("✦", "✧✦✧ ", "FLOWER", 5,  "bad",     "x2 per adj ★"),
    "O": ("◉", "◎◉◎ ", "COIN",   10, "gold",    "Flat +10 CR"),
    "G": ("◆", "◢◆◣ ", "GEM",    8,  "good",    "+4 per adj ◆"),
    ".": ("·", " ·  ", "EMPTY",  0,  "muted",   "Empty slot"),
}

SHOP_POOL = ["K", "B", "C", "M", "S", "F", "O", "G"]
RELIC_POOL = [
    ("COG",    "BRASS COG",    "+4 CR EVERY SPIN",    "gold"),
    ("LOCK",   "MASTER PICK",  "K+▣ GIVES +20 EXTRA", "warn"),
    ("SAUCER", "SILVER BOWL",  "C+M GIVES +15 EXTRA", "accent2"),
    ("PRISM",  "SOLAR PRISM",  "★ BOOSTS +6 EXTRA",   "gold"),
    ("LOUPE",  "JEWEL LOUPE",  "◆ ADJ GIVES +3 MORE", "good"),
    ("MINT",   "VAULT PRESS",  "◉ COINS GIVE +4 MORE","accent"),
]

GRID_R, GRID_C = 4, 5


class Game:
    V2_KEYS = True
    TITLE = "SYMBOLIC DEBT"
    CONTROLS = "[Space/Enter] Крутить/Взять · [←/→ или 1-3] Драфт · [↓/c] Пропуск · [↑/e] Удалить · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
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

        self.coins = 20
        self.total_earned = 0
        self.rent_num = 1
        self.rent_due = 80
        self.spins_left = 5
        self.rem_tokens = 1
        self.deck = []
        self.relics = []
        self.grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.final_grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.glow_cells = set()
        self.synergy_links = []  # list of (r1, c1, r2, c2, key, tag)
        self.cell_bonus = {}     # (r, c) -> "+50"

        self.phase = "SPIN"  # SPIN | ANIM | SHOP | EVICTED
        self.anim_t = 0.0
        self.anim_dur = 0.44
        self.shop_choices = []
        self.shop_cur = 0
        self.last_gain = 0
        self.banner = "[Space/Enter] PULL THE VAULT LEVER!"
        self.banner_key = "accent2"
        self.delta_text = ""
        self.delta_key = "gold"
        self.delta_t = 0.0

        self.hitstop_t = 0.0
        self.bloom_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.t = 0.0
        self.particles = []
        self.popups = []

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._ansi_fg = {}
        self._ansi_bg = {}
        self._pal = {}
        self._rebuild_bg()
        self._reset_run()

    def _log(self, msg, key="text"):
        self.log_lines.append((msg, key))
        if len(self.log_lines) > 8:
            self.log_lines = self.log_lines[-8:]

    def _flash_delta(self, msg, key):
        self.delta_text = msg
        self.delta_key = key
        self.delta_t = 1.75

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = width
        self.h = height
        self._rebuild_bg()
        self.particles = [p for p in self.particles if 0 <= p[0] < self.w and 0 <= p[1] < self.h]

    def _rebuild_bg(self):
        th = self.theme
        bg = _rgb(th["bg"])
        bg2 = _rgb(th["bg2"])
        panel = _rgb(th["panel"])
        border = _rgb(th["border"])
        text = _rgb(th["text"])
        muted = _rgb(th["muted"])
        accent = _rgb(th["accent"])
        accent2 = _rgb(th["accent2"])
        good = _rgb(th["good"])
        warn = _rgb(th["warn"])
        bad = _rgb(th["bad"])
        gold = _rgb(th["gold"])

        vault_dark = _mix(bg, (0, 0, 0), 0.25)
        vault_glow = _mix(bg2, accent, 0.14)
        brass = _mix(gold, border, 0.30)
        tile_bg = _mix(panel, bg, 0.35)
        tile_glow = _mix(panel, gold, 0.32)
        card_bg = _mix(panel, bg2, 0.25)
        card_sel = _mix(panel, accent, 0.28)
        relic_bg = _mix(bg2, border, 0.16)
        gear_fg = _mix(bg2, border, 0.28)

        self._pal = {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "vault_dark": vault_dark, "vault_glow": vault_glow, "brass": brass,
            "tile_bg": tile_bg, "tile_glow": tile_glow,
            "card_bg": card_bg, "card_sel": card_sel, "relic_bg": relic_bg,
        }
        self._ansi_fg.clear()
        self._ansi_bg.clear()

        w, h = self.w, self.h
        ch = [[" "] * w for _ in range(h)]
        fg = [[muted] * w for _ in range(h)]
        bg_m = [[bg] * w for _ in range(h)]

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        hud_x = stage_w if wide else w

        # Precompute Alchemical Clockwork Vault spotlight + subtle gear rivet filigree ONCE!
        cx = stage_w * 0.50
        cy = h * 0.44
        rx = max(1.0, stage_w * 0.52)
        ry = max(1.0, h * 0.55)
        for r in range(h):
            for c in range(stage_w):
                if r == 0:
                    bg_m[r][c] = bg2
                    continue
                dx = (c - cx) / rx
                dy = (r - cy) / ry
                glow = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.85)
                bg_m[r][c] = _mix(vault_dark, vault_glow, glow * 0.72)
                if r >= 2 and (r % 6 == 0 and c % 12 == 2):
                    ch[r][c] = "·"
                    fg[r][c] = gear_fg

        # Right Command HUD panel
        if wide and hud_x < w:
            for r in range(h):
                ch[r][hud_x] = "│"
                fg[r][hud_x] = border
                bg_m[r][hud_x] = panel
                for c in range(hud_x + 1, w):
                    bg_m[r][c] = bg2 if r == 0 else panel
                    fg[r][c] = text
            if h > 2:
                for c in range(hud_x + 1, w):
                    ch[2][c] = "─"
                    fg[2][c] = border

        self._bg_ch = ch
        self._bg_fg = fg
        self._bg_bg = bg_m

    def _has_relic(self, rid):
        return any(r[0] == rid for r in self.relics)

    def _popup(self, x, y, text, key):
        self.popups.append([x, y, text, key, 1.25, 1.25])

    def _sparks(self, x, y, count, c0, c1):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.54)
            self.particles.append([
                x + random.uniform(-2.0, 2.0),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-20.0, 20.0),
                random.uniform(-6.5, 6.5),
                random.choice(("✦", "✧", "★", "*", "·")),
                ttl,
                ttl,
                c0,
                c1,
            ])

    def _reset_run(self):
        self.coins = 20
        self.total_earned = 0
        self.rent_num = 1
        self.rent_due = 80
        self.spins_left = 5
        self.rem_tokens = 1
        self.deck = ["O", "K", "B", "C", "M", "S", "F", "F"]
        self.relics = [RELIC_POOL[0]]  # Start with Brass Cog (+4 CR/spin)
        self.grid = [["."] * GRID_C for _ in range(GRID_R)]
        self.glow_cells = set()
        self.synergy_links = []
        self.cell_bonus = {}
        self.phase = "SPIN"
        self.last_gain = 0
        self.log_lines = []
        self.particles = []
        self.popups = []
        self.delta_t = 0.0
        self.bloom_t = 0.0
        self.banner = "[Space/Enter] SPIN CLOCKWORK REELS (5 SPINS TO RENT 80 CR)"
        self.banner_key = "accent2"
        self._log("VAULT OPENED · DEBT #1 = 80 CR", "gold")
        self._log("RELIC ACTIVE: BRASS COG (+4 CR/SPIN)", "accent")
        self._fill_grid_preview()

    def _fill_grid_preview(self):
        slots = list(self.deck[: GRID_R * GRID_C])
        while len(slots) < GRID_R * GRID_C:
            slots.append(".")
        random.shuffle(slots)
        for r in range(GRID_R):
            for c in range(GRID_C):
                self.grid[r][c] = slots[r * GRID_C + c]

    def _start_spin(self):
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
        self.synergy_links = []
        self.cell_bonus = {}
        self.sfx.play("select")

    def _resolve_spin(self):
        for r in range(GRID_R):
            for c in range(GRID_C):
                self.grid[r][c] = self.final_grid[r][c]

        consumed = set()
        self.glow_cells = set()
        self.synergy_links = []
        self.cell_bonus = {}
        syn_gain = 0

        def adj_cells(r0, c0):
            for dr in (-1, 0, 1):
                for dc in (-1, 0, 1):
                    if dr == 0 and dc == 0:
                        continue
                    nr, nc = r0 + dr, c0 + dc
                    if 0 <= nr < GRID_R and 0 <= nc < GRID_C:
                        yield nr, nc

        # Phase 1: Consumption synergies (Key -> Chest, Cat -> Milk)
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
                            val = 70 if self._has_relic("LOCK") else 50
                            syn_gain += val
                            self.synergy_links.append((r, c, nr, nc, "gold", f"+{val}"))
                            self.cell_bonus[(r, c)] = "KEY!"
                            self.cell_bonus[(nr, nc)] = f"+{val}"
                            self._log(f"KEY -> CHEST UNLOCKED! +{val} CR", "gold")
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
                            val = 40 if self._has_relic("SAUCER") else 25
                            syn_gain += val
                            self.synergy_links.append((r, c, nr, nc, "accent2", f"+{val}"))
                            self.cell_bonus[(r, c)] = f"+{val}"
                            self.cell_bonus[(nr, nc)] = "DRANK"
                            self._log(f"CAT -> MILK SYNERGY! +{val} CR", "accent2")
                            if "M" in self.deck:
                                self.deck.remove("M")
                            break

        # Phase 2: Base payout + Adjacency auras (Sun -> Flower, Gem <-> Gem)
        base_gain = 4 if self._has_relic("COG") else 0
        sun_hits = 0
        gem_bonus = 0
        for r in range(GRID_R):
            for c in range(GRID_C):
                if (r, c) in consumed:
                    continue
                sym = self.grid[r][c]
                if sym == ".":
                    continue
                val = SYMBOLS[sym][3]
                if sym == "O" and self._has_relic("MINT"):
                    val += 4
                if sym == "F":
                    suns = [(nr, nc) for nr, nc in adj_cells(r, c) if (nr, nc) not in consumed and self.grid[nr][nc] == "S"]
                    if suns:
                        val *= (2 ** len(suns))
                        if self._has_relic("PRISM"):
                            val += 6 * len(suns)
                        sun_hits += 1
                        self.glow_cells.add((r, c))
                        self.cell_bonus[(r, c)] = f"+{val}"
                        for nr, nc in suns:
                            self.glow_cells.add((nr, nc))
                            self.synergy_links.append((nr, nc, r, c, "bad", "x2"))
                elif sym == "G":
                    gems = [(nr, nc) for nr, nc in adj_cells(r, c) if (nr, nc) not in consumed and self.grid[nr][nc] == "G"]
                    if gems:
                        per_g = 7 if self._has_relic("LOUPE") else 4
                        add_g = per_g * len(gems)
                        val += add_g
                        gem_bonus += add_g
                        self.glow_cells.add((r, c))
                        self.cell_bonus[(r, c)] = f"+{val}"
                        for nr, nc in gems:
                            if (nr, nc) > (r, c):
                                self.synergy_links.append((r, c, nr, nc, "good", f"+{per_g}"))
                base_gain += val

        if sun_hits > 0:
            self._log(f"SUN ★ BOOSTED {sun_hits} FLOWER(S)!", "warn")
        if gem_bonus > 0:
            self._log(f"GEM ◆ CLUSTER BONUS +{gem_bonus} CR", "good")

        gain = base_gain + syn_gain
        self.last_gain = gain
        self.coins += gain
        self.total_earned += gain
        self.spins_left -= 1
        self._log(f"SPIN PAYOUT: +{gain} CR (TOTAL {self.coins}/{self.rent_due})", "good" if gain >= 35 else "text")
        self._flash_delta(f"+{gain} CR!", "gold" if gain >= 50 else "good")

        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w
        if syn_gain >= 50 or gain >= 65:
            self.hitstop_t = 0.07
            self.bloom_t = 0.45
            self.border_flash = 0.30
            self.border_flash_col = 226
            self._popup(stage_w * 0.5, self.h * 0.38, f"★ +{gain} CR SYNERGY! ★", "gold")
            self._sparks(stage_w * 0.5, self.h * 0.42, 24, self._pal["gold"], self._pal["bad"])
            self.sfx.play("win")
        elif gain > 0:
            self._popup(stage_w * 0.5, self.h * 0.42, f"+{gain} CR", "good")
            self._sparks(stage_w * 0.5, self.h * 0.44, 10, self._pal["good"], self._pal["accent2"])
            self.sfx.play("coin")

        self.score = float(1000 + self.total_earned)
        self.best = max(self.best, 1000 + self.total_earned)

        if self.spins_left <= 0:
            if self.coins >= self.rent_due:
                paid = self.rent_due
                self.coins -= paid
                self.rent_num += 1
                self.rent_due = int(self.rent_due * 1.48 + 35)
                self.spins_left = 5
                self.rem_tokens += 1
                # Unlock a new Alchemical Relic if available!
                avail_r = [r for r in RELIC_POOL if not self._has_relic(r[0])]
                if avail_r:
                    new_r = random.choice(avail_r)
                    self.relics.append(new_r)
                    self._log(f"RELIC UNLOCKED: {new_r[1]} ({new_r[2]})", new_r[3])
                self.hitstop_t = 0.09
                self.bloom_t = 0.55
                self.border_flash = 0.36
                self.border_flash_col = 82
                self._popup(stage_w * 0.5, self.h * 0.32, f"★ RENT #{self.rent_num - 1} PAID (-{paid})! ★", "good")
                self._sparks(stage_w * 0.5, self.h * 0.40, 26, self._pal["good"], self._pal["gold"])
                self._flash_delta(f"RENT PAID! NEXT {self.rent_due}", "good")
                self._log(f"PAID RENT #{self.rent_num - 1} (-{paid} CR) · +1 TRIM TOKEN", "good")
                self.sfx.play("win")
                self._open_shop(rent_paid=True)
            else:
                self.phase = "EVICTED"
                self.shake_t = 0.30
                self.shake_mag = 1.6
                self.border_flash = 0.32
                self.border_flash_col = 196
                short = self.rent_due - self.coins
                self.banner = f"VAULT SEALED! SHORT {short} CR · [Space/Enter] NEW RUN"
                self.banner_key = "bad"
                self._flash_delta(f"EVICTED -{short} CR", "bad")
                self._log(f"EVICTED AT RENT #{self.rent_num} (SHORT {short} CR)", "bad")
                self.sfx.play("crash")
        else:
            self._open_shop(rent_paid=False)

    def _open_shop(self, rent_paid=False):
        self.phase = "SHOP"
        self.shop_choices = random.sample(SHOP_POOL, 3)
        self.shop_cur = 0
        prefix = f"RENT #{self.rent_num - 1} PAID! " if rent_paid else ""
        self.banner = f"{prefix}[1-3 or ←/→+Space] ADD SYMBOL · [↓/c] SKIP · [↑/e] TRIM"
        self.banner_key = "good" if rent_paid else "gold"

    def _pick_shop(self, skip=False):
        if not skip and self.shop_choices:
            chosen = self.shop_choices[self.shop_cur]
            self.deck.append(chosen)
            self._log(f"ADDED [{SYMBOLS[chosen][0]}] {SYMBOLS[chosen][2]} TO BAG ({len(self.deck)})", SYMBOLS[chosen][4])
            self._flash_delta(f"+{SYMBOLS[chosen][2]}", SYMBOLS[chosen][4])
            self.sfx.play("jump")
        else:
            self._log("SKIPPED DRAFT (BAG KEPT LEAN)", "muted")
            self.sfx.play("select")
        self.phase = "SPIN"
        self.banner = f"[Space/Enter] SPIN VAULT ({self.spins_left} SPINS TO RENT {self.rent_due} CR)"
        self.banner_key = "accent2"

    def _remove_weakest(self):
        if self.rem_tokens <= 0:
            self.banner = "NO TRIM TOKENS LEFT (EARN +1 PER RENT PAID)"
            self.banner_key = "muted"
            self.sfx.play("select")
            return
        if len(self.deck) <= 4:
            self.banner = "BAG TOO SMALL TO TRIM (MIN 4 SYMBOLS)"
            self.banner_key = "muted"
            self.sfx.play("select")
            return
        weak = min(self.deck, key=lambda s: SYMBOLS[s][3])
        self.deck.remove(weak)
        self.rem_tokens -= 1
        self._log(f"TRIMMED {SYMBOLS[weak][2]} · BAG={len(self.deck)} · TOKENS={self.rem_tokens}", "warn")
        self._flash_delta(f"TRIMMED {SYMBOLS[weak][2]}", "warn")
        self.sfx.play("slash")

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
            self._reset_run()
            self.sfx.play("select")
            return

        if self.phase == "EVICTED":
            if action in ("space", "enter", "action"):
                self._reset_run()
                self.sfx.play("select")
            return

        if self.phase == "ANIM":
            if action in ("space", "enter", "action"):
                self.anim_t = 0.0
                self._resolve_spin()
            return

        if self.phase == "SPIN":
            if action in ("space", "enter"):
                self._start_spin()
            elif action in ("up", "jump", "action"):
                self._remove_weakest()
        elif self.phase == "SHOP":
            if action == "left":
                self.shop_cur = (self.shop_cur - 1) % 3
                self.sfx.play("select")
            elif action == "right":
                self.shop_cur = (self.shop_cur + 1) % 3
                self.sfx.play("select")
            elif action in ("1", "2", "3"):
                self.shop_cur = int(action) - 1
                self._pick_shop(skip=False)
            elif action in ("space", "enter"):
                self._pick_shop(skip=False)
            elif action in ("down", "slow"):
                self._pick_shop(skip=True)
            elif action in ("up", "jump", "action"):
                self._remove_weakest()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.bloom_t = max(0.0, self.bloom_t - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.particles:
            w, h = self.w, self.h
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 0 <= p[1] < h
            ]
        if self.popups:
            self.popups = [
                [p[0], p[1] - 2.0 * dt, p[2], p[3], p[4] - dt, p[5]]
                for p in self.popups if p[4] - dt > 0
            ]

        if self.phase == "ANIM":
            self.anim_t -= dt
            elapsed = self.anim_dur - self.anim_t
            locked_cols = int(elapsed / (self.anim_dur / (GRID_C + 0.4)))
            for r in range(GRID_R):
                for c in range(GRID_C):
                    if c < locked_cols:
                        self.grid[r][c] = self.final_grid[r][c]
                    elif random.random() < 0.55:
                        self.grid[r][c] = random.choice(SHOP_POOL + ["."])
            if self.anim_t <= 0:
                self._resolve_spin()

    def _encode_rows(self, ch_buf, fg_buf, bg_buf, use_color):
        if not use_color:
            return ["".join(row) for row in ch_buf]
        afg = self._ansi_fg
        abg = self._ansi_bg
        rows = []
        for r in range(self.h):
            rch = ch_buf[r]
            rfg = fg_buf[r]
            rbg = bg_buf[r]
            out = []
            cur_fg = None
            cur_bg = None
            for c in range(self.w):
                fg = rfg[c]
                bg = rbg[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg and bg != cur_bg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_fg};{s_bg}m")
                    elif fg != cur_fg:
                        s_fg = afg.get(fg)
                        if s_fg is None:
                            s_fg = f"38;2;{fg[0]};{fg[1]};{fg[2]}"
                            afg[fg] = s_fg
                        out.append(f"\x1b[{s_fg}m")
                    elif bg != cur_bg:
                        s_bg = abg.get(bg)
                        if s_bg is None:
                            s_bg = f"48;2;{bg[0]};{bg[1]};{bg[2]}"
                            abg[bg] = s_bg
                        out.append(f"\x1b[{s_bg}m")
                    cur_fg = fg
                    cur_bg = bg
                out.append(rch[c])
            out.append("\x1b[0m")
            rows.append("".join(out))
        if len(afg) > 512:
            afg.clear()
        if len(abg) > 512:
            abg.clear()
        return rows

    def render(self, use_color):
        w, h = self.w, self.h
        pal = self._pal
        ch_buf = [row[:] for row in self._bg_ch]
        fg_buf = [row[:] for row in self._bg_fg]
        bg_buf = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_buf[r][c] = ch
                fg_buf[r][c] = fg
                if bg is not None:
                    bg_buf[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                c += sh_x
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            row_c = ch_buf[r]
            row_f = fg_buf[r]
            row_b = bg_buf[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                row_c[cc] = ch
                row_f[cc] = fg
                if bg is not None:
                    row_b[cc] = bg

        def draw_box(r0, c0, bw, bh, title, bfg, fill_bg, title_fg=None):
            if bw < 2 or bh < 2:
                return
            put_str(r0, c0, "╭" + "─" * (bw - 2) + "╮", bfg, fill_bg)
            for rr in range(r0 + 1, r0 + bh - 1):
                if 0 <= rr < h:
                    put_str(rr, c0, "│" + " " * (bw - 2) + "│", bfg, fill_bg)
            put_str(r0 + bh - 1, c0, "╰" + "─" * (bw - 2) + "╯", bfg, fill_bg)
            if title:
                t_s = f" {title} "[: max(0, bw - 4)]
                put_str(r0, c0 + 2, t_s, title_fg or bfg, fill_bg)

        wide = w >= 110
        stage_w = int(w * 0.72) if wide else w
        mid = stage_w // 2
        pct = min(1.0, self.coins / max(1, self.rent_due))
        rcol = pal["good"] if self.coins >= self.rent_due else pal["warn"]
        cog_ch = ("┼", "╳", "✦", "◈")[int(self.t * (12.0 if self.phase == "ANIM" else 3.0)) % 4]

        # Row 0: Vault Top Strip
        put_str(0, 2, f"ALCHEMICAL CLOCKWORK SLOT-VAULT · RENT #{self.rent_num} ({self.rent_due} CR)", pal["accent"], pal["bg2"], max_x=stage_w - 18)
        sp_pips = "●" * self.spins_left + "○" * max(0, 5 - self.spins_left)
        sp_s = f"SPINS [{sp_pips}]"
        put_str(0, max(2, stage_w - len(sp_s) - 2), sp_s, pal["accent2"], pal["bg2"], max_x=stage_w - 1)

        if h >= 26:
            # --- FULL-SCREEN CLOCKWORK VAULT STAGE (160x40 / 240x56) ---
            # Rows 2..4: Debt Deadline Gauge with Twin Spinning Brass Gears!
            gw_bar = min(stage_w - 10, 84)
            gx_bar = mid - gw_bar // 2
            draw_box(2, gx_bar, gw_bar, 3, f"DEBT DEADLINE #{self.rent_num} · {self.coins} / {self.rent_due} CR", pal["brass"], pal["bg2"], rcol)
            inner_b = gw_bar - 14
            fill_b = int(round(pct * inner_b))
            put_str(3, gx_bar + 2, f"({cog_ch}) ", pal["gold"], pal["bg2"])
            put_str(3, gx_bar + 6, ("█" * fill_b) + ("░" * (inner_b - fill_b)), rcol, pal["bg2"])
            put_str(3, gx_bar + gw_bar - 7, f" ({cog_ch})", pal["gold"], pal["bg2"])

            # Center Stage: HUGE 5x4 Framed Alchemical Slot Reels!
            cell_w = 13 if stage_w >= 96 else 10
            cell_h = 4 if h >= 36 else 3
            grid_w = GRID_C * (cell_w + 1) + 1
            grid_h = GRID_R * cell_h + 1
            gx0 = max(2, mid - grid_w // 2)
            gy0 = 6

            frame_c = pal["gold"] if self.bloom_t > 0 else pal["brass"]
            put_str(gy0, gx0, "╔" + "╦".join("═" * cell_w for _ in range(GRID_C)) + "╗", frame_c, pal["bg2"], shake=True)

            # Cell center coordinates for Synergy Laser Links
            cell_center = {}
            for r in range(GRID_R):
                row_y = gy0 + 1 + r * cell_h
                for sub in range(cell_h - 1):
                    cy = row_y + sub
                    if cy >= h - 1:
                        break
                    put(cy, gx0, "║", frame_c, pal["bg2"], shake=True)
                    for c in range(GRID_C):
                        sym = self.grid[r][c]
                        glyph, big_ic, nm, val, ckey, _ = SYMBOLS[sym]
                        is_glow = (r, c) in self.glow_cells
                        sfg = pal[ckey]
                        bgt = pal["tile_glow"] if is_glow else pal["tile_bg"]
                        cx = gx0 + 1 + c * (cell_w + 1)
                        cell_center[(r, c)] = (row_y + (cell_h - 2) // 2, cx + cell_w // 2)
                        if sub == 0:
                            tok = f"✦ {big_ic.strip()} ✦" if is_glow else f"  {big_ic.strip()}  "
                            put_str(cy, cx, tok[:cell_w].center(cell_w), pal["gold"] if is_glow else sfg, bgt, shake=True)
                        elif sub == 1:
                            b_tag = self.cell_bonus.get((r, c))
                            if b_tag:
                                lbl = f"{nm} {b_tag}"
                                lcol = pal["gold"]
                            else:
                                lbl = f"{nm} +{val}" if val > 0 else "· · ·"
                                lcol = pal["text"] if val > 0 else pal["muted"]
                            put_str(cy, cx, lbl[:cell_w].center(cell_w), lcol, bgt, shake=True)
                        else:
                            # 3rd row inside tall cell: synergy hint
                            sub_d = SYMBOLS[sym][5] if sym != "." else ""
                            put_str(cy, cx, sub_d[:cell_w].center(cell_w), pal["muted"], bgt, shake=True)
                        put(cy, cx + cell_w, "║", frame_c, pal["bg2"], shake=True)

                div_y = row_y + (cell_h - 1)
                if div_y < h - 1:
                    if r < GRID_R - 1:
                        dline = "╠" + "╬".join("═" * cell_w for _ in range(GRID_C)) + "╣"
                    else:
                        dline = "╚" + "╩".join("═" * cell_w for _ in range(GRID_C)) + "╝"
                    put_str(div_y, gx0, dline, frame_c, pal["bg2"], shake=True)

            # GLOWING SYNERGY LASER LINKS drawn across adjacent triggered reels!
            if self.synergy_links and self.phase != "ANIM":
                laser_pulse = int(self.t * 8.0) % 2 == 0
                for r1, c1, r2, c2, lkey, ltag in self.synergy_links:
                    if (r1, c1) in cell_center and (r2, c2) in cell_center:
                        y1, x1 = cell_center[(r1, c1)]
                        y2, x2 = cell_center[(r2, c2)]
                        lcol = pal["gold"] if laser_pulse else pal.get(lkey, pal["gold"])
                        # Draw bright glowing link marker right on the border between the two cells!
                        my = (y1 + y2) // 2
                        mx = (x1 + x2) // 2
                        if r1 == r2:
                            put_str(my, mx - 1, "═▶═" if c2 > c1 else "═◀═", lcol, pal["tile_glow"])
                        elif c1 == c2:
                            put_str(my, mx - 1, f"▼{ltag[:2]}" if r2 > r1 else f"▲{ltag[:2]}", lcol, pal["tile_glow"])
                        else:
                            put_str(my, mx - 1, "✦◆✦", lcol, pal["tile_glow"])

            # Alchemical Relic Tray (right below the reels)
            rel_r = gy0 + grid_h + 1
            if rel_r + 2 < h - 7:
                rel_lbl = "RELICS: " + "  ".join(f"[{r[1]}: {r[2]}]" for r in self.relics[:3])
                put_str(rel_r, max(2, mid - len(rel_lbl) // 2), rel_lbl[: stage_w - 4], pal["gold"], pal["relic_bg"], max_x=stage_w - 2)

            # Shop Draft Panel (3 BIG Cards when SHOP, or Lever / Synergy Showcase when SPIN)
            shop_top = h - 7
            if self.phase == "SHOP" and self.shop_choices:
                cw = min(28, max(20, (stage_w - 12) // 3))
                gap = 2
                tot_w = 3 * cw + 2 * gap
                sx0 = max(2, mid - tot_w // 2)
                for i, sid in enumerate(self.shop_choices):
                    g, big_ic, nm, val, ckey, desc = SYMBOLS[sid]
                    sel = (i == self.shop_cur)
                    sx = sx0 + i * (cw + gap)
                    bdr = pal["gold"] if sel else pal[ckey]
                    bgc = pal["card_sel"] if sel else pal["card_bg"]
                    draw_box(shop_top, sx, cw, 5, f"{'▸' if sel else ' '}[{i + 1}] {nm}", bdr, bgc, pal["gold"] if sel else pal[ckey])
                    put_str(shop_top + 1, sx + 2, f"{big_ic.strip()}   BASE +{val} CR"[: cw - 4], pal["text"] if sel else pal[ckey], bgc)
                    put_str(shop_top + 2, sx + 2, desc[: cw - 4], pal["gold"] if sel else pal["muted"], bgc)
                    put_str(shop_top + 3, sx + 2, (f"[Space/{i + 1}] ADD TO BAG" if sel else f"KEY [{i + 1}] QUICK PICK")[: cw - 4], pal["good"] if sel else pal["muted"], bgc)
            elif self.phase == "EVICTED":
                draw_box(shop_top, max(4, mid - 26), 52, 5, "VAULT FORECLOSED", pal["bad"], pal["bg2"], pal["bad"])
                put_str(shop_top + 2, max(6, mid - 22), f"SHORT {max(0, self.rent_due - self.coins)} CR FOR RENT #{self.rent_num} · [Space/Enter] RETRY", pal["gold"], pal["bg2"])
            else:
                draw_box(shop_top, max(4, mid - 30), 60, 5, "CLOCKWORK LEVER READY", pal["accent"], pal["card_bg"], pal["gold"])
                put_str(shop_top + 1, max(6, mid - 27), "PRESS [Space / Enter] TO SPIN THE 5x4 ALCHEMICAL REELS", pal["text"], pal["card_bg"])
                put_str(shop_top + 2, max(6, mid - 27), "K+▣ +50 · C+M +25 · ★ x2 ✦ · ◆ +4/ADJ · ◉ +10 CR", pal["gold"], pal["card_bg"])
                put_str(shop_top + 3, max(6, mid - 27), f"[↑/e] TRIM WEAKEST SYMBOL (TOKENS: {self.rem_tokens})", pal["accent2"], pal["card_bg"])

            # Row h-2 & h-1: Banner + Controls
            btxt = self.banner[: stage_w - 4]
            put_str(h - 1, max(2, mid - len(btxt) // 2), btxt, pal.get(self.banner_key, pal["gold"]), max_x=stage_w - 2)
        else:
            # --- COMPACT MODE (80x20 .. 109x25) ---
            cell_w = 5
            gx0, gy0 = 2, 2
            put_str(gy0, gx0, "┌" + "┬".join("─" * cell_w for _ in range(GRID_C)) + "┐", pal["brass"])
            for r in range(GRID_R):
                ry = gy0 + 1 + r * 2
                put(ry, gx0, "│", pal["brass"])
                for c in range(GRID_C):
                    sym = self.grid[r][c]
                    g, _, _, val, ckey, _ = SYMBOLS[sym]
                    is_glow = (r, c) in self.glow_cells
                    cx = gx0 + 1 + c * (cell_w + 1)
                    tok = f"✦{g}✦" if is_glow else f" {g} "
                    put_str(ry, cx, tok.center(cell_w), pal["gold"] if is_glow else pal[ckey], pal["tile_glow"] if is_glow else pal["tile_bg"])
                    put(ry, cx + cell_w, "│", pal["brass"])
                if ry + 1 < h - 1:
                    dline = ("├" + "┼".join("─" * cell_w for _ in range(GRID_C)) + "┤") if r < GRID_R - 1 else ("└" + "┴".join("─" * cell_w for _ in range(GRID_C)) + "┘")
                    put_str(ry + 1, gx0, dline, pal["brass"])

            rx = gx0 + GRID_C * (cell_w + 1) + 3
            pw = max(14, stage_w - rx - 1)
            put_str(2, rx, f"RENT #{self.rent_num}: {self.coins}/{self.rent_due} CR"[:pw], rcol)
            bw = max(8, min(20, pw - 2))
            bf = int(round(pct * bw))
            put_str(3, rx, ("█" * bf) + ("░" * (bw - bf)), rcol)
            put_str(4, rx, f"SPINS:{self.spins_left}/5 BAG:{len(self.deck)} TRIM:{self.rem_tokens}"[:pw], pal["accent2"])
            put_str(5, rx, "K+▣:+50 C+M:+25 ★x2✦ ◆+4"[:pw], pal["gold"])
            for li, (ltxt, lkey) in enumerate(self.log_lines[-4:]):
                if 7 + li < h - 4:
                    put_str(7 + li, rx, f"› {ltxt}"[:pw], pal.get(lkey, pal["muted"]))

            if self.phase == "SHOP" and self.shop_choices:
                sy = min(h - 4, 13)
                put_str(sy, 2, "DRAFT [1-3 / ←→+Space / ↓Skip]:", pal["gold"])
                sx = 2
                for i, sid in enumerate(self.shop_choices):
                    g, _, nm, val, ckey, desc = SYMBOLS[sid]
                    sel = (i == self.shop_cur)
                    tok = f"[{i + 1}:{g} {nm} +{val}]" if sel else f" {i + 1}:{g} {nm} +{val} "
                    put_str(sy + 1, sx, tok, pal["gold"] if sel else pal[ckey], pal["card_sel"] if sel else pal["card_bg"], max_x=stage_w - 2)
                    sx += len(tok) + 2
            put_str(h - 1, 2, self.banner[: stage_w - 4], pal.get(self.banner_key, pal["gold"]))

        # --- RIGHT COMMAND HUD & PERSISTENT EVENT LOG (wide >= 110) ---
        if wide:
            hx = stage_w + 2
            hw = w - hx - 1
            put_str(0, hx, "VAULT LEDGER"[:hw], pal["gold"], pal["bg2"])
            put_str(1, hx, f"RENT CYCLE #{self.rent_num} ({self.phase})"[:hw], pal["accent"], pal["panel"])

            if self.delta_t > 0:
                put_str(3, hx, f"★ {self.delta_text}"[:hw].ljust(hw), pal.get(self.delta_key, pal["gold"]), pal["card_sel"])
            else:
                put_str(3, hx, f"LAST SPIN: +{self.last_gain} CR"[:hw], pal["good"] if self.last_gain > 0 else pal["muted"], pal["panel"])

            put_str(5, hx, f"COINS      {self.coins:>7d} CR"[:hw], pal["gold"], pal["panel"])
            put_str(6, hx, f"RENT DUE   {self.rent_due:>7d} CR"[:hw], rcol, pal["panel"])
            put_str(7, hx, f"SPINS LEFT {self.spins_left:>5d} / 5"[:hw], pal["accent2"], pal["panel"])
            put_str(8, hx, f"TRIM TOKEN {self.rem_tokens:>7d}"[:hw], pal["warn"], pal["panel"])
            put_str(9, hx, f"PEAK SCORE {self.best:>7d}"[:hw], pal["text"], pal["panel"])

            # Deck Composition Breakdown
            put_str(11, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(12, hx, f"SYMBOL BAG ({len(self.deck)} ITEMS)"[:hw], pal["accent"], pal["panel"])
            counts = {}
            for s in self.deck:
                counts[s] = counts.get(s, 0) + 1
            items_s = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))
            for idx in range(0, len(items_s), 2):
                rr = 13 + idx // 2
                if rr >= 19:
                    break
                pair = items_s[idx : idx + 2]
                line_s = "  ".join(f"{SYMBOLS[k][0]} {SYMBOLS[k][2]:<6s}x{v}" for k, v in pair)
                put_str(rr, hx, line_s[:hw], pal["text"], pal["panel"])

            # Synergy Formula Guide
            syn_r = 18
            if syn_r + 5 < h - 10:
                put_str(syn_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(syn_r + 1, hx, "SYNERGY RECIPES"[:hw], pal["gold"], pal["panel"])
                put_str(syn_r + 2, hx, "K + ▣ (adj)  -> +50 CR (consumes)"[:hw], pal["warn"], pal["panel"])
                put_str(syn_r + 3, hx, "C + M (adj)  -> +25 CR (drinks M)"[:hw], pal["accent2"], pal["panel"])
                put_str(syn_r + 4, hx, "★ adj ✦      -> x2 Flower value"[:hw], pal["bad"], pal["panel"])
                put_str(syn_r + 5, hx, "◆ adj ◆      -> +4 CR per pair"[:hw], pal["good"], pal["panel"])

            # Persistent Event Log (8 lines!)
            log_r = min(h - 11, 25)
            if log_r + 3 < h:
                put_str(log_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(log_r + 1, hx, "VAULT EVENT LOG"[:hw], pal["accent"], pal["panel"])
                max_ev = min(8, h - log_r - 3)
                for i, (ltxt, lkey) in enumerate(self.log_lines[-max_ev:]):
                    put_str(log_r + 2 + i, hx, f"› {ltxt}"[:hw], pal.get(lkey, pal["text"]), pal["panel"])

        # Particles & Popups
        for px, py, _, _, ch, ttl, mttl, c0, c1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _mix(c0, c1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, key, ttl, mttl in self.popups:
            pr = max(1, min(h - 2, int(round(py))))
            pc = max(2, min(stage_w - len(txt) - 2, int(round(px)) - len(txt) // 2))
            put_str(pr, pc, txt, pal.get(key, pal["gold"]), pal["bg2"])

        # Centered Help & Symbol Legend Overlay
        if self.show_help:
            ow = min(w - 4, 70)
            oh = min(h - 2, 19)
            ox = (w - ow) // 2
            oy = (h - oh) // 2
            draw_box(oy, ox, ow, oh, "SYMBOLIC DEBT · ALCHEMICAL VAULT GUIDE", pal["gold"], pal["panel"], pal["gold"])
            lines = [
                ("GOAL: Build a symbol synergy deck & pay rising Rent every 5 spins!", pal["text"]),
                ("SYMBOLS & ADJACENCY SYNERGIES (8-neighbor):", pal["accent"]),
                ("  [K] KEY (+2)  + [▣] CHEST (+3) -> Unlocks +50 CR (consumes both)", pal["warn"]),
                ("  [C] CAT (+3)  + [M] MILK  (+2) -> Drinks  +25 CR (consumes M)", pal["accent2"]),
                ("  [★] SUN (+4)  + [✦] FLOWER(+5) -> Doubles adjacent Flower payout", pal["bad"]),
                ("  [◆] GEM (+8)  + [◆] GEM   (+8) -> +4 CR bonus per adjacent Gem", pal["good"]),
                ("  [◉] COIN(+10)                  -> Reliable flat +10 CR every spin", pal["gold"]),
                ("ALCHEMICAL RELICS:", pal["accent"]),
                ("  Every Rent payment unlocks a permanent passive Relic + 1 Trim Token!", pal["good"]),
                ("CONTROLS:", pal["accent"]),
                ("  [Space/Enter] Spin Reels / Pick Highlighted Draft Card", pal["text"]),
                ("  [1-3]         Instant Pick Draft Card #1, #2, or #3", pal["text"]),
                ("  [←/→]         Browse Draft Cards   [↓/c/x] Skip Draft", pal["text"]),
                ("  [↑/e]         Spend Trim Token to remove weakest symbol", pal["text"]),
                ("  [r]           Instant New Run      [?] Close Guide", pal["text"]),
                ("Press [?], [Esc], or [Space] to return to the Vault.", pal["gold"]),
            ]
            for i, (txt, col) in enumerate(lines):
                if oy + 1 + i < oy + oh - 1:
                    put_str(oy + 1 + i, ox + 2, txt[: ow - 4], col, pal["panel"])

        return self._encode_rows(ch_buf, fg_buf, bg_buf, use_color)
