import random
import time


class Game:
    TITLE = "KATANA ZERO"
    CONTROLS = "[Space] Слэш/Отбить · [↑] Прыжок · [↓/x] Chronos · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ground = height - 1
        self.px = 11
        self.y = 0.0
        self.vy = 0.0
        self.slash_timer = 0.0
        self.slash_cd = 0.0
        self.chronos = 1.0       # 0.0 .. 1.0 slow-mo energy!
        self.slow_active = False
        self.slow_hold = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 201
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.score = 0.0
        self.kills = 0
        self.combo = 1
        self.combo_timer = 0.0
        self.best = 0
        self.speed = 21.0
        self.t = 0.0
        self.track_phase = 0.0
        self.next_spawn = 20.0

        # enemies: [x, kind, telegraph_t, fired, alive] kind: "gunner" | "guard" | "mine"
        self.enemies = [
            [float(max(38, min(width - 18, 46))), "gunner", 0.45, False, True],
            [float(max(58, min(width - 4, 68))), "guard", 0.0, False, True],
        ]
        # bullets: [x, row, vx, reflected]
        self.bullets = []
        self.particles = []
        self.popups = []

    def _sparks(self, x, y, count, col):
        for _ in range(count):
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.0),
                random.uniform(-16.0, 14.0),
                random.uniform(-2.0, 9.0),
                random.choice(["✦", "✧", "╱", "╲", "*", "·"]),
                random.uniform(0.18, 0.45),
                col,
            ])

    def _popup(self, x, row, txt, col):
        self.popups.append([float(x), float(row), txt, 0.78, col])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.kills = 0
            self.combo = 1
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action in ("action", "right"):
            self._slash(from_user=True)
        elif action == "jump":
            self._jump(from_user=True)
        elif action in ("down", "slow"):
            if self.chronos > 0.15:
                self.slow_hold = 0.85
                self.sfx.play("slowmo")

    def _jump(self, from_user=False):
        if self.y <= 0.08:
            self.vy = 16.5
            self._sparks(self.px - 1, 0.1, 4, 201)
            if from_user:
                self.sfx.play("jump")

    def _slash(self, from_user=False):
        if self.slash_cd > 0:
            return
        self.slash_timer = 0.22
        self.slash_cd = 0.26
        self._sparks(self.px + 3, self.y + 0.8, 5, 51)
        if from_user:
            self.sfx.play("slash")

        # 1. Deflect incoming bullets inside wide generous katana arc!
        deflected_any = False
        for b in self.bullets:
            if not b[3] and (self.px - 1.5 <= b[0] <= self.px + 9.5):
                b[3] = True
                b[2] = abs(b[2]) * 1.45
                deflected_any = True
                self.score += 60 * self.combo
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 3.5
                self.border_flash = 0.18
                self.border_flash_col = 51
                self._sparks(b[0], self.ground - b[1], 10, 51)
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._popup(b[0], max(1, b[1] - 1), "DEFLECT!", 51)

        # 2. Slice enemies right in front of Zero!
        for e in self.enemies:
            if not e[4] or e[1] == "mine":
                continue
            if self.px - 1.0 <= e[0] <= self.px + 8.5:
                e[4] = False
                self.kills += 1
                pts = 50 * self.combo
                self.score += pts
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 3.5
                self.border_flash = 0.14
                self.border_flash_col = 201
                self._sparks(e[0], 0.8, 10, 201)
                self._sparks(e[0], 0.8, 6, 51)
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    if not deflected_any:
                        self.sfx.play("coin")
                    self._popup(e[0], self.ground - 3, f"SLASH +{pts}", 201)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.slash_timer = max(0.0, self.slash_timer - dt)
        self.slash_cd = max(0.0, self.slash_cd - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0:
                self.combo = 1

        # Chronos slow-motion time scale!
        if self.slow_hold > 0 and self.chronos > 0.02:
            self.slow_active = True
            self.slow_hold = max(0.0, self.slow_hold - dt)
            self.chronos = max(0.0, self.chronos - dt * 0.55)
            w_dt = dt * 0.28
        else:
            self.slow_active = False
            self.slow_hold = 0.0
            self.chronos = min(1.0, self.chronos + dt * 0.22)
            w_dt = dt

        self.particles = [
            [p[0] + p[2] * w_dt, p[1] + p[3] * w_dt, p[2], p[3], p[4], p[5] - dt, p[6]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * w_dt < self.w
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.8, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Cinematic autopilot demo
        if self.auto_mode:
            for b in self.bullets:
                if not b[3] and 1.5 <= b[0] - self.px <= 7.5:
                    self._slash(False)
                    break
            for e in self.enemies:
                if not e[4]:
                    continue
                dx = e[0] - self.px
                if e[1] == "mine" and 2.0 <= dx <= 6.5 and self.y <= 0.08:
                    self._jump(False)
                    break
                if e[1] != "mine" and 1.5 <= dx <= 7.0:
                    self._slash(False)
                    break

        # Player vertical jump physics (responsive even during Chronos!)
        self.vy -= 42.0 * dt
        self.y += self.vy * dt
        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0

        move = self.speed * w_dt
        self.track_phase += move
        self.score += w_dt * 16.0
        self.speed = min(31.0, 21.0 + self.kills * 0.45)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Update enemies & telegraph shots
        for e in self.enemies:
            if not e[4]:
                continue
            spd_mult = 1.35 if e[1] == "guard" else 1.0
            e[0] -= move * spd_mult
            if e[1] == "gunner" and not e[3] and e[0] < self.w - 8:
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    # Shoot readable crimson laser bolt toward Zero!
                    self.bullets.append([e[0] - 2.0, self.ground - 1, -36.0, False])

        self.enemies = [e for e in self.enemies if e[4] and e[0] > -4]

        # Update bullets (deflected bullets kill enemies!)
        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * w_dt
            if not (0 <= b[0] < self.w):
                continue
            if b[3]:  # deflected cyan bolt!
                hit_enemy = False
                for e in self.enemies:
                    if e[4] and e[1] != "mine" and abs(e[0] - b[0]) <= 2.4:
                        e[4] = False
                        hit_enemy = True
                        self.kills += 1
                        pts = 100 * self.combo
                        self.score += pts
                        self._sparks(e[0], 0.8, 12, 51)
                        if not self.auto_mode:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("coin")
                            self._popup(e[0], self.ground - 3, f"KILL +{pts}", 82)
                        break
                if hit_enemy:
                    continue
            kept_b.append(b)
        self.bullets = kept_b

        # Spawn fresh enemies
        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["gunner", "guard", "mine"], weights=[45, 35, 20])[0]
            self.enemies.append([float(self.w + 2), kind, 0.48, False, True])
            self.next_spawn = random.uniform(22.0, 32.0)

        # Collisions with Zero
        hit = False
        if self.slash_timer <= 0:
            for b in self.bullets:
                if not b[3] and abs(b[0] - self.px) <= 1.6 and self.y < 1.3:
                    hit = True
                    break
        if not hit:
            for e in self.enemies:
                if not e[4]:
                    continue
                if e[1] == "mine":
                    if abs(e[0] - self.px) <= 1.6 and self.y < 0.75:
                        hit = True
                        break
                elif self.slash_timer <= 0 and abs(e[0] - self.px) <= 1.6 and self.y < 1.4:
                    hit = True
                    break

        if hit:
            if self.auto_mode:
                self._slash(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.kills = 0
                self.combo = 1
                self.crash_timer = 0.42
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.bullets = []
                self.enemies = [e for e in self.enemies if e[0] > self.px + 16]
                self._sparks(self.px, self.y + 0.8, 16, 196)

    def render(self, use_color):
        w, h = self.w, self.h
        grid = [[(" ", None) for _ in range(w)] for _ in range(h)]

        def put(r, c, ch, col):
            if 0 <= r < h and 0 <= c < w:
                grid[r][c] = (ch, col)

        # Enemies
        pulse = int(self.t * 10) % 2
        bases = {}
        for ex, kind, tele, fired, alive in self.enemies:
            if not alive:
                continue
            c = int(round(ex))
            if kind == "gunner":
                # Bright yellow '!' telegraph right before shooting!
                if not fired and tele < 0.42:
                    put(self.ground - 2, c, "!", 226)
                put(self.ground - 1, c - 1, "═", 203)
                put(self.ground - 1, c, "◉", 203)
                put(self.ground - 1, c + 1, "]", 196)
                put(self.ground, c, "▀", 196)
                put(self.ground, c + 1, "▜", 196)
            elif kind == "guard":
                put(self.ground - 1, c - 1, "▄", 208)
                put(self.ground - 1, c, "█", 196)
                put(self.ground - 1, c + 1, "▄", 208)
                put(self.ground, c - 1, "▀", 196)
                put(self.ground, c, "▛", 196)
                put(self.ground, c + 1, "▘", 196)
            elif kind == "mine":
                put(self.ground, c - 1, "◢", 196)
                put(self.ground, c, "▲", 226 if pulse else 196)
                put(self.ground, c + 1, "◣", 196)
                bases[c] = 196

        # Bullets (crimson incoming vs blazing cyan deflected!)
        for bx, brow, _, reflected in self.bullets:
            c = int(round(bx))
            if reflected:
                put(brow, c - 1, "━", 51)
                put(brow, c, "━", 87)
                put(brow, c + 1, "▶", 231)
            else:
                put(brow, c - 1, "◀", 226)
                put(brow, c, "━", 196)
                put(brow, c + 1, "━", 196)

        # Sparks
        for px, py, _, _, ch, _, col in self.particles:
            put(self.ground - int(round(py)), int(round(px)), ch, col)

        # Zero (samurai with flowing magenta scarf + cyan katana!)
        r_bot = max(1, min(self.ground, self.ground - int(round(self.y))))
        r_top = max(0, r_bot - 1)
        c = self.px
        if self.crash_timer > 0:
            for i, ch in enumerate("✦✕✦"):
                put(r_bot, c - 1 + i, ch, 196)
        else:
            # Flowing magenta scarf behind Zero
            put(r_top, c - 2, "═" if pulse else "━", 201)
            put(r_top, c - 1, "▀", 201)
            put(r_top, c, "█", 231)
            put(r_top, c + 1, "▄", 51)
            put(r_bot, c - 1, "▀", 51)
            put(r_bot, c, "▛" if pulse else "▜", 231)
            put(r_bot, c + 1, "▘" if pulse else "▖", 51)
            if self.slash_timer > 0:
                # Wide blazing cyan katana cleave arc!
                for dc, ch in [(2, "═"), (3, "╲"), (4, "│"), (5, "╱"), (6, "▶")]:
                    put(r_top, c + dc, ch, 51 if dc < 5 else 231)
                for dc, ch in [(2, "═"), (3, "╱"), (4, "✦"), (5, "╲")]:
                    put(r_bot, c + dc, ch, 87 if dc != 4 else 226)
            else:
                put(r_top, c + 2, "─", 51)
                put(r_top, c + 3, "▶", 87)

        # Floating kill/deflect popups
        for pop_x, pop_r, txt, _, col in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col)

        # Top HUD: Chronos energy meter + kills/score
        ch_fill = int(round(self.chronos * 8))
        ch_bar = ("█" * ch_fill) + ("░" * (8 - ch_fill))
        left_h = f"CHRONOS {ch_bar}" + (" SLOW" if self.slow_active else "")
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, 51 if self.slow_active else (45 if i < 16 else 244))
        right_h = f"AUTO DEMO · {int(self.score):04d}" if self.auto_mode else (
            f"KILLS {self.kills} · x{self.combo} · {int(self.score):05d}"
        )
        hx = max(len(left_h) + 3, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, hx + i, ch, 201 if not self.auto_mode else 45)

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

        shift = int(self.track_phase)
        track = []
        cur = None
        for c in range(w):
            if c in bases:
                ch, col = "╩", 196
            elif self.slow_active:
                ch, col = ("━", 51) if (c + shift) % 6 == 0 else ("═", 31)
            elif (c + shift) % 9 == 0:
                ch, col = "━", 201
            else:
                ch, col = "═", 238
            if use_color and col != cur:
                track.append(f"\x1b[38;5;{col}m")
                cur = col
            track.append(ch)
        if use_color:
            track.append("\x1b[0m")
        rows.append("".join(track))
        return rows
