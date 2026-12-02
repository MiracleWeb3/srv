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


_SPARK_BARS = "▁▂▃▄▅▆▇█"


class Game:
    TITLE = "SIGKILL // ROOTKIT"
    CONTROLS = "[←→] Узел · [Space] Эксплойт · [↑] Nice · [↓] DD-Stun · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22+ playfield rows
        self.sfx = sfx

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.best = 0
        self.border_flash = 0.0
        self.border_flash_col = 51

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._reset_run()

    def _build_network(self):
        w, h = self.w, self.h
        has_console = h >= 12
        g_top = 1
        g_bot = (h - 4) if has_console else (h - 1)
        g_span = max(4, g_bot - g_top)

        if h < 10:
            r_top = 2
            r_mid = 3
            r_bot = min(h - 1, 5)
        else:
            r_mid = g_top + g_span // 2
            r_top = max(g_top + 2, g_top + g_span // 4)
            r_bot = min(g_bot - 1, g_bot - g_span // 4)
            if r_bot <= r_mid:
                r_bot = min(g_bot, r_mid + 2)
            if r_top >= r_mid:
                r_top = max(g_top + 1, r_mid - 2)

        c0 = max(6, int(round(w * 0.10)))
        c1 = max(c0 + 11, int(round(w * 0.32)))
        c2 = max(c1 + 12, int(round(w * 0.60)))
        c3 = min(w - 7, max(c2 + 12, int(round(w * 0.87))))

        self.nodes = [
            {"name": "GW", "r": r_mid, "c": c0, "prog": 1.0, "owned": True, "oom_t": 0.0, "noise": 0.0},
            {"name": "WEB", "r": r_top, "c": c1, "prog": 0.0, "owned": False, "oom_t": 0.0, "noise": 0.0},
            {"name": "DB", "r": r_bot, "c": c1, "prog": 0.0, "owned": False, "oom_t": 0.0, "noise": 0.0},
            {"name": "AUTH", "r": r_top, "c": c2, "prog": 0.0, "owned": False, "oom_t": 0.0, "noise": 0.0},
            {"name": "CRON", "r": r_bot, "c": c2, "prog": 0.0, "owned": False, "oom_t": 0.0, "noise": 0.0},
            {"name": "VAULT", "r": r_mid, "c": c3, "prog": 0.0, "owned": False, "oom_t": 0.0, "noise": 0.0},
        ]
        self.edges = [
            (0, 1), (0, 2),
            (1, 3), (2, 4),
            (1, 4), (2, 3),
            (3, 5), (4, 5),
        ]
        self.adj = {i: [] for i in range(6)}
        for u, v in self.edges:
            self.adj[u].append(v)
            self.adj[v].append(u)

        self.selected = 1
        self.active_node = None
        self.nice_mode = False
        self.dd_cd = 0.0

        self.wd_from = 5
        self.wd_to = 3
        self.wd_prog = 0.0
        self.wd_stun = 0.0
        self.wd_x = float(self.nodes[5]["c"])
        self.wd_y = float(self.nodes[5]["r"])

        self.cron_node = 1
        self.cron_t = 4.6
        self.cron_wait = 0.0

    def _reset_run(self):
        self.score = 0.0
        self.sector = 1
        self.vaults = 0
        self.ghost_streak = 0
        self.alert = 8.0
        self.cpu_hist = [0.15] * 36
        self.hist_t = 0.0
        self.auto_think_t = 0.35
        self.last_event = "READY: SELECT REACHABLE NODE -> [Space] EXPLOIT"
        self.particles = []
        self.popups = []
        self._build_network()

    def _sparks(self, x, y, count, rgb0, rgb1=(40, 20, 65)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.45)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        x = max(1.0, min(float(self.w - len(txt) - 1), float(x)))
        y = max(1.1, min(float(self.h - 1.1), float(y)))
        self.popups.append([x, y, txt, 0.85, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        self.ever_played = True
        if self.auto_mode:
            self.auto_mode = False
            self.crash_timer = 0.0
            self._reset_run()

    def _is_reachable(self, idx):
        if self.nodes[idx]["owned"]:
            return False
        return any(self.nodes[nb]["owned"] for nb in self.adj[idx])

    def _first_reachable(self):
        for i in range(1, 6):
            if self._is_reachable(i):
                return i
        return None

    def _trigger_exploit(self, from_user=False):
        idx = self.selected
        if self.active_node == idx:
            self.active_node = None
            self.last_event = f"PIPE DETACHED FROM [{self.nodes[idx]['name']}]"
            if from_user:
                self.sfx.play("select")
            return
        if not self._is_reachable(idx):
            nxt = self._first_reachable()
            if nxt is None:
                return
            self.selected = nxt
            idx = nxt
        self.active_node = idx
        n = self.nodes[idx]
        if self.cron_node == idx:
            self.last_event = f"CRON MASK ACTIVE ON [{n['name']}] — ZERO NOISE EXPLOIT!"
        else:
            self.last_event = f"EXPLOITING [{n['name']}] ({'NICE -n 19 STEALTH' if self.nice_mode else 'RAW HIGH-NOISE'})"
        if from_user:
            self.sfx.play("laser" if self.cron_node == idx else "select")
            if self.cron_node == idx:
                self._popup(n["c"] - 4, n["r"] - 1, "CRON MASK!", (85, 255, 145))
            else:
                self._popup(n["c"] - 4, n["r"] - 1, f"EXEC {n['name']}", (255, 220, 95))

    def _deploy_dd(self, from_user=False):
        if self.dd_cd > 0:
            return
        idx = self.selected
        self.dd_cd = 5.5
        n = self.nodes[idx]
        n["oom_t"] = 4.8
        self._sparks(n["c"], n["r"], 14, (235, 140, 255), (115, 35, 195))
        self.border_flash = 0.16
        self.border_flash_col = 135
        if math.hypot((self.wd_x - n["c"]) * 0.5, self.wd_y - n["r"]) <= 5.5 or self.wd_to == idx:
            self.wd_stun = max(self.wd_stun, 3.8)
            self.hitstop_t = 0.045
            self._shake(0.20, 1.1)
            self.last_event = f"dd if=/dev/zero -> WATCHDOG OOM-SWAPPED AT [{n['name']}]!"
            if from_user:
                self.sfx.play("boost")
                self._popup(n["c"] - 4, n["r"] - 1, "OOM STUN!", (225, 130, 255))
        else:
            self.last_event = f"dd OOM DECOY ARMED ON [{n['name']}] (4.8s)"
            if from_user:
                self.sfx.play("deflect")
                self._popup(n["c"] - 3, n["r"] - 1, "DD TRAP!", (210, 125, 255))

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.selected = (self.selected - 1) % 6
            self.sfx.play("select")
        elif action == "right":
            self.selected = (self.selected + 1) % 6
            self.sfx.play("select")
        elif action == "action":
            self._trigger_exploit(from_user=True)
        elif action == "jump":
            self.nice_mode = not self.nice_mode
            self.sfx.play("slowmo")
            n = self.nodes[self.selected]
            lbl = "NICE -n 19" if self.nice_mode else "RAW SPEED"
            self.last_event = f"PRIORITY SWITCHED: {lbl}"
            self._popup(n["c"] - 4, max(1.1, n["r"] - 1), lbl, (95, 235, 255) if self.nice_mode else (255, 185, 75))
        elif action in ("down", "slow"):
            self._deploy_dd(from_user=True)

    @staticmethod
    def _bresenham(x0, y0, x1, y1):
        pts = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        for _ in range(160):
            pts.append((x, y))
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x += sx
            if e2 <= dx:
                err += dx
                y += sy
        return pts

    def _pick_wd_target(self, cur):
        target = None
        if self.active_node is not None and self.active_node != self.cron_node:
            target = self.active_node
        else:
            best_n = 0.22
            for i, nd in enumerate(self.nodes):
                if nd["noise"] > best_n:
                    best_n = nd["noise"]
                    target = i
        if target is not None and target != cur:
            q = [(cur, None)]
            seen = {cur}
            head = 0
            while head < len(q):
                u, first_hop = q[head]
                head += 1
                for v in self.adj[u]:
                    if v in seen:
                        continue
                    hop = v if first_hop is None else first_hop
                    if v == target:
                        return hop
                    seen.add(v)
                    q.append((v, hop))
        cands = [v for v in self.adj[cur] if v != 0] or self.adj[cur]
        return random.choice(cands)

    def _crack_node(self, idx):
        nd = self.nodes[idx]
        masked = (self.cron_node == idx)
        nd["owned"] = True
        nd["prog"] = 1.0
        nd["noise"] = 0.0
        self.active_node = None
        if masked or self.alert < 35.0:
            self.ghost_streak += 1

        if idx == 5:
            self.vaults += 1
            stealth_bonus = int(max(0.0, 100.0 - self.alert) * 2.5)
            mult = 1.0 + min(1.5, self.ghost_streak * 0.15)
            pts = int((450 + self.sector * 150 + stealth_bonus) * mult)
            self.score += pts
            self.sector += 1
            self.alert = max(5.0, self.alert * 0.35)
            self.hitstop_t = 0.065
            self._shake(0.32, 1.5)
            self.border_flash = 0.28
            self.border_flash_col = 82
            self._sparks(nd["c"], nd["r"], 26, (175, 255, 195), (45, 235, 145))
            self.last_event = f"KERNEL VAULT BREACHED! +{pts} (GHOST x{max(1, self.ghost_streak)}) -> NET {self.sector}"
            if not self.auto_mode:
                self.sfx.play("win")
                self._popup(nd["c"] - 9, max(1.4, nd["r"] - 1), f"VAULT ROOT +{pts}!", (130, 255, 170))
            self._build_network()
        else:
            pts = int((110 + self.sector * 25) * (1.35 if masked else 1.0))
            self.score += pts
            self.hitstop_t = 0.030
            self._shake(0.12, 0.7)
            self.border_flash = 0.14
            self.border_flash_col = 51
            self._sparks(nd["c"], nd["r"], 12, (140, 255, 225), (35, 175, 155))
            self.last_event = f"ROOT ACCESS ON [{nd['name']}] +{pts}{' (CRON STEALTH!)' if masked else ''}"
            if not self.auto_mode:
                self.sfx.play("coin")
                self._popup(nd["c"] - 4, max(1.1, nd["r"] - 1), f"ROOT +{pts}", (95, 255, 190))
            nxt = self._first_reachable()
            if nxt is not None:
                self.selected = nxt

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.dd_cd = max(0.0, self.dd_cd - dt)
        self.wd_stun = max(0.0, self.wd_stun - dt)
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
            [p[0], p[1] - dt * 1.15, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # CRON green mask window rotation
        if self.cron_node is not None:
            self.cron_t -= dt
            if self.cron_t <= 0 or self.nodes[self.cron_node]["owned"]:
                self.cron_node = None
                self.cron_wait = 1.0
        else:
            self.cron_wait -= dt
            if self.cron_wait <= 0:
                unowned = [i for i in range(1, 6) if not self.nodes[i]["owned"]]
                if unowned:
                    reach = [i for i in unowned if self._is_reachable(i)]
                    self.cron_node = random.choice(reach if reach else unowned)
                    self.cron_t = 4.8

        for nd in self.nodes:
            nd["oom_t"] = max(0.0, nd["oom_t"] - dt)
            nd["noise"] = max(0.0, nd["noise"] - dt * 0.28)

        # Autopilot tactical AI
        if self.auto_mode:
            self.auto_think_t -= dt
            if self.auto_think_t <= 0:
                self.auto_think_t = 0.35
                reach = [i for i in range(1, 6) if self._is_reachable(i)]
                if reach:
                    if self.cron_node in reach:
                        best_i = self.cron_node
                    else:
                        best_i = max(
                            reach,
                            key=lambda i: math.hypot(self.nodes[i]["c"] - self.wd_x, (self.nodes[i]["r"] - self.wd_y) * 2.5),
                        )
                    self.selected = best_i
                    self.active_node = best_i
                    wd_dist = math.hypot((self.nodes[best_i]["c"] - self.wd_x) * 0.5, self.nodes[best_i]["r"] - self.wd_y)
                    self.nice_mode = (self.cron_node != best_i) and (wd_dist < 11.0 or self.alert > 48.0)
                    if (wd_dist < 7.5 or self.wd_to == best_i) and self.dd_cd <= 0 and self.cron_node != best_i:
                        self._deploy_dd(False)

        # Active exploit progression
        cur_load = 0.12
        if self.active_node is not None:
            nd = self.nodes[self.active_node]
            if nd["owned"]:
                self.active_node = None
            else:
                masked = (self.cron_node == self.active_node)
                diff = 1.65 if self.active_node == 5 else (1.18 if self.active_node in (3, 4) else 0.88)
                spd = 0.44 / diff
                if masked:
                    spd *= 1.70
                elif self.nice_mode:
                    spd *= 0.62
                nd["prog"] = min(1.0, nd["prog"] + spd * dt)
                if masked:
                    cur_load = 0.28
                    nd["noise"] = max(0.0, nd["noise"] - dt * 0.4)
                else:
                    noise_rate = 0.22 if self.nice_mode else 0.72
                    alert_rate = 4.0 if self.nice_mode else 12.5
                    nd["noise"] = min(1.0, nd["noise"] + noise_rate * dt)
                    self.alert = min(100.0, self.alert + alert_rate * dt)
                    cur_load = 0.45 if self.nice_mode else 0.92
                if random.random() < 0.28:
                    col = (75, 255, 145) if masked else ((85, 225, 255) if self.nice_mode else (255, 205, 75))
                    self._sparks(nd["c"], nd["r"], 1, col, (30, 50, 85))
                if nd["prog"] >= 1.0:
                    self._crack_node(self.active_node)
        else:
            self.alert = max(0.0, self.alert - dt * 11.5)

        # WATCHDOG movement along graph edges
        if self.wd_stun <= 0:
            wd_spd = 0.52 + self.sector * 0.08 + (self.alert * 0.004)
            self.wd_prog += dt * wd_spd
            if self.wd_prog >= 1.0:
                self.wd_prog = 0.0
                arrived = self.wd_to
                self.wd_from = arrived
                if self.nodes[arrived]["oom_t"] > 0:
                    self.wd_stun = 3.8
                    self.nodes[arrived]["oom_t"] = 0.0
                    self.score += 85
                    self.hitstop_t = 0.042
                    self._shake(0.18, 1.0)
                    self.border_flash = 0.18
                    self.border_flash_col = 135
                    self._sparks(self.nodes[arrived]["c"], self.nodes[arrived]["r"], 14, (235, 150, 255), (125, 35, 205))
                    self.last_event = f"WATCHDOG CAUGHT IN OOM TRAP AT [{self.nodes[arrived]['name']}] +85!"
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.nodes[arrived]["c"] - 4, max(1.1, self.nodes[arrived]["r"] - 1), "WD OOM +85!", (225, 140, 255))
                elif self.active_node == arrived and self.cron_node != arrived:
                    self.active_node = None
                    self.ghost_streak = 0
                    self.nodes[arrived]["prog"] = max(0.0, self.nodes[arrived]["prog"] - 0.35)
                    self.alert = min(100.0, self.alert + (18.0 if self.auto_mode else 34.0))
                    self.hitstop_t = 0.048
                    self._shake(0.24, 1.35)
                    self.border_flash = 0.24
                    self.border_flash_col = 196
                    self._sparks(self.nodes[arrived]["c"], self.nodes[arrived]["r"], 14, (255, 215, 155), (255, 35, 65))
                    self.last_event = f"!! SIGKILL INTERCEPT AT [{self.nodes[arrived]['name']}] — TRACE SPIKED !!"
                    if not self.auto_mode:
                        self.sfx.play("deflect")
                        self._popup(self.nodes[arrived]["c"] - 4, max(1.1, self.nodes[arrived]["r"] - 1), "SIGKILL HIT!", (255, 85, 105))
                self.wd_to = self._pick_wd_target(arrived)

        nf = self.nodes[self.wd_from]
        nt = self.nodes[self.wd_to]
        self.wd_x = nf["c"] + (nt["c"] - nf["c"]) * self.wd_prog
        self.wd_y = nf["r"] + (nt["r"] - nf["r"]) * self.wd_prog

        self.hist_t += dt
        if self.hist_t >= 0.09:
            self.hist_t = 0.0
            jitter = random.uniform(-0.08, 0.08)
            val = max(0.05, min(1.0, cur_load + self.alert * 0.004 + jitter))
            self.cpu_hist.append(val)
            if len(self.cpu_hist) > 64:
                self.cpu_hist.pop(0)

        if self.alert >= 99.9:
            if self.auto_mode:
                self.alert = 30.0
            else:
                self.best = max(self.best, int(self.score))
                self.crash_timer = 0.55
                self.sfx.play("crash")
                self.border_flash = 0.30
                self.border_flash_col = 196
                if download_done:
                    self.crashed_after_done = True
                self._reset_run()

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def render(self, use_color):
        w, h = self.w, self.h
        has_console = h >= 12
        card_mode = h >= 11
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        alert_tint = int((self.alert / 100.0) * 16)
        bgs = [
            [[9, 12, 18] if r == 0 else [_clamp(6 + alert_tint), 10, 15 + min(10, r // 2)] for _ in range(w)]
            for r in range(h)
        ]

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

        def put_str(r, c, s, fg, shake=True):
            for i, ch in enumerate(s):
                put(r, c + i, ch, fg, shake=shake)

        pulse = 0.5 + 0.5 * math.sin(self.t * 9.0)

        # Draw network graph edges first (highlight active pipe AND WATCHDOG hunting wire!)
        for u, v in self.edges:
            nu, nv = self.nodes[u], self.nodes[v]
            pts = self._bresenham(nu["c"], nu["r"], nv["c"], nv["r"])
            both_owned = nu["owned"] and nv["owned"]
            is_pipe = (
                self.active_node is not None
                and ((u == self.active_node and nv["owned"]) or (v == self.active_node and nu["owned"]))
            )
            is_wd_wire = (
                self.wd_stun <= 0
                and ((u == self.wd_from and v == self.wd_to) or (v == self.wd_from and u == self.wd_to))
            )
            if is_pipe:
                masked = (self.cron_node == self.active_node)
                ecol = (75, 255, 145) if masked else ((75, 220, 255) if self.nice_mode else (255, 195, 65))
            elif is_wd_wire:
                ecol = (225, 65, 95)
            elif both_owned:
                ecol = (40, 175, 130)
            else:
                ecol = (42, 56, 78)

            pkt_idx = int((self.t * 16.0) % max(1, len(pts)))
            for i, (lx, ly) in enumerate(pts):
                if not (1 <= ly < h and 0 <= lx < w):
                    continue
                if i > 0:
                    dx = lx - pts[i - 1][0]
                    dy = ly - pts[i - 1][1]
                    ch = "─" if dy == 0 else ("│" if dx == 0 else ("╲" if (dx * dy > 0) else "╱"))
                else:
                    ch = "─"
                if is_pipe and (i == pkt_idx or i == (pkt_idx + len(pts) // 2) % len(pts)):
                    put(ly, lx, "•", (255, 255, 255))
                    add_glow(ly, lx, ecol, 1, 2, 0.34)
                else:
                    put(ly, lx, ch, ecol)
                    if (is_pipe or is_wd_wire) and i % 3 == 0:
                        add_glow(ly, lx, ecol, 1, 1, 0.16)

        # Sparks (drawn under host node cards so node labels stay razor-sharp!)
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Draw Host Nodes (rich 3-row boxed cards when h >= 11, crisp badge when compact)
        for i, nd in enumerate(self.nodes):
            r, c = nd["r"], nd["c"]
            is_sel = (i == self.selected)
            is_act = (i == self.active_node)
            is_cron = (i == self.cron_node)
            is_oom = (nd["oom_t"] > 0)
            is_wd_target = (i == self.wd_to and self.wd_stun <= 0 and not nd["owned"])
            reach = self._is_reachable(i)

            if is_oom:
                glow = (205, 85, 255)
                col = (235, 160, 255)
            elif is_cron:
                glow = (45, 255, 120)
                col = (150, 255, 185)
            elif nd["owned"]:
                glow = (45, 235, 165)
                col = (110, 255, 200)
            elif is_act:
                glow = (85, 220, 255) if self.nice_mode else (255, 190, 55)
                col = (195, 245, 255) if self.nice_mode else (255, 235, 130)
            elif reach:
                glow = (95, 165, 235)
                col = (185, 215, 245)
            else:
                glow = (45, 55, 85)
                col = (105, 120, 150)

            strength = (0.44 if is_cron or is_act or is_oom else 0.25) + (0.12 * pulse if is_sel or is_cron else 0.0)
            add_glow(r, c, glow, 2 if card_mode else 1, 5 if card_mode else 4, strength)

            if is_oom:
                tag = "OOM!"
                tcol = (235, 135, 255)
            elif is_cron:
                tag = "CRON"
                tcol = (85, 255, 145)
            elif nd["owned"]:
                tag = "ROOT"
                tcol = (65, 225, 155)
            elif nd["prog"] > 0.01:
                filled = int(round(nd["prog"] * 5)) if card_mode else int(round(nd["prog"] * 4))
                bars = 5 if card_mode else 4
                tag = ("▓" * filled) + ("░" * (bars - filled))
                tcol = (255, 215, 85) if not self.nice_mode else (95, 235, 255)
            elif i == 5:
                tag = "LOCK"
                tcol = (255, 120, 95)
            elif reach:
                tag = "OPEN"
                tcol = (145, 195, 245)
            else:
                tag = "----"
                tcol = (75, 88, 112)

            if card_mode:
                # 3-row boxed host node card: ┌─AUTH─┐ / │ ▓▓▓░ │ / └CRON──┘
                bw = 9
                x0 = max(0, min(w - bw, c - bw // 2))
                tl, tr, bl, br, hz, vt = ("╔", "╗", "╚", "╝", "═", "║") if is_sel else ("┌", "┐", "└", "┘", "─", "│")
                bcol = (255, 245, 135) if is_sel else col
                nm = nd["name"][:5]
                pl = (bw - 2 - len(nm)) // 2
                pr = bw - 2 - len(nm) - pl
                put_str(r - 1, x0, tl + hz * pl + nm + hz * pr + tr, bcol)
                put_str(r - 1, x0 + 1 + pl, nm, (255, 255, 255) if is_sel else col)
                mid_s = tag.center(bw - 2)[: bw - 2]
                put(r, x0, vt, bcol)
                put_str(r, x0 + 1, mid_s, tcol)
                put(r, x0 + bw - 1, vt, bcol)
                warn_mark = "!WD!" if is_wd_target else ("EXEC" if is_act else "")
                if warn_mark:
                    wl = (bw - 2 - len(warn_mark)) // 2
                    wr = bw - 2 - len(warn_mark) - wl
                    put_str(r + 1, x0, bl + hz * wl + warn_mark + hz * wr + br, bcol)
                    put_str(r + 1, x0 + 1 + wl, warn_mark, (255, 85, 105) if is_wd_target else (255, 225, 95))
                else:
                    put_str(r + 1, x0, bl + hz * (bw - 2) + br, bcol)
            else:
                lbl = f"[{nd['name']}]"
                if is_sel:
                    lbl = f"▸{lbl}◂"
                start_c = c - len(lbl) // 2
                for k, ch in enumerate(lbl):
                    ch_col = (255, 250, 145) if (is_sel and ch in ("▸", "◂")) else col
                    put(r, start_c + k, ch, ch_col)
                sub_r = r + 1 if r < h - 1 else r - 1
                sub_tag = "!WD!" if (is_wd_target and not is_cron and nd["prog"] < 0.01) else tag
                sub_col = (255, 80, 100) if sub_tag == "!WD!" else tcol
                sc = c - len(sub_tag) // 2
                put_str(sub_r, sc, sub_tag, sub_col)

        # Draw Roaming Crimson WATCHDOG Daemon
        wdr, wdc = int(round(self.wd_y)), int(round(self.wd_x))
        if self.wd_stun > 0:
            add_glow(wdr, wdc, (195, 85, 255), 2, 4, 0.45)
            put_str(wdr, wdc - 1, "✕ZZ", (235, 165, 255))
        else:
            add_glow(wdr, wdc, (255, 35, 65), 2, 4, 0.48 + 0.16 * pulse)
            for k, ch in enumerate("◈WD"):
                put(wdr, wdc - 1 + k, ch, (255, 235, 150) if k == 0 else (255, 65, 95))

        # Tall-mode Live Kernel Pipe & Daemon Console (bottom 3 playfield rows when h >= 12)
        if has_console:
            cr = h - 3
            put_str(cr, 0, "─" * w, (45, 62, 92), shake=False)
            if self.active_node is not None:
                an = self.nodes[self.active_node]
                filt = " | cron-mask" if self.cron_node == self.active_node else (" | nice -n 19" if self.nice_mode else " | raw-brute")
                pipe_cmd = f" $ exploit{filt} -> [{an['name']}] ({int(an['prog'] * 100):3d}%)"
                pcol = (95, 255, 155) if self.cron_node == self.active_node else ((95, 230, 255) if self.nice_mode else (255, 215, 85))
            else:
                sn = self.nodes[self.selected]
                pipe_cmd = f" $ idle · cursor=[{sn['name']}] · press [Space] to pipe exploit"
                pcol = (140, 175, 215)
            put_str(cr + 1, 0, pipe_cmd[: w - 1], pcol, shake=False)

            wd_st = (
                f"WD:OOM({self.wd_stun:.1f}s)"
                if self.wd_stun > 0
                else f"WD->{self.nodes[self.wd_to]['name']}"
            )
            ev_line = f" > {self.last_event}"
            avail = max(12, w - len(wd_st) - 3)
            put_str(cr + 2, 0, ev_line[:avail], (165, 195, 225), shake=False)
            put_str(cr + 2, max(avail + 1, w - len(wd_st) - 1), wd_st, (225, 140, 255) if self.wd_stun > 0 else (255, 80, 105), shake=False)

        # Popups & Crash Overlay
        if self.crash_timer > 0:
            msg = "!! SIGKILL: TRACED !!"
            mc = max(1, (w - len(msg)) // 2)
            mr = h // 2
            add_glow(mr, w // 2, (255, 35, 65), 2, 10, 0.55)
            put_str(mr, mc, msg, (255, 225, 225), shake=False)

        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 65), rgb, min(1.0, ttl * 2.1))
            put_str(ri, ci, txt, col, shake=False)

        # Row 0 HUD
        al_i = int(round(self.alert))
        mode_s = "NICE" if self.nice_mode else "RAW "
        dd_s = "DD:OK" if self.dd_cd <= 0.05 else f"DD:{int(math.ceil(self.dd_cd))}s"
        left_h = f"TRACE {al_i:3d}% · {mode_s} · {dd_s}"
        al_col = (255, 65, 95) if al_i >= 70 else ((255, 205, 75) if al_i >= 40 else (90, 245, 165))
        for i, ch in enumerate(left_h):
            if i < 10:
                col = al_col
            elif i < 17:
                col = (90, 235, 255) if self.nice_mode else (255, 190, 85)
            else:
                col = (215, 130, 255) if self.dd_cd <= 0.05 else (115, 125, 155)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"NET {self.sector} · {int(self.score):05d}"
        rx = max(len(left_h) + 2, w - len(right_h) - 1)
        put_str(0, rx, right_h, (255, 225, 95) if not self.auto_mode else (105, 205, 245), shake=False)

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

        # Bottom Row (index h): Live CPU Sparkline + CRON Green Mask Window Rail
        cron_name = self.nodes[self.cron_node]["name"] if self.cron_node is not None else "WAIT"
        cron_tag = f" CRON:{cron_name:<5s} "
        spark_w = max(8, w - len(cron_tag) - 6)
        hist_slice = self.cpu_hist[-spark_w:]
        if len(hist_slice) < spark_w:
            hist_slice = [0.1] * (spark_w - len(hist_slice)) + hist_slice
        spark_str = "".join(_SPARK_BARS[min(7, max(0, int(v * 7.99)))] for v in hist_slice)
        rail_text = f" CPU:{spark_str}{cron_tag}"
        if len(rail_text) < w:
            rail_text += "─" * (w - len(rail_text))
        else:
            rail_text = rail_text[:w]

        if not use_color:
            rows.append(rail_text)
            return rows

        cron_start = 5 + spark_w
        out, cur_fg, cur_bg = [], None, None
        for c in range(w):
            ch = rail_text[c]
            if c < 5:
                fg, bg = (120, 155, 195), (9, 12, 20)
            elif c < cron_start:
                v = hist_slice[c - 5]
                fg = _lerp_rgb((55, 225, 165), (255, 65, 95), v)
                bg = (10, 14, 22)
            elif c < cron_start + len(cron_tag):
                if self.cron_node is not None:
                    fg, bg = (130, 255, 165), (14, 42, 24)
                else:
                    fg, bg = (105, 120, 145), (12, 14, 22)
            else:
                fg, bg = (52, 70, 95), (9, 12, 20)
            if fg != cur_fg or bg != cur_bg:
                codes = []
                if bg != cur_bg:
                    codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                    cur_bg = bg
                if fg != cur_fg:
                    codes.append(f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                    cur_fg = fg
                out.append(f"\x1b[{';'.join(codes)}m")
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
