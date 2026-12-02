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


GENOME_CARDS = [
    {"id": "phalanx", "title": "+2 PHALANX", "glyph": "◆", "rule": "IF ALLY<6 -> LINK_SHIELD", "rgb": (85, 225, 255)},
    {"id": "virus", "title": "+2 VIRUS", "glyph": "¤", "rule": "ON HIT -> HIJACK_ENEMY", "rgb": (215, 95, 255)},
    {"id": "splitter", "title": "+2 SPLITTER", "glyph": "◎", "rule": "IF NRG=100 -> MITOSIS", "rgb": (95, 255, 175)},
    {"id": "sniper", "title": "+2 SNIPER", "glyph": "▸", "rule": "KITE<8 -> FIRE_BIOBOLT", "rgb": (255, 225, 105)},
    {"id": "mitosis_up", "title": "MITOSIS++", "glyph": "✦", "rule": "ALL SPLIT +45% FASTER", "rgb": (115, 255, 195)},
    {"id": "shield_up", "title": "LINK ARMOR+", "glyph": "▣", "rule": "LINK RAD +3 & +25% HP", "rgb": (95, 195, 255)},
]

CELL_GLYPHS = {
    "striker": ("●", "●"),
    "phalanx": ("◆", "◆"),
    "virus": ("¤", "¤"),
    "splitter": ("◎", "◎"),
    "sniper": ("▸", "◂"),
}


