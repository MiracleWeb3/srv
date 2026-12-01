import random
import time


class Game:
    TITLE = "SPACE BLASTER"
    CONTROLS = "[←/→] Движение · [Space] Нова-лазер · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ship_x = float(width // 2)
        self.ship_vx = 0.0
        self.fire_cd = 0.0
        self.nova_charge = 1.0  # Ready right away!
        self.nova_beam_t = 0.0
        self.shield = True
        self.spread_t = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.score = 0.0
        self.kills = 0
        self.best = 0
        self.t = 0.0
        self.spawn_t = 0.4

        # bullets: [x, y, vx, vy]
        self.shots = []
        # enemy_shots: [x, y, vy]
        self.e_shots = []
        # enemies: [x, y, vx, kind, hp, shoot_cd] kind: "scout"|"bomber"|"boss"
        self.enemies = [
            [width * 0.28, 1.2, 8.0, "scout", 1, 1.4],
            [width * 0.50, 1.0, -7.0, "bomber", 2, 1.1],
            [width * 0.72, 1.4, -8.0, "scout", 1, 1.6],
        ]
        self.particles = []
        self.popups = []
        self.stars = [
            (random.uniform(0, width), random.uniform(0, height), random.choice(["·", "·", "∙"]))
            for _ in range(max(10, width // 6))
        ]

    def _sparks(self, x, y, count, col):
        for _ in range(count):
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-12.0, 12.0),
                random.uniform(-5.0, 5.0),
                random.choice(["✦", "✧", "*", "·"]),
                random.uniform(0.18, 0.45),
                col,
            ])

    def _popup(self, x, y, txt, col):
        self.popups.append([float(x), float(y), txt, 0.7, col])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.kills = 0
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.ship_vx = -42.0
        elif action == "right":
            self.ship_vx = 42.0
        elif action in ("action", "jump"):
            if self.nova_charge >= 0.99:
                self.nova_charge = 0.0
                self.nova_beam_t = 0.32
                self.border_flash = 0.22
                self.border_flash_col = 226
                self.sfx.play("boost")
                self._popup(self.ship_x + 3, self.h - 2, "NOVA!", 226)
            else:
                self._fire_player(from_user=True)

    def _fire_player(self, from_user=False):
        self.shots.append([self.ship_x, float(self.h - 2), 0.0, -18.0])
        if self.spread_t > 0:
            self.shots.append([self.ship_x - 1, float(self.h - 2), -8.0, -17.0])
            self.shots.append([self.ship_x + 1, float(self.h - 2), 8.0, -17.0])
        if from_user:
            self.sfx.play("laser")

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.nova_beam_t = max(0.0, self.nova_beam_t - dt)
        self.spread_t = max(0.0, self.spread_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.nova_charge = min(1.0, self.nova_charge + dt * 0.24)

        self.stars = [(sx, (sy + dt * 2.2) % self.h, ch) for sx, sy, ch in self.stars]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 0 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.4, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Autopilot chases enemies & dodges shots
        if self.auto_mode:
            danger = [es for es in self.e_shots if es[1] > self.h - 3.5 and abs(es[0] - self.ship_x) < 4.5]
            if danger:
                self.ship_vx = 30.0 if danger[0][0] < self.ship_x else -30.0
            elif self.enemies:
                target = min(self.enemies, key=lambda e: abs(e[0] - self.ship_x))
                diff = target[0] - self.ship_x
                self.ship_vx = max(-26.0, min(26.0, diff * 4.0))

        self.ship_x = max(3.0, min(float(self.w - 4), self.ship_x + self.ship_vx * dt))
        self.ship_vx *= 0.80  # crisp inertia damping

        # Auto-fire plasma cannon
        self.fire_cd -= dt
        if self.fire_cd <= 0:
            self._fire_player(from_user=False)
            self.fire_cd = 0.22

        # Nova beam vaporizes everything in its column!
        if self.nova_beam_t > 0:
            for e in self.enemies:
                if abs(e[0] - self.ship_x) <= 3.5:
                    e[4] = 0
                    self.kills += 1
                    self.score += 75
                    self._sparks(e[0], e[1], 10, 226)
            self.e_shots = [es for es in self.e_shots if abs(es[0] - self.ship_x) > 3.5]

        # Advance shots
        self.shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3]]
            for s in self.shots if 0 <= s[0] < self.w and s[1] >= 0
        ]
        self.e_shots = [
            [s[0], s[1] + s[2] * dt, s[2]]
            for s in self.e_shots if s[1] < self.h
        ]

        # Move enemies & shoot
        for e in self.enemies:
            e[0] += e[2] * dt
            if e[0] < 4 or e[0] > self.w - 5:
                e[2] = -e[2]
                e[1] = min(float(self.h - 2.5), e[1] + 0.55)
            e[5] -= dt
            if e[5] <= 0:
                self.e_shots.append([e[0], e[1] + 0.6, 8.5])
                e[5] = random.uniform(1.1, 2.2)

        # Bullet -> Enemy collisions
        rem_shots = []
        for s in self.shots:
            hit_e = False
            for e in self.enemies:
                rad = 3.2 if e[3] == "boss" else 1.8
                if e[4] > 0 and abs(s[0] - e[0]) <= rad and abs(s[1] - e[1]) <= 0.9:
                    e[4] -= 1
                    hit_e = True
                    self._sparks(s[0], s[1], 5, 51)
                    if e[4] <= 0:
                        self.kills += 1
                        pts = 200 if e[3] == "boss" else (60 if e[3] == "bomber" else 35)
                        self.score += pts
                        self._sparks(e[0], e[1], 12 if e[3] == "boss" else 7, 208)
                        if not self.auto_mode:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("coin")
                            self._popup(e[0], max(1, e[1]), f"+{pts}", 226)
                        if self.kills % 5 == 0:
                            self.spread_t = 5.0
                    break
            if not hit_e:
                rem_shots.append(s)
        self.shots = rem_shots
        self.enemies = [e for e in self.enemies if e[4] > 0]

        # Spawn new waves
        self.spawn_t -= dt
        if self.spawn_t <= 0 and len(self.enemies) < 7:
            if self.kills > 0 and self.kills % 10 == 0 and not any(e[3] == "boss" for e in self.enemies):
                self.enemies.append([self.w * 0.5, 1.2, 10.0, "boss", 6, 0.9])
            else:
                kind = random.choice(["scout", "scout", "bomber"])
                hp = 2 if kind == "bomber" else 1
                self.enemies.append([random.uniform(6, self.w - 7), 1.0, random.choice([-11.0, 11.0]), kind, hp, random.uniform(0.9, 1.8)])
            self.spawn_t = random.uniform(0.65, 1.25)

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Enemy shot -> Player collision
        hit = False
        for es in self.e_shots:
            if abs(es[0] - self.ship_x) <= 2.2 and es[1] >= self.h - 1.6:
                hit = True
                break
        if hit:
            if self.auto_mode:
                self.e_shots = []
            elif self.shield:
                self.shield = False
                self.e_shots = []
                self.border_flash = 0.20
                self.border_flash_col = 51
                self.sfx.play("deflect")
                self._popup(self.ship_x, self.h - 2, "SHIELD!", 51)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.kills = 0
                self.shield = True
                self.crash_timer = 0.40
                self.border_flash = 0.28
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.e_shots = []
                self._sparks(self.ship_x, self.h - 1, 14, 196)

    def render(self, use_color):
        w, h = self.w, self.h
        grid = [[(" ", None) for _ in range(w)] for _ in range(h)]

        def put(r, c, ch, col):
            if 0 <= r < h and 0 <= c < w:
                grid[r][c] = (ch, col)

        for sx, sy, ch in self.stars:
            put(int(sy), int(sx), ch, 239)

        # Nova beam column
        if self.nova_beam_t > 0:
            cx = int(round(self.ship_x))
            for r in range(1, h - 1):
                put(r, cx - 1, "┃", 220)
                put(r, cx, "█", 226)
                put(r, cx + 1, "┃", 220)

        # Player shots
        for sx, sy, _, _ in self.shots:
            put(int(round(sy)), int(round(sx)), "│", 51)

        # Enemy plasma drops
        for ex, ey, _ in self.e_shots:
            put(int(round(ey)), int(round(ex)), "▾", 196)

        # Enemies
        for ex, ey, _, kind, hp, _ in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            if kind == "boss":
                for i, ch in enumerate("◢═╬◉╬═◣"):
                    put(r, c - 3 + i, ch, 196 if i in (0, 6) else (226 if ch == "◉" else 208))
            elif kind == "bomber":
                for i, ch in enumerate("╔╬╗"):
                    put(r, c - 1 + i, ch, 208 if hp > 1 else 196)
            else:
                for i, ch in enumerate("▼◈▼"):
                    put(r, c - 1 + i, ch, 207 if i != 1 else 201)

        # Explosions
        for px, py, _, _, ch, _, col in self.particles:
            put(int(round(py)), int(round(px)), ch, col)

        # Starfighter
        cx = int(round(self.ship_x))
        if self.crash_timer > 0:
            for i, ch in enumerate("✦✕✦"):
                put(h - 1, cx - 1 + i, ch, 196)
        else:
            for i, ch in enumerate("◢▲█▲◣"):
                put(h - 1, cx - 2 + i, ch, 231 if i == 2 else (87 if self.shield else 51))

        # Popups
        for px, py, txt, _, col in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col)

        # Top HUD
        nf = int(round(self.nova_charge * 6))
        nova_tag = "NOVA READY!" if self.nova_charge >= 0.99 else f"NOVA {'█' * nf}{'░' * (6 - nf)}"
        for i, ch in enumerate(nova_tag):
            put(0, 1 + i, ch, 226 if self.nova_charge >= 0.99 else 45)
        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"KILLS {self.kills} · SCORE {int(self.score):05d}"
        hx = max(len(nova_tag) + 3, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, hx + i, ch, 220 if not self.auto_mode else 45)

        rows = []
        for r in range(h):
            out = []
            cur = None
            for ch, col in grid[r]:
                if use_color and col != cur:
                    out.append("\x1b[0m" if col is None else f"\x1b[38;5;{col}m")
                    cur = col
                out.append(ch)
            if use_color and cur is not None:
                out.append("\x1b[0m")
            rows.append("".join(out))

        # Bottom space deck border
        deck = "─" * w
        rows.append(f"\x1b[38;5;238m{deck}\x1b[0m" if use_color else deck)
        return rows