class Game:
    TITLE = "AUTOWAR // CELL"
    CONTROLS = "[←/→] Геном/Фланг · [Space] Волна/Феромон · [c] 2x · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamically scales 7..22 rows, 52..112 cols
        self.sfx = sfx

        self.wave = 1
        self.score = 0.0
        self.best = 0
        self.wins = 0
        self.speed_2x = False

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 39

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self.phase = "BATTLE"  # BATTLE | SHOP | RESULT
        self.phase_t = 0.0
        self.shop_cards = []
        self.shop_sel = 0
        self.auto_shop_t = 0.0

        # Persistent Blue swarm genome blueprint
        self.roster = {
            "phalanx": 2,
            "virus": 1,
            "splitter": 1,
            "sniper": 1,
            "striker": 2,
        }
        self.mitosis_mult = 1.0
        self.hp_mult = 1.0
        self.link_rad = 6.5

        self.cells = []
        self.bolts = []      # [x, y, vx, vy, team_eff, dmg, ttl, rgb]
        self.links = []      # [(x1, y1, x2, y2)] rendered Phalanx shield bridges
        self.particles = []
        self.popups = []

        self.surge_charge = 0.75
        self.surge_t = 0.0
        self.surge_ring_r = 0.0
        self.surge_origin = (width * 0.35, max(2.5, height * 0.4))
        self.rally_x = width * 0.48
        self.rally_y = max(2.5, height * 0.42)
        self.hijack_total = 0
        self.mitosis_total = 0

        self._compute_arena()
        self._spawn_wave(1)

    def _compute_arena(self):
        self.arena_l = 2
        self.arena_r = max(20, self.w - 3)
        self.arena_top = 1
        # Reserve 3 rows above bottom status bar for Genome Matrix on taller windows
        self.show_matrix = (self.h >= 13)
        self.arena_bot = (self.h - 5) if self.show_matrix else (self.h - 2)
        self.arena_bot = max(self.arena_top + 3, self.arena_bot)
        self.rally_x = max(self.arena_l + 2.0, min(self.arena_r - 2.0, self.rally_x))
        self.rally_y = max(self.arena_top + 0.6, min(self.arena_bot - 0.6, self.rally_y))

    def _make_cell(self, team, kind, x, y, wave_scale=1.0):
        base_hp = {
            "phalanx": 54.0,
            "striker": 32.0,
            "splitter": 34.0,
            "virus": 30.0,
            "sniper": 24.0,
        }[kind]
        mult = self.hp_mult if team == "blue" else wave_scale
        mhp = base_hp * mult
        return {
            "x": float(x),
            "y": float(y),
            "vx": 0.0,
            "vy": 0.0,
            "team": team,
            "kind": kind,
            "hp": mhp,
            "max_hp": mhp,
            "cd": random.uniform(0.1, 0.5),
            "energy": random.uniform(0.1, 0.45),
            "hijacked": False,
            "flash_t": 0.0,
        }

    def _spawn_wave(self, wave_num):
        self._compute_arena()
        self.wave = wave_num
        self.phase = "BATTLE"
        self.phase_t = 0.0
        self.cells = []
        self.bolts = []
        self.links = []
        self.surge_t = 0.0
        self.surge_ring_r = 0.0
        self.hijack_total = 0
        self.mitosis_total = 0

        ah = max(2.0, float(self.arena_bot - self.arena_top))
        aw = max(12.0, float(self.arena_r - self.arena_l))
        self.rally_x = self.arena_l + aw * 0.50
        self.rally_y = self.arena_top + ah * 0.50

        # Spawn Blue swarm on left side of Petri dish
        blue_units = []
        for k, cnt in self.roster.items():
            blue_units.extend([k] * cnt)
        for idx, kind in enumerate(blue_units):
            bx = self.arena_l + 2.5 + (0.0 if kind == "sniper" else (4.0 if kind == "phalanx" else random.uniform(2.0, aw * 0.24)))
            by = self.arena_top + 0.5 + ((idx + 0.5) / max(1, len(blue_units))) * (ah - 1.0)
            by = max(self.arena_top + 0.5, min(self.arena_bot - 0.5, by + random.uniform(-0.4, 0.4)))
            self.cells.append(self._make_cell("blue", kind, bx, by))

        # Spawn Red enemy swarm scaling with wave number
        red_units = ["striker"] * (2 + wave_num)
        red_units += ["phalanx"] * (1 + wave_num // 2)
        if wave_num >= 1:
            red_units += ["sniper"] * (1 + wave_num // 2)
        if wave_num >= 2:
            red_units += ["splitter"] * (1 + (wave_num - 1) // 2)
        if wave_num >= 3:
            red_units += ["virus"] * min(3, (wave_num - 1) // 2)
        wave_scale = 0.90 + wave_num * 0.14
        for idx, kind in enumerate(red_units):
            rx = self.arena_r - 2.5 - (0.0 if kind == "sniper" else random.uniform(1.5, aw * 0.24))
            ry = self.arena_top + 0.5 + ((idx + 0.5) / max(1, len(red_units))) * (ah - 1.0)
            ry = max(self.arena_top + 0.5, min(self.arena_bot - 0.5, ry + random.uniform(-0.4, 0.4)))
            self.cells.append(self._make_cell("red", kind, rx, ry, wave_scale=wave_scale))

    def _enter_shop(self):
        self.phase = "SHOP"
        self.phase_t = 0.0
        self.shop_cards = random.sample(GENOME_CARDS, 3)
        self.shop_sel = 0
        self.auto_shop_t = 0.55

    def _apply_card(self, card, from_user=False):
        cid = card["id"]
        if cid in self.roster:
            self.roster[cid] = min(7, self.roster[cid] + 2)
        elif cid == "mitosis_up":
            self.mitosis_mult = min(2.6, self.mitosis_mult + 0.45)
        elif cid == "shield_up":
            self.link_rad = min(13.0, self.link_rad + 2.5)
            self.hp_mult = min(2.4, self.hp_mult + 0.25)
        self.border_flash = 0.22
        self.border_flash_col = 51
        if from_user:
            self.sfx.play("boost")
        self._spawn_wave(self.wave + 1)

    def _trigger_surge(self, from_user=False):
        if self.surge_charge < 0.99:
            if from_user:
                self.sfx.play("deflect")
            return
        self.surge_charge = 0.0
        self.surge_t = 2.4
        self.surge_ring_r = 1.0
        self.surge_origin = (self.rally_x, self.rally_y)
        self.border_flash = 0.24
        self.border_flash_col = 226
        self._sparks(self.rally_x, self.rally_y, 18, (255, 245, 130), (75, 235, 255))
        for c in self.cells:
            if c["team"] == "blue":
                c["hp"] = min(c["max_hp"], c["hp"] + c["max_hp"] * 0.14)
                c["energy"] = min(1.0, c["energy"] + 0.35)
        if from_user:
            self.sfx.play("boost")
            self._popup(self.rally_x - 6, max(1.2, self.rally_y - 0.6), "PHEROMONE SURGE!", (255, 235, 110))

    def _sparks(self, x, y, count, rgb0, rgb1=(45, 95, 220)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.45)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 0.85, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.wins = 0
            self.speed_2x = False
            self.roster = {"phalanx": 2, "virus": 1, "splitter": 1, "sniper": 1, "striker": 2}
            self.mitosis_mult = 1.0
            self.hp_mult = 1.0
            self.link_rad = 6.5
            self.crash_timer = 0.0
            self._spawn_wave(1)

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if self.phase == "SHOP":
            if action in ("left", "jump"):
                self.shop_sel = (self.shop_sel - 1) % 3
                self.sfx.play("select")
            elif action in ("right", "down"):
                self.shop_sel = (self.shop_sel + 1) % 3
                self.sfx.play("select")
            elif action == "action":
                self._apply_card(self.shop_cards[self.shop_sel], from_user=True)
            elif action == "slow":
                self.speed_2x = not self.speed_2x
                self.sfx.play("select")
            return

        if self.phase == "BATTLE":
            if action == "left":
                self.rally_x = max(self.arena_l + 3.0, self.rally_x - 5.0)
                self.sfx.play("select")
            elif action == "right":
                self.rally_x = min(self.arena_r - 3.0, self.rally_x + 5.0)
                self.sfx.play("select")
            elif action == "jump":
                self.rally_y = max(self.arena_top + 0.6, self.rally_y - 1.5)
                self.sfx.play("select")
            elif action == "down":
                self.rally_y = min(self.arena_bot - 0.6, self.rally_y + 1.5)
                self.sfx.play("select")
            elif action == "action":
                self._trigger_surge(from_user=True)
            elif action == "slow":
                self.speed_2x = not self.speed_2x
                self.sfx.play("select")

    def _effective_team(self, c):
        if c["hijacked"]:
            return "red" if c["team"] == "blue" else "blue"
        return c["team"]

    def _apply_damage(self, target, dmg, attacker_eff):
        # Phalanx linked-shield cluster shares incoming damage & reduces it by 25%!
        t_eff = self._effective_team(target)
        cluster = [target]
        has_phalanx = (target["kind"] == "phalanx")
        for ally in self.cells:
            if ally is target or ally["hp"] <= 0:
                continue
            if self._effective_team(ally) == t_eff:
                d = math.hypot((ally["x"] - target["x"]) * 0.5, ally["y"] - target["y"])
                if d <= self.link_rad * 0.55 and (ally["kind"] == "phalanx" or target["kind"] == "phalanx"):
                    cluster.append(ally)
                    if ally["kind"] == "phalanx":
                        has_phalanx = True
        if has_phalanx and len(cluster) > 1:
            share = (dmg * 0.75) / len(cluster)
            for member in cluster:
                member["hp"] -= share
                member["flash_t"] = 0.12
        else:
            target["hp"] -= dmg
            target["flash_t"] = 0.12

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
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
        self.popups = [
            [p[0], p[1] - dt * 0.9, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.phase == "SHOP":
            self.phase_t += dt
            if self.auto_mode:
                self.auto_shop_t -= dt
                if self.auto_shop_t <= 0:
                    if self.phase_t < 1.6:
                        self.shop_sel = (self.shop_sel + 1) % 3
                        self.auto_shop_t = 0.45
                    else:
                        self._apply_card(self.shop_cards[self.shop_sel], from_user=False)
            return

        sim_dt = dt * (2.0 if self.speed_2x else 1.0)
        self.phase_t += sim_dt
        self.surge_charge = min(1.0, self.surge_charge + sim_dt * 0.22)
        if self.surge_t > 0:
            self.surge_t = max(0.0, self.surge_t - sim_dt)
            self.surge_ring_r += sim_dt * 28.0

        if self.auto_mode and self.surge_charge >= 0.99:
            self._trigger_surge(from_user=False)

        # Build live Phalanx shield links for visual bridges
        self.links = []
        for i, a in enumerate(self.cells):
            if a["kind"] != "phalanx" or a["hp"] <= 0:
                continue
            a_eff = self._effective_team(a)
            for j in range(len(self.cells)):
                if i == j:
                    continue
                b = self.cells[j]
                if b["hp"] <= 0 or self._effective_team(b) != a_eff:
                    continue
                d = math.hypot((a["x"] - b["x"]) * 0.5, a["y"] - b["y"])
                if d <= self.link_rad * 0.55:
                    self.links.append((a["x"], a["y"], b["x"], b["y"], a_eff))
                    if len(self.links) >= 18:
                        break

        # Execute cellular AI rules for each living cell
        new_clones = []
        max_team_cells = 22 if self.h >= 12 else 14
        blue_cnt = sum(1 for c in self.cells if self._effective_team(c) == "blue")
        red_cnt = sum(1 for c in self.cells if self._effective_team(c) == "red")

        for c in self.cells:
            if c["hp"] <= 0:
                continue
            c["flash_t"] = max(0.0, c["flash_t"] - sim_dt)
            c["cd"] = max(0.0, c["cd"] - sim_dt)
            eff = self._effective_team(c)
            boosted = (eff == "blue" and self.surge_t > 0)
            spd_m = 1.55 if boosted else 1.0

            # Find nearest opposing target (Virus prefers non-hijacked!)
            target = None
            best_d = 999.0
            for o in self.cells:
                if o["hp"] <= 0 or self._effective_team(o) == eff:
                    continue
                d = math.hypot((o["x"] - c["x"]) * 0.5, o["y"] - c["y"])
                if c["kind"] == "virus" and not o["hijacked"]:
                    d -= 3.5
                if d < best_d:
                    best_d = d
                    target = o

            # Soft separation force so swarm forms crisp living clusters
            sep_x, sep_y = 0.0, 0.0
            for o in self.cells:
                if o is c or o["hp"] <= 0:
                    continue
                dx = c["x"] - o["x"]
                dy = c["y"] - o["y"]
                d2 = dx * dx * 0.25 + dy * dy
                if 0.001 < d2 < 2.2:
                    inv = 1.0 / math.sqrt(d2)
                    sep_x += dx * inv * 3.8
                    sep_y += dy * inv * 2.2

            # Splitter mitosis rule
            if c["kind"] == "splitter":
                rate = (0.30 * self.mitosis_mult if eff == "blue" else 0.22) * (1.55 if boosted else 1.0)
                c["energy"] += sim_dt * rate
                cur_team_n = blue_cnt if eff == "blue" else red_cnt
                if c["energy"] >= 1.0 and cur_team_n + len(new_clones) < max_team_cells:
                    c["energy"] = 0.0
                    clone = self._make_cell(c["team"], "striker", c["x"] + random.uniform(-1.5, 1.5), c["y"] + random.uniform(-0.6, 0.6))
                    clone["hijacked"] = c["hijacked"]
                    clone["hp"] = c["max_hp"] * 0.72
                    clone["max_hp"] = clone["hp"]
                    new_clones.append(clone)
                    self.mitosis_total += 1
                    self._sparks(c["x"], c["y"], 7, (115, 255, 180), (45, 200, 235))
                    if not self.auto_mode and eff == "blue":
                        self.sfx.play("coin")
                        self._popup(c["x"], max(1.2, c["y"] - 0.5), "MITOSIS!", (120, 255, 185))

            if target is not None:
                dx = target["x"] - c["x"]
                dy = target["y"] - c["y"]
                dist = math.hypot(dx * 0.5, dy) + 0.001
                nx, ny = dx / (dist * 2.0), dy / dist

                if c["kind"] == "sniper":
                    if dist < 5.5:
                        # FLEE / kite backward!
                        vx = -nx * 10.5 * spd_m + sep_x
                        vy = -ny * 4.8 * spd_m + sep_y
                    elif dist > 13.0:
                        vx = nx * 7.0 * spd_m + sep_x
                        vy = ny * 3.5 * spd_m + sep_y
                    else:
                        vx = sep_x * 0.7
                        vy = sep_y * 0.7
                    if c["cd"] <= 0 and dist <= 22.0:
                        c["cd"] = (0.72 if boosted else 1.05)
                        b_spd = 36.0
                        ux, uy = dx / (math.hypot(dx, dy) + 0.001), dy / (math.hypot(dx, dy) + 0.001)
                        b_col = (255, 235, 115) if eff == "blue" else (255, 110, 120)
                        self.bolts.append([c["x"], c["y"], ux * b_spd, uy * b_spd * 0.55, eff, 13.0 if eff == "blue" else 10.0, 1.1, b_col])
                        if not self.auto_mode and eff == "blue":
                            self.sfx.play("laser")
                else:
                    base_spd = {"phalanx": 6.8, "striker": 11.2, "virus": 12.6, "splitter": 7.6}[c["kind"]]
                    vx = nx * base_spd * spd_m + sep_x
                    vy = ny * (base_spd * 0.48) * spd_m + sep_y
                    # Mild rally attraction for Blue cells when far from melee
                    if eff == "blue" and dist > 4.0 and not c["hijacked"]:
                        rx = self.rally_x - c["x"]
                        ry = self.rally_y - c["y"]
                        rd = math.hypot(rx * 0.5, ry) + 0.1
                        vx += (rx / rd) * 2.4
                        vy += (ry / rd) * 1.1

                    if dist <= 1.75 and c["cd"] <= 0:
                        c["cd"] = (0.40 if boosted else 0.58)
                        if c["kind"] == "virus" and not target["hijacked"] and target["kind"] != "phalanx":
                            # GENE HIJACK! Rewrite enemy AI to attack its own team!
                            target["hijacked"] = True
                            target["hp"] = max(target["hp"], target["max_hp"] * 0.65)
                            self.hijack_total += 1
                            self._sparks(target["x"], target["y"], 10, (235, 135, 255), (125, 45, 235))
                            self.border_flash = 0.18
                            self.border_flash_col = 171
                            if not self.auto_mode and eff == "blue":
                                self.sfx.play("slash")
                                self._popup(target["x"], max(1.2, target["y"] - 0.5), "HIJACK!", (225, 115, 255))
                        else:
                            dmg = {"phalanx": 11.0, "striker": 12.5, "virus": 9.5, "splitter": 8.0}[c["kind"]]
                            if boosted:
                                dmg *= 1.3
                            self._apply_damage(target, dmg, eff)
                            self._sparks(target["x"], target["y"], 4, (130, 240, 255) if eff == "blue" else (255, 105, 120))

                c["x"] = max(self.arena_l + 1.2, min(self.arena_r - 1.2, c["x"] + vx * sim_dt))
                c["y"] = max(self.arena_top + 0.4, min(self.arena_bot - 0.4, c["y"] + vy * sim_dt))

        self.cells.extend(new_clones)

        # Update Sniper Bio-Bolts
        kept_bolts = []
        for b in self.bolts:
            b[0] += b[2] * sim_dt
            b[1] += b[3] * sim_dt
            b[6] -= sim_dt
            if b[6] <= 0 or b[0] < self.arena_l or b[0] > self.arena_r or b[1] < self.arena_top or b[1] > self.arena_bot:
                continue
            hit = False
            for o in self.cells:
                if o["hp"] <= 0 or self._effective_team(o) == b[4]:
                    continue
                if abs(o["x"] - b[0]) <= 1.6 and abs(o["y"] - b[1]) <= 0.75:
                    self._apply_damage(o, b[5], b[4])
                    self._sparks(o["x"], o["y"], 5, b[7], (255, 85, 95))
                    hit = True
                    break
            if not hit:
                kept_bolts.append(b)
        self.bolts = kept_bolts

        # Remove dead cells with bio-pop sparks
        alive = []
        for c in self.cells:
            if c["hp"] <= 0:
                eff = self._effective_team(c)
                self._sparks(c["x"], c["y"], 9, (255, 180, 120) if eff == "red" else (115, 225, 255), (190, 35, 75))
                if eff == "red":
                    self.score += 25
            else:
                alive.append(c)
        self.cells = alive

        # Check wave win / loss
        eff_blue = sum(1 for c in self.cells if self._effective_team(c) == "blue")
        eff_red = sum(1 for c in self.cells if self._effective_team(c) == "red")
        if eff_red == 0 and eff_blue > 0:
            self.wins += 1
            bonus = 150 * self.wave + eff_blue * 20
            self.score += bonus
            if not self.auto_mode:
                self.best = max(self.best, int(self.score))
                self.sfx.play("win")
            self.border_flash = 0.30
            self.border_flash_col = 82
            self._sparks(self.w * 0.5, (self.arena_top + self.arena_bot) * 0.5, 22, (125, 255, 195), (75, 200, 255))
            self._enter_shop()
        elif eff_blue == 0:
            self.hitstop_t = 0.055
            self.shake_t = 0.28
            self.shake_mag = 1.4
            self.border_flash = 0.32
            self.border_flash_col = 196
            if not self.auto_mode:
                self.best = max(self.best, int(self.score))
                self.sfx.play("crash")
                self.crash_timer = 0.45
                if download_done:
                    self.crashed_after_done = True
            self.score = 0.0
            self.wins = 0
            self.roster = {"phalanx": 2, "virus": 1, "splitter": 1, "sniper": 1, "striker": 2}
            self.mitosis_mult = 1.0
            self.hp_mult = 1.0
            self.link_rad = 6.5
            self._spawn_wave(1)

    def render(self, use_color):
        w, h = self.w, self.h
        self._compute_arena()
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        # Deep bioluminescent Petri agar background
        bgs = [[[7, 11, 19] if r == 0 else [5, 10 + (r % 2), 16 + min(10, r // 2)] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min, r_max = max(1, r0 - rad_r), min(h - 2, r0 + rad_r)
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

        def put_str(r, c, txt, fg, shake=False, bg_override=None):
            for i, ch in enumerate(txt):
                if c + i < w - 1:
                    put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)

        # Draw glowing Petri dish rim around arena_top..arena_bot
        rim_c = (38, 92, 118)
        for rr in range(self.arena_top, self.arena_bot + 1):
            put(rr, self.arena_l - 1, "╭" if rr == self.arena_top else ("╰" if rr == self.arena_bot else "│"), rim_c, shake=False)
            put(rr, self.arena_r + 1, "╮" if rr == self.arena_top else ("╯" if rr == self.arena_bot else "│"), rim_c, shake=False)
            # Subtle agar nutrient speckles
            if rr % 2 == 1:
                for cc in range(self.arena_l + 3, self.arena_r - 2, 9):
                    put(rr, cc, "·", (16, 36, 48), shake=False)

        # Draw expanding Pheromone Surge wave ring!
        if self.surge_t > 0:
            ox, oy = self.surge_origin
            steps = 36
            for i in range(steps):
                ang = (2.0 * math.pi * i) / steps
                rx = int(round(ox + math.cos(ang) * self.surge_ring_r))
                ry = int(round(oy + math.sin(ang) * self.surge_ring_r * 0.44))
                if self.arena_top <= ry <= self.arena_bot and self.arena_l <= rx <= self.arena_r:
                    sc = _lerp_rgb((255, 240, 125), (75, 235, 255), 1.0 - min(1.0, self.surge_t / 2.4))
                    add_glow(ry, rx, sc, 1, 2, 0.25)
                    put(ry, rx, "◦" if False else "·", sc)

        # Draw Rally Pheromone Beacon in BATTLE
        if self.phase == "BATTLE":
            rx, ry = int(round(self.rally_x)), int(round(self.rally_y))
            b_col = _lerp_rgb((65, 195, 225), (255, 235, 115), pulse if self.surge_charge >= 0.99 else 0.15)
            add_glow(ry, rx, b_col, 1, 3, 0.18)
            put(ry, rx, "+", b_col)

        # Draw Phalanx Linked-Shield energy bridges!
        for x1, y1, x2, y2, eff in self.links:
            mx = int(round((x1 + x2) * 0.5))
            my = int(round((y1 + y2) * 0.5))
            lcol = (75, 225, 255) if eff == "blue" else (255, 95, 115)
            if self.arena_top <= my <= self.arena_bot and self.arena_l <= mx <= self.arena_r:
                put(my, mx, "─" if abs(x1 - x2) > abs(y1 - y2) * 2 else "·", lcol)

        # Draw Sniper Bio-Bolts
        for b in self.bolts:
            bx, by = int(round(b[0])), int(round(b[1]))
            if self.arena_top <= by <= self.arena_bot and self.arena_l <= bx <= self.arena_r:
                add_glow(by, bx, b[7], 1, 2, 0.28)
                put(by, bx, "─" if abs(b[2]) > abs(b[3]) else "·", b[7])

        # Draw all Swarm Cells with bioluminescent TrueColor radial glow!
        for c in self.cells:
            cx, cy = int(round(c["x"])), int(round(c["y"]))
            if not (self.arena_top <= cy <= self.arena_bot and self.arena_l <= cx <= self.arena_r):
                continue
            eff = self._effective_team(c)
            g_pair = CELL_GLYPHS[c["kind"]]
            ch = g_pair[0] if eff == "blue" else g_pair[1]
            if c["flash_t"] > 0:
                fg = (255, 255, 255)
                glow_c = (255, 240, 180)
            elif c["hijacked"]:
                fg = _lerp_rgb((205, 85, 255), (255, 175, 255), pulse)
                glow_c = (210, 65, 255)
            elif eff == "blue":
                fg = {
                    "phalanx": (95, 235, 255),
                    "virus": (195, 125, 255),
                    "splitter": (105, 255, 185),
                    "sniper": (255, 235, 115),
                    "striker": (90, 195, 255),
                }[c["kind"]]
                glow_c = (55, 175, 255) if c["kind"] != "splitter" else (55, 235, 165)
            else:
                fg = {
                    "phalanx": (255, 120, 95),
                    "virus": (255, 80, 195),
                    "splitter": (255, 165, 95),
                    "sniper": (255, 210, 115),
                    "striker": (255, 75, 95),
                }[c["kind"]]
                glow_c = (245, 55, 85)
            add_glow(cy, cx, glow_c, 1, 3, 0.30)
            put(cy, cx, ch, fg)

        # Overlay GENOME SHOP CARDS during SHOP phase!
        if self.phase == "SHOP" and self.shop_cards:
            ah = self.arena_bot - self.arena_top + 1
            mid_y = self.arena_top + ah // 2
            card_w = min(28, max(15, (w - 8) // 3))
            gap = 2
            total_w = card_w * 3 + gap * 2
            x0 = max(2, (w - total_w) // 2)
            hdr = f"══ WAVE {self.wave} CLEARED! SPLICE GENOME FOR WAVE {self.wave + 1} ══"
            hdr_r = max(self.arena_top, mid_y - (3 if ah >= 7 else 2))
            put_str(hdr_r, max(2, (w - len(hdr)) // 2), hdr[: w - 4], (125, 255, 185))

            for ci, card in enumerate(self.shop_cards):
                sel = (ci == self.shop_sel)
                cx0 = x0 + ci * (card_w + gap)
                c_fg = card["rgb"] if sel else (120, 140, 165)
                c_bg = (18, 42, 56) if sel else (12, 18, 28)
                if sel:
                    add_glow(mid_y, cx0 + card_w // 2, card["rgb"], 2, card_w // 2, 0.30)
                title_s = f"{'▸' if sel else ' '}{card['glyph']} {card['title']}"[: card_w - 2]
                rule_s = card["rule"][: card_w - 2]
                if ah >= 6:
                    top_b = "╭" + ("─" * (card_w - 2)) + "╮"
                    bot_b = "╰" + ("─" * (card_w - 2)) + "╯"
                    put_str(mid_y - 1, cx0, top_b, c_fg, bg_override=c_bg)
                    put_str(mid_y, cx0, "│" + title_s.ljust(card_w - 2) + "│", (255, 255, 255) if sel else c_fg, bg_override=c_bg)
                    put_str(mid_y + 1, cx0, "│" + rule_s.ljust(card_w - 2) + "│", c_fg, bg_override=c_bg)
                    put_str(mid_y + 2, cx0, bot_b, c_fg, bg_override=c_bg)
                else:
                    put_str(mid_y, cx0, title_s.ljust(card_w), (255, 255, 255) if sel else c_fg, bg_override=c_bg)
                    if mid_y + 1 <= self.arena_bot:
                        put_str(mid_y + 1, cx0, rule_s.ljust(card_w), c_fg, bg_override=c_bg)

        # Dedicated Live Genome Rule Matrix (when height >= 13!)
        if self.show_matrix:
            my = self.arena_bot + 1
            put_str(my, 2, "─" * max(10, w - 4), (36, 68, 92))
            if my + 1 < h - 1:
                put_str(
                    my + 1,
                    2,
                    f"GENOME ROSTER: ◆Phalanx:{self.roster['phalanx']}  ¤Virus:{self.roster['virus']}  ◎Split:{self.roster['splitter']}  ▸Snipe:{self.roster['sniper']}  ●Strike:{self.roster['striker']}"[: w - 4],
                    (125, 225, 250),
                )
            if my + 2 < h - 1:
                put_str(
                    my + 2,
                    2,
                    f"RULES: ◆LINK_SHIELD(r={self.link_rad:.1f}) · ¤HIJACK({self.hijack_total}) · ◎MITOSIS(x{self.mitosis_mult:.1f}, +{self.mitosis_total}) · ▸KITE+LASER"[: w - 4],
                    (140, 175, 205),
                )

        # Particles & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px))))
            col = _lerp_rgb((25, 35, 55), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Bottom playfield row (h - 1): Pheromone gauge / Shop hint
        if self.phase == "SHOP":
            st_line = f"[←/→] PICK GENOME CARD · [Space] SPLICE & LAUNCH WAVE {self.wave + 1}"
            st_col = (125, 255, 185)
        else:
            p_bars = int(round(self.surge_charge * 8))
            p_meter = ("█" * p_bars) + ("░" * (8 - p_bars))
            ready = "READY [Space]!" if self.surge_charge >= 0.99 else "CHARGING"
            st_line = f"PHEROMONE [{p_meter}] {ready} · HIJACK:{self.hijack_total} · MITOSIS:{self.mitosis_total}"
            st_col = (255, 235, 115) if self.surge_charge >= 0.99 else (115, 210, 235)
        put_str(h - 1, 1, st_line[: max(1, w - 2)], st_col)

        # Row 0: Top HUD
        b_cnt = sum(1 for c in self.cells if self._effective_team(c) == "blue")
        r_cnt = sum(1 for c in self.cells if self._effective_team(c) == "red")
        spd_s = " 2x" if self.speed_2x else ""
        left_h = (
            f"AUTOWAR // CELL · W{self.wave}{spd_s}"
            if not self.auto_mode
            else f"AUTO DEMO · AUTOWAR W{self.wave}"
        )
        right_h = f"BLU {b_cnt:02d} vs RED {r_cnt:02d} · BEST {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            left_h = left_h[: max(8, w - len(right_h) - 3)]
        put_str(0, 1, left_h, (95, 235, 255))
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            if rhx + i < w:
                put(0, rhx + i, ch, (255, 225, 110), shake=False)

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

        # Bottom rail (row height + 1): Blue vs Red Swarm Biomass Tug-of-War!
        b_hp = sum(c["hp"] for c in self.cells if self._effective_team(c) == "blue")
        r_hp = sum(c["hp"] for c in self.cells if self._effective_team(c) == "red")
        tot_hp = max(1.0, b_hp + r_hp)
        b_fill = int(round((b_hp / tot_hp) * w))
        b_fill = max(0, min(w, b_fill))
        r_fill = w - b_fill
        if not use_color:
            rows.append(("━" * b_fill) + ("─" * r_fill))
            return rows
        rail = []
        if b_fill > 0:
            rail.append(f"\x1b[38;2;85;225;255;48;2;12;30;48m{'━' * b_fill}")
        if r_fill > 0:
            rail.append(f"\x1b[38;2;255;85;105;48;2;42;14;22m{'━' * r_fill}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
