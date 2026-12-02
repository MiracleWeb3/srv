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
    "key": "noir1949",
    "name": "PRECINCT 14 · 1949",
    "bg": (11, 11, 13),
    "bg2": (18, 17, 21),
    "panel": (23, 22, 26),
    "border": (110, 96, 76),
    "text": (242, 234, 218),
    "muted": (142, 136, 130),
    "accent": (242, 186, 86),
    "accent2": (106, 212, 236),
    "good": (86, 232, 146),
    "warn": (248, 196, 78),
    "bad": (244, 74, 92),
    "gold": (254, 220, 112),
}

SUSPECT_POOL = [
    ("VANCE",  "LOCKSMITH"),
    ("KIRA",   "NIGHT NURSE"),
    ("ORLOV",  "DOCK FOREMAN"),
    ("SLOAN",  "JAZZ PIANIST"),
    ("NORA",   "BOOKKEEPER"),
    ("KANE",   "CAB DRIVER"),
    ("VERA",   "ARCHIVIST"),
    ("COLE",   "PAWNBROKER"),
    ("MIRA",   "CHEMIST"),
    ("ROOK",   "BELLHOP"),
    ("VALE",   "PRESS AGENT"),
    ("DUKE",   "SECURITY"),
]

CRIME_POOL = [
    "VAULT HEIST",
    "LAB THEFT",
    "CIPHER LEAK",
    "DOCK MURDER",
    "SAFE CRACK",
    "LEDGER ARSON",
    "EMERALD LIFT",
    "BLACKMAIL",
]

TIME_POOL = ["20:00", "21:00", "22:00", "23:00", "00:30"]
LOC_POOL = ["DOCKS", "METRO", "LOUNGE", "HOTEL", "ROOF", "CAFE", "CLUB", "YARD", "DEPOT", "PIER 9"]

FORENSIC_PAIRS = [
    ("The thief forced the brass lock!", "LOCK INTACT (MASTER KEY USED)"),
    ("All hallway cameras were dead!",   "CCTV TAPE ACTIVE AT CRIME"),
    ("I never owned leather gloves!",    "LEATHER FIBER FOUND AT SCENE"),
    ("I clocked out early at 19:00!",    "GATE BADGE EXIT LOG: 23:45"),
    ("I never touched that safe dial!",  "PARTIAL THUMBPRINT ON DIAL"),
    ("The alley was bone-dry all night!","MUDDY BOOTPRINT MATCHES SHOE"),
    ("I don't even smoke Turkish cigs!", "TURKISH ASH BY THE VAULT"),
    ("I called home from a payphone!",   "SWITCHBOARD LOG: ZERO CALLS"),
]


class Game:
    V2_KEYS = True
    TITLE = "THE BUREAU OF ASH"
    CONTROLS = "[←/→] Подозреваемый · [↑/↓] Улика · [1-3/4-7] Выбор · [Space/Enter] Уличить · [c] Совет · [r] Новое дело · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self.case_num = 0
        self.solved = 0
        self.streak = 0
        self.score = 0.0
        self.best = 0
        self.trust = 3

        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 214
        self.show_help = False
        self.log_lines = []

        self.t = 0.0
        self.ecg_phase = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.case_state = "INTERROGATE"  # INTERROGATE | SOLVED | LAWYER
        self.link_flash_t = 0.0
        self.link_ok = False

        self.sel_suspect = 0
        self.sel_evid = 0
        self.show_hint = False
        self.feedback = "COMPARE ALIBIS WITH EVIDENCE · [Space/Enter] CONTRADICT!"
        self.feedback_key = "accent"
        self.feedback_t = 0.0
        self.delta_text = ""
        self.delta_key = "gold"
        self.delta_t = 0.0

        self.particles = []
        self.popups = []
        self.suspects = []
        self.evidence = []
        self.culprit_idx = 0
        self.crime_name = "VAULT HEIST"
        self.crime_time = "21:00"

        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._ansi_fg = {}
        self._ansi_bg = {}
        self._pal = {}
        self._rebuild_bg()
        self._generate_case()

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

        room_dark = _mix(bg, (0, 0, 0), 0.25)
        lamp_glow = _mix(bg2, accent, 0.16)
        dossier_bg = _mix(panel, (36, 30, 22), 0.35)
        crt_bg = _mix(bg, (6, 22, 16), 0.55)
        card_bg = _mix(panel, bg, 0.30)
        card_sel = _mix(panel, accent2, 0.22)
        claim_bg = _mix(panel, accent, 0.15)
        panic_bg = _mix(panel, bad, 0.24)
        slat_fg = _mix(bg2, border, 0.22)

        self._pal = {
            "bg": bg, "bg2": bg2, "panel": panel, "border": border,
            "text": text, "muted": muted, "accent": accent, "accent2": accent2,
            "good": good, "warn": warn, "bad": bad, "gold": gold,
            "room_dark": room_dark, "lamp_glow": lamp_glow,
            "dossier_bg": dossier_bg, "crt_bg": crt_bg,
            "card_bg": card_bg, "card_sel": card_sel,
            "claim_bg": claim_bg, "panic_bg": panic_bg,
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

        # 1949 Noir Interrogation Room backdrop: warm lamp cone on left + venetian blind slats on right wall
        lamp_cx = max(14, int(stage_w * 0.22))
        for r in range(h):
            for c in range(stage_w):
                if r == 0:
                    bg_m[r][c] = bg2
                    continue
                # Soft conical overhead lamp light around suspect chair
                dx = (c - lamp_cx) / max(10.0, stage_w * 0.32)
                dy = (r - 6.0) / max(8.0, h * 0.55)
                cone = max(0.0, 1.0 - (dx * dx + dy * dy) * 0.75)
                bg_m[r][c] = _mix(room_dark, lamp_glow, cone * 0.65)
                # Subtle Venetian blind window only in upper-right empty wall (rows 3..4)
                if 3 <= r <= 4 and stage_w - 22 <= c <= stage_w - 4:
                    ch[r][c] = "─"
                    fg[r][c] = slat_fg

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

    def _generate_case(self, reset_run=False):
        if reset_run:
            self.case_num = 0
            self.solved = 0
            self.streak = 0
            self.score = 0.0
            self.log_lines = []
            self.delta_t = 0.0
        self.particles = []
        self.popups = []
        self.case_num += 1
        self.trust = 3
        self.case_state = "INTERROGATE"
        self.show_hint = False
        self.link_flash_t = 0.0

        picked_s = random.sample(SUSPECT_POOL, 3)
        locs = random.sample(LOC_POOL, 3)
        self.crime_name = random.choice(CRIME_POOL)
        self.crime_time = random.choice(TIME_POOL)
        self.culprit_idx = random.randrange(3)
        panic_claim, forensic_ev = random.choice(FORENSIC_PAIRS)

        bad_loc = locs[0]
        ok_locs = [locs[1], locs[2]]
        ok_i = 0

        self.suspects = []
        for idx, (name, role) in enumerate(picked_s):
            is_guilty = (idx == self.culprit_idx)
            if is_guilty:
                self.suspects.append({
                    "name": name,
                    "role": role,
                    "guilty": True,
                    "phase": 1,
                    "claim_p1": f"I was at {bad_loc} @ {self.crime_time}.",
                    "claim_p2": panic_claim,
                    "tag_p1": "alibi",
                    "tag_p2": "forensic",
                    "loc": bad_loc,
                    "stress": 12.0,
                    "target_stress": 12.0,
                    "bpm": 74.0,
                    "target_bpm": 74.0,
                    "sweat_y": 0.0,
                })
            else:
                loc = ok_locs[ok_i]
                ok_i += 1
                base_bpm = float(random.randint(68, 76))
                self.suspects.append({
                    "name": name,
                    "role": role,
                    "guilty": False,
                    "phase": 1,
                    "claim_p1": f"I was at {loc} @ {self.crime_time}.",
                    "claim_p2": "",
                    "tag_p1": None,
                    "tag_p2": None,
                    "loc": loc,
                    "stress": 8.0,
                    "target_stress": 8.0,
                    "bpm": base_bpm,
                    "target_bpm": base_bpm,
                    "sweat_y": 0.0,
                })

        self.evidence = [
            {"text": f"{bad_loc} CLOSED @ {self.crime_time}", "tag": "alibi",    "kind": "ALIBI LOG", "loc": bad_loc},
            {"text": f"{ok_locs[0]} OPEN @ {self.crime_time}", "tag": "ok0",      "kind": "ALIBI LOG", "loc": ok_locs[0]},
            {"text": f"{ok_locs[1]} OPEN @ {self.crime_time}", "tag": "ok1",      "kind": "ALIBI LOG", "loc": ok_locs[1]},
            {"text": forensic_ev,                              "tag": "forensic", "kind": "LAB REPORT", "loc": None},
        ]
        random.shuffle(self.evidence)

        # Solvability guarantee: exactly 1 Phase-1 contradiction & 1 Phase-2 contradiction
        p1_hits = [
            (si, ei)
            for si, s in enumerate(self.suspects)
            for ei, e in enumerate(self.evidence)
            if s["tag_p1"] is not None and s["tag_p1"] == e["tag"]
        ]
        p2_hits = [
            (si, ei)
            for si, s in enumerate(self.suspects)
            for ei, e in enumerate(self.evidence)
            if s["tag_p2"] is not None and s["tag_p2"] == e["tag"]
        ]
        assert len(p1_hits) == 1 and len(p2_hits) == 1

        self.sel_suspect = (self.culprit_idx + 1) % 3
        self.sel_evid = 0
        self.feedback = "SPOT THE FAKE ALIBI · PRESS [Space/Enter] TO CONTRADICT!"
        self.feedback_key = "accent"
        self.feedback_t = 0.0
        self._log(f"CASE #{self.case_num:02d}: {self.crime_name} @ {self.crime_time}", "gold")

    def _current_claim(self, s):
        if s["phase"] == 1:
            return s["claim_p1"], s["tag_p1"]
        if s["phase"] == 2:
            return s["claim_p2"], s["tag_p2"]
        return "ALRIGHT! I DID IT! STOP THE TAPE!", None

    def _sparks(self, x, y, count, col0, col1):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-18.0, 18.0),
                random.uniform(-6.5, 6.5),
                random.choice(("✦", "✧", "*", "·", "'")),
                ttl,
                ttl,
                col0,
                col1,
            ])

    def _popup(self, x, y, txt, key):
        self.popups.append([float(x), float(y), txt, 1.20, key])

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
            self._generate_case(reset_run=True)
            self.sfx.play("select")
            return

        if self.crash_timer > 0:
            return

        if self.case_state != "INTERROGATE":
            if action in ("space", "enter", "action"):
                reset_all = (self.case_state == "LAWYER")
                self._generate_case(reset_run=reset_all)
                self.sfx.play("select")
            return

        if action == "left":
            self.sel_suspect = (self.sel_suspect - 1) % 3
            self.sfx.play("select")
        elif action == "right":
            self.sel_suspect = (self.sel_suspect + 1) % 3
            self.sfx.play("select")
        elif action in ("up", "jump"):
            self.sel_evid = (self.sel_evid - 1) % len(self.evidence)
            self.sfx.play("select")
        elif action == "down":
            self.sel_evid = (self.sel_evid + 1) % len(self.evidence)
            self.sfx.play("select")
        elif action in ("1", "2", "3"):
            self.sel_suspect = int(action) - 1
            self.sfx.play("select")
        elif action in ("4", "5", "6", "7"):
            idx = int(action) - 4
            if idx < len(self.evidence):
                self.sel_evid = idx
                self.sfx.play("select")
        elif action == "slow":
            self.show_hint = not self.show_hint
            self._log("DETECTIVE NOTEBOOK " + ("OPENED" if self.show_hint else "CLOSED"), "accent2")
            self.sfx.play("select")
        elif action in ("space", "enter", "action"):
            self._contradict()

    def _contradict(self):
        if self.case_state != "INTERROGATE":
            return
        s = self.suspects[self.sel_suspect]
        ev = self.evidence[self.sel_evid]
        _, req_tag = self._current_claim(s)
        stage_w = int(self.w * 0.72) if self.w >= 110 else self.w
        px_mid = stage_w * 0.35
        py_mid = max(4.0, self.h * 0.38)
        self.link_flash_t = 0.85

        if req_tag is not None and ev["tag"] == req_tag:
            self.link_ok = True
            self.hitstop_t = 0.05
            self.shake_t = 0.28
            self.shake_mag = 1.4
            if s["phase"] == 1:
                s["phase"] = 2
                s["target_stress"] = 68.0
                s["target_bpm"] = 124.0
                s["bpm"] = 118.0
                self.score += 100
                self.best = max(self.best, int(self.score))
                self.border_flash = 0.30
                self.border_flash_col = 208
                self._sparks(px_mid, py_mid, 20, self._pal["gold"], self._pal["bad"])
                self.feedback = f"ALIBI CRACKED! {s['name']} PANICS (124 BPM) -> HIT WITH LAB REPORT!"
                self.feedback_key = "gold"
                self.feedback_t = 2.0
                self._flash_delta("+100 ALIBI CRACK!", "gold")
                self._log(f"CRACKED {s['name']}'S ALIBI! PULSE -> 124 BPM", "warn")
                self._popup(px_mid, py_mid, "CONTRADICTION! 124 BPM!", "gold")
                self.sfx.play("deflect")
            else:
                s["phase"] = 3
                s["target_stress"] = 100.0
                s["target_bpm"] = 135.0
                s["bpm"] = 135.0
                self.case_state = "SOLVED"
                self.solved += 1
                self.streak = min(5, self.streak + 1) if self.trust == 3 else 1
                bonus = (250 + self.trust * 50) * self.streak
                self.score += bonus
                self.best = max(self.best, int(self.score))
                self.border_flash = 0.36
                self.border_flash_col = 226
                self._sparks(px_mid, py_mid, 26, self._pal["gold"], self._pal["good"])
                self.feedback = f"CONFESSION! {s['name']} GUILTY! +{bonus} PTS (x{self.streak}) · [Space/Enter] NEXT CASE"
                self.feedback_key = "good"
                self.feedback_t = 2.4
                self._flash_delta(f"+{bonus} CASE SOLVED!", "good")
                self._log(f"{s['name']} CONFESSED (135 BPM)! +{bonus} PTS", "good")
                self._popup(px_mid, py_mid, f"CONFESSED! +{bonus}", "good")
                self.sfx.play("win")
        else:
            self.link_ok = False
            self.trust -= 1
            self.streak = 0
            self.hitstop_t = 0.04
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.border_flash = 0.28
            self.border_flash_col = 196
            self._sparks(px_mid, py_mid + 2.0, 12, self._pal["bad"], self._pal["warn"])
            self.sfx.play("crash")
            if self.trust <= 0:
                self.case_state = "LAWYER"
                self.crash_timer = 0.35
                self.feedback = "LAWYER WALKED IN! CASE DISMISSED · [Space/Enter] NEW INVESTIGATION"
                self.feedback_key = "bad"
                self._flash_delta("CASE DISMISSED!", "bad")
                self._log(f"WRONG ACCUSATION ON {s['name']} -> LAWYER CALLED!", "bad")
            else:
                self.feedback = f"NO CONTRADICTION AGAINST {s['name']}! TRUST {self.trust}/3 LEFT"
                self.feedback_key = "bad"
                self.feedback_t = 1.6
                self._flash_delta(f"-1 TRUST ({self.trust}/3)", "bad")
                self._log(f"MISSED: {s['name']} vs {ev['kind']} (-1 TRUST)", "bad")
                self._popup(px_mid, py_mid + 1.0, "FALSE LEAD! -1", "bad")

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.feedback_t = max(0.0, self.feedback_t - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.link_flash_t = max(0.0, self.link_flash_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        for s in self.suspects:
            s["stress"] += (s["target_stress"] - s["stress"]) * min(1.0, dt * 5.0)
            s["bpm"] += (s["target_bpm"] - s["bpm"]) * min(1.0, dt * 4.5)
            if s["stress"] >= 40.0:
                s["sweat_y"] = (s["sweat_y"] + dt * (1.8 + s["stress"] * 0.025)) % 4.0

        cur_s = self.suspects[self.sel_suspect]
        self.ecg_phase = (self.ecg_phase + dt * (cur_s["bpm"] / 60.0)) % 100.0

        if self.particles:
            w, h = self.w, self.h
            self.particles = [
                [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
                for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 0 <= p[1] < h
            ]
        if self.popups:
            self.popups = [
                [p[0], p[1] - dt * 1.1, p[2], p[3] - dt, p[4]]
                for p in self.popups if p[3] - dt > 0
            ]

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
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_buf[r][c] = ch
                fg_buf[r][c] = fg
                if bg is not None:
                    bg_buf[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, shake=False, max_x=None):
            if shake:
                r += sh_y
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
        s = self.suspects[self.sel_suspect]
        stress = s["stress"]
        bpm = int(round(s["bpm"]))
        stressed = stress >= 40.0
        cracked = s["phase"] == 3
        pulse = 0.5 + 0.5 * math.sin(self.t * (10.0 if stressed else 4.0))

        ecg_col = _mix(pal["good"], pal["bad"], min(1.0, max(0.0, (s["bpm"] - 76.0) / 52.0)))
        frame_c = _mix(pal["border"], pal["bad"], min(1.0, stress / 100.0))
        face_c = _mix(pal["text"], pal["warn"], min(0.65, stress / 100.0))

        # Expressive eyes & mouth
        if cracked:
            eye_l, brow_l, mouth_l = " (x)     (x) ", " ╲__     __/ ", "   (─────)   "
            eye_s, mouth_s = "(x)   (x)", " (─────) "
        elif stressed:
            dart = int(self.t * 4.8) % 3
            if dart == 0:
                eye_s, eye_l = "(o ) (o )", " (o )   (o ) "
            elif dart == 1:
                eye_s, eye_l = "( o) ( o)", " ( o)   ( o) "
            else:
                eye_s, eye_l = "(O)   (O)", " (O)     (O) "
            brow_l = "  ╲       ╱  "
            mouth_s = " ~~~~~~~ " if int(self.t * 6.0) % 2 == 0 else " ~-~~~-~ "
            mouth_l = "  ~~~~~~~~~  " if int(self.t * 6.0) % 2 == 0 else "  ~-~~~~~-~  "
        else:
            blink = (self.t % 3.7) < 0.14
            eye_s = "(-)   (-)" if blink else "(o)   (o)"
            eye_l = " (-)     (-) " if blink else " (o)     (o) "
            brow_l = " ───     ─── "
            mouth_s = "  ─────  "
            mouth_l = "   ───────   "

        # Row 0: Room Header Strip
        hdr_l = f"INTERROGATION ROOM 4B · 1949 · CASE #{self.case_num:02d}: {self.crime_name} @ {self.crime_time}"
        put_str(0, 2, hdr_l[: stage_w - 20], pal["accent"], pal["bg2"], max_x=stage_w - 1)
        pips = "●" * self.trust + "○" * max(0, 3 - self.trust)
        tr_s = f"TRUST [{pips}]"
        put_str(0, max(2, stage_w - len(tr_s) - 2), tr_s, pal["good"] if self.trust == 3 else (pal["warn"] if self.trust == 2 else pal["bad"]), pal["bg2"], max_x=stage_w - 1)

        if h >= 26:
            # --- FULL 1949 NOIR INTERROGATION ROOM (160x40 / 240x56) ---
            # Row 2: Suspect Selector Tabs across top of stage
            tab_w = min(28, (stage_w - 8) // 3)
            tx0 = max(3, (stage_w - (3 * tab_w + 4)) // 2)
            for idx, sp in enumerate(self.suspects):
                sel = (idx == self.sel_suspect)
                st_b = "CONFESSED" if sp["phase"] == 3 else ("CRACKED!" if sp["phase"] == 2 else "CALM")
                tx = tx0 + idx * (tab_w + 2)
                t_fg = pal["gold"] if sel else pal["muted"]
                t_bg = pal["claim_bg"] if sel else pal["card_bg"]
                tag = f"{'▸' if sel else ' '}[{idx + 1}] {sp['name']} ({st_b})"
                put_str(2, tx, tag[:tab_w].ljust(tab_w), t_fg, t_bg, max_x=stage_w - 2)

            # Swinging Overhead Tungsten Lamp above Suspect Dossier (Rows 3..4)
            sway = int(round(math.sin(self.t * 1.8) * 2.0))
            lamp_c = max(8, 16 + sway)
            put_str(3, lamp_c - 2, "══╤══", pal["gold"])
            put_str(4, lamp_c - 3, " ╱░░░╲ ", _mix(pal["gold"], pal["bad"], min(1.0, stress / 100.0)))

            # Left Zone (Rows 5..18): Large Framed Suspect Dossier Card + Portrait
            dw = 27
            dx0 = 3
            draw_box(5, dx0, dw, 14, f"DOSSIER: {s['name']}", frame_c, pal["dossier_bg"], pal["gold"] if stressed else pal["accent"])
            put_str(6, dx0 + 2, f"ROLE: {s['role']:<16s}"[: dw - 4], pal["muted"], pal["dossier_bg"])
            hat_c = _mix(pal["border"], pal["bad"], min(0.5, stress / 100.0))
            st_bars = int(round((stress / 100.0) * 10))
            st_bar = "█" * st_bars + "░" * (10 - st_bars)
            p_art = [
                ("    ▄▄█████████▄▄    ", hat_c),
                ("  ▄███████████████▄  ", hat_c),
                (f"    {brow_l}    ", face_c),
                (f"    {eye_l}    ", face_c),
                ("         └─┘         ", face_c),
                (f"    {mouth_l}    ", face_c),
                ("   ╱╲___________╱╲   ", pal["muted"]),
                ("  ╱  │  ║   ║  │  ╲  ", pal["muted"]),
            ]
            for ri, (pl, pc) in enumerate(p_art):
                put_str(7 + ri, dx0 + 3, pl[: dw - 6], pc, pal["dossier_bg"], shake=True)
            # Animated sweat drops on temple when stressed, or slow noir smoke curl when calm
            if stressed and not cracked:
                sy1 = int(s["sweat_y"])
                sy2 = int((s["sweat_y"] + 2.0) % 4.0)
                put(9 + sy1, dx0 + 21, "'", pal["accent2"], pal["dossier_bg"])
                put(9 + sy2, dx0 + 5, "'", pal["accent2"], pal["dossier_bg"])
            elif not cracked:
                sm_x = dx0 + 21 + int(round(math.sin(self.t * 2.2)))
                put(11, sm_x, "~", pal["muted"], pal["dossier_bg"])
                put(10, sm_x + (1 if int(self.t * 2) % 2 == 0 else -1), "·", pal["border"], pal["dossier_bg"])

            put_str(16, dx0 + 2, f"STRESS {st_bar} {int(stress):3d}%"[: dw - 4], ecg_col, pal["dossier_bg"])
            st_txt = "STATUS: CONFESSED!" if cracked else ("STATUS: PANICKING!" if stressed else "STATUS: COMPOSED")
            put_str(17, dx0 + 2, st_txt[: dw - 4], pal["good"] if cracked else (pal["bad"] if stressed else pal["muted"]), pal["dossier_bg"])

            # Right-Upper Stage Zone (Rows 5..12): LIVE 5-ROW ECG HEARTBEAT OSCILLOSCOPE MONITOR!
            ex0 = dx0 + dw + 2
            ew = max(30, stage_w - ex0 - 3)
            draw_box(5, ex0, ew, 8, "POLYGRAPH · LIVE ECG MONITOR (72-135 BPM)", ecg_col, pal["crt_bg"], ecg_col)
            ecg_w = max(14, ew - 16)
            freq_step = 0.085 if bpm < 95 else (0.115 if bpm < 128 else 0.140)
            grid_fg = _mix(pal["crt_bg"], pal["good"], 0.25)
            hi_ecg = _mix(ecg_col, pal["text"], 0.45)
            dim_ecg = _mix(pal["crt_bg"], ecg_col, 0.55)
            # Rows inside CRT: 6, 7, 8, 9, 10 (baseline row = 9, R-peak = 6..8, S-dip = 10)
            for i in range(ecg_w):
                xx = ex0 + 2 + i
                if i % 8 == 0:
                    put(6, xx, "·", grid_fg, pal["crt_bg"])
                    put(8, xx, "·", grid_fg, pal["crt_bg"])
                    put(10, xx, "·", grid_fg, pal["crt_bg"])
                ph = (self.ecg_phase - i * freq_step) % 1.0
                if 0.04 <= ph < 0.11:
                    # P-wave bump
                    put(8, xx, "▄", dim_ecg, pal["crt_bg"])
                    put(9, xx, "─", dim_ecg, pal["crt_bg"])
                elif 0.15 <= ph < 0.18:
                    # Q-dip
                    put(9, xx, "╲", ecg_col, pal["crt_bg"])
                    put(10, xx, "╰", ecg_col, pal["crt_bg"])
                elif 0.18 <= ph < 0.22:
                    # Towering R-PEAK across 4 rows!
                    put(6, xx, "▲" if ph < 0.20 else "│", hi_ecg, pal["crt_bg"])
                    put(7, xx, "│", hi_ecg, pal["crt_bg"])
                    put(8, xx, "│", ecg_col, pal["crt_bg"])
                    put(9, xx, "│", ecg_col, pal["crt_bg"])
                elif 0.22 <= ph < 0.26:
                    # S-drop down to row 10
                    put(7, xx, "╲", ecg_col, pal["crt_bg"])
                    put(8, xx, "╲", ecg_col, pal["crt_bg"])
                    put(9, xx, "╲", ecg_col, pal["crt_bg"])
                    put(10, xx, "╱", ecg_col, pal["crt_bg"])
                elif 0.34 <= ph < 0.45:
                    # T-wave recovery swell
                    put(8, xx, "~", dim_ecg, pal["crt_bg"])
                    put(9, xx, "─", dim_ecg, pal["crt_bg"])
                else:
                    put(9, xx, "─", dim_ecg, pal["crt_bg"])

            # Right side of ECG monitor: Big numeric BPM + state alert
            bx_r = ex0 + 3 + ecg_w
            bpm_c = _mix(ecg_col, pal["gold"], pulse * 0.45 if stressed else 0.0)
            put_str(6, bx_r, f" {bpm:3d} BPM ", bpm_c, pal["crt_bg"], max_x=ex0 + ew - 1)
            st_lbl = " PANIC!  " if bpm >= 130 else (" SPIKE!  " if bpm >= 110 else " NORMAL  ")
            put_str(8, bx_r, st_lbl, bpm_c, pal["crt_bg"], max_x=ex0 + ew - 1)
            put_str(10, bx_r, " ♥ PULSE " if int(self.t * (bpm / 30.0)) % 2 == 0 else " · PULSE ", ecg_col, pal["crt_bg"], max_x=ex0 + ew - 1)
            put_str(11, ex0 + 2, "BASELINE 72 BPM · ALIBI LIE SPIKE 124 BPM · BREAKDOWN 135 BPM"[: ew - 4], pal["muted"], pal["crt_bg"])

            # Right-Mid Stage Zone (Rows 13..18): ACTIVE STATEMENT + CONTRADICTION LINK!
            claim_txt, _ = self._current_claim(s)
            st_bg = pal["panic_bg"] if s["phase"] == 2 else pal["claim_bg"]
            st_bdr = pal["good"] if cracked else (pal["bad"] if s["phase"] == 2 else pal["gold"])
            ph_lbl = "CONFESSION ON TAPE" if cracked else ("PHASE 2 PANIC EXCUSE!" if s["phase"] == 2 else "PHASE 1 ALIBI STATEMENT")
            draw_box(13, ex0, ew, 6, f"{s['name']} · {ph_lbl}", st_bdr, st_bg, st_bdr)
            put_str(15, ex0 + 3, f"\"{claim_txt}\""[: ew - 6], pal["text"], st_bg)
            ev_sel = self.evidence[self.sel_evid]
            if self.link_flash_t > 0:
                l_col = pal["good"] if self.link_ok else pal["bad"]
                l_txt = "═══✦ CONTRADICTION PROVEN! ✦═══" if self.link_ok else "═══✕ NO MATCH — FALSE LEAD ✕═══"
            else:
                l_col = pal["accent2"]
                l_txt = f"LINKED CARD #{self.sel_evid + 1}: [{ev_sel['kind']}] {ev_sel['text']}"
            put_str(17, ex0 + 3, l_txt[: ew - 6], l_col, st_bg)

            # Visual Alibi Contradiction Link Connectors (Row 19..20)
            link_r = 19
            link_c = pal["good"] if (self.link_flash_t > 0 and self.link_ok) else (pal["bad"] if self.link_flash_t > 0 else pal["accent"])
            put_str(link_r, dx0 + 2, f"── {self.feedback[: stage_w - 10]} "[: stage_w - 6], pal.get(self.feedback_key, pal["gold"]), max_x=stage_w - 2)
            put_str(link_r + 1, max(3, mid - 24), "▼  COMPARE STATEMENT AGAINST EVIDENCE CARDS BELOW  ▼", link_c, max_x=stage_w - 3)

            # Lower Stage Zone: 4 BIG FRAMED EVIDENCE CARDS (2x2 Grid!)
            ev_top = 21
            cw = max(32, (stage_w - 10) // 2)
            ch_card = min(6, max(4, (h - ev_top - 4) // 2))
            for ei, evi in enumerate(self.evidence):
                row_g = ei // 2
                col_g = ei % 2
                cx = 3 + col_g * (cw + 2)
                cy = ev_top + row_g * (ch_card + 1)
                if cy + ch_card >= h - 1:
                    break
                sel_e = (ei == self.sel_evid)
                loc_match = (evi["loc"] is not None and evi["loc"] == s["loc"] and s["phase"] == 1)
                bdr_e = pal["gold"] if sel_e else (pal["accent2"] if evi["kind"] == "LAB REPORT" else pal["border"])
                bg_e = pal["card_sel"] if sel_e else pal["card_bg"]
                key_num = ei + 4
                title_e = f"{'▸' if sel_e else ' '}[{key_num}] CARD #{ei + 1} · {evi['kind']}"
                draw_box(cy, cx, cw, ch_card, title_e, bdr_e, bg_e, pal["gold"] if sel_e else pal["accent2"])
                put_str(cy + 1, cx + 2, evi["text"][: cw - 4], pal["text"] if sel_e else pal["muted"], bg_e)
                if ch_card >= 5:
                    if loc_match:
                        tag_l = f"✦ MATCHES SUSPECT LOCATION ({s['loc']})!"
                        put_str(cy + 2, cx + 2, tag_l[: cw - 4], pal["warn"], bg_e)
                    elif evi["kind"] == "LAB REPORT":
                        put_str(cy + 2, cx + 2, "FORENSIC EVIDENCE · USE ON PANIC EXCUSES"[: cw - 4], pal["accent2"], bg_e)
                    else:
                        put_str(cy + 2, cx + 2, "PRECINCT ALIBI VERIFICATION RECORD"[: cw - 4], pal["muted"], bg_e)
                    if sel_e:
                        put_str(cy + 3, cx + 2, "[Space/Enter] SLAM THIS EVIDENCE!"[: cw - 4], pal["gold"], bg_e)

            # Bottom hint / notebook row (h-2 and h-1)
            if self.show_hint:
                tip = "NOTEBOOK: 1) Find suspect whose location is CLOSED in ALIBI LOG. 2) Break their panic excuse with LAB REPORT!"
                put_str(h - 2, 3, tip[: stage_w - 6], pal["warn"], pal["claim_bg"], max_x=stage_w - 2)
            foot = "[←/→ or 1-3] SUSPECT · [↑/↓ or 4-7] EVIDENCE · [Space/Enter] CONTRADICT! · [c] HINT · [?] MANUAL"
            put_str(h - 1, max(2, mid - len(foot) // 2), foot[: stage_w - 4], pal["accent"], max_x=stage_w - 2)
        else:
            # --- COMPACT MODE (80x20 .. 109x25) ---
            nm = s["name"][:9]
            draw_box(2, 2, 15, 7, nm, frame_c, pal["dossier_bg"], pal["accent"])
            put_str(3, 4, f" {eye_s} ", face_c, pal["dossier_bg"])
            put_str(4, 4, "    └─┘    ", face_c, pal["dossier_bg"])
            put_str(5, 4, f" {mouth_s} ", face_c, pal["dossier_bg"])
            put_str(6, 4, f"STR:{int(stress):3d}%   ", ecg_col, pal["dossier_bg"])
            put_str(7, 4, f"{bpm:3d} BPM    ", ecg_col, pal["dossier_bg"])

            px0 = 19
            avail = max(22, stage_w - px0 - 2)
            # Suspect tabs
            cx = px0
            for idx, sp in enumerate(self.suspects):
                sel = (idx == self.sel_suspect)
                tag = f"{'▸' if sel else ' '}[{idx + 1}]{sp['name']}{'!' if sp['phase'] == 2 else ('*' if sp['phase'] == 3 else '')}"
                put_str(2, cx, tag, pal["gold"] if sel else pal["muted"], pal["claim_bg"] if sel else None, max_x=stage_w - 2)
                cx += len(tag) + 2

            # 3-row ECG strip (rows 3..5)
            ecg_w = max(12, avail - 13)
            put_str(4, px0, "ECG ", pal["muted"])
            for i in range(ecg_w):
                xx = px0 + 4 + i
                ph = (self.ecg_phase - i * (0.12 if bpm < 100 else 0.16)) % 1.0
                if 0.16 <= ph < 0.21:
                    put(3, xx, "╱" if ph < 0.185 else "│", pal["gold"], pal["crt_bg"])
                    put(4, xx, "│", ecg_col, pal["crt_bg"])
                elif 0.21 <= ph < 0.25:
                    put(4, xx, "╲", ecg_col, pal["crt_bg"])
                    put(5, xx, "╱", ecg_col, pal["crt_bg"])
                else:
                    put(4, xx, "─", ecg_col, pal["crt_bg"])
            put_str(4, px0 + 4 + ecg_w, f" {bpm:3d} BPM", ecg_col, max_x=stage_w - 2)

            claim_txt, _ = self._current_claim(s)
            put_str(6, px0, f"CLAIM: \"{claim_txt}\""[:avail], pal["gold"] if s["phase"] == 2 else pal["text"], pal["claim_bg"], max_x=stage_w - 2)
            put_str(8, px0, self.feedback[:avail], pal.get(self.feedback_key, pal["gold"]), max_x=stage_w - 2)

            # 4 evidence lines (rows 10..13)
            for ei, evi in enumerate(self.evidence):
                rr = 10 + ei
                if rr >= h - 3:
                    break
                sel_e = (ei == self.sel_evid)
                line = f"{'▸' if sel_e else ' '}[{ei + 4}] {evi['kind']:<10s} │ {evi['text']}"
                put_str(rr, 2, line[: stage_w - 4].ljust(min(stage_w - 4, 72)), pal["gold"] if sel_e else pal["text"], pal["card_sel"] if sel_e else pal["card_bg"], max_x=stage_w - 2)

            # Last 2 log lines
            for li, (ltxt, lkey) in enumerate(self.log_lines[-2:]):
                if 15 + li < h - 1:
                    put_str(15 + li, 2, f"› {ltxt}"[: stage_w - 4], pal.get(lkey, pal["muted"]), max_x=stage_w - 2)
            put_str(h - 1, 2, "[←/→] Suspect · [↑/↓] Evidence · [Space] CONTRADICT · [c] Hint · [?] Help"[: stage_w - 4], pal["accent"])

        # --- RIGHT COMMAND HUD & PERSISTENT INTERROGATION LOG ---
        if wide:
            hx = stage_w + 2
            hw = w - hx - 1
            put_str(0, hx, "BUREAU CASE FILE"[:hw], pal["gold"], pal["bg2"])
            put_str(1, hx, f"FILE #{self.case_num:02d} · {self.crime_name}"[:hw], pal["accent"], pal["panel"])

            if self.delta_t > 0:
                put_str(3, hx, f"★ {self.delta_text}"[:hw].ljust(hw), pal.get(self.delta_key, pal["gold"]), pal["claim_bg"])
            else:
                put_str(3, hx, f"CRIME TIME: {self.crime_time}"[:hw], pal["text"], pal["panel"])

            put_str(5, hx, f"SCORE      {int(self.score):>8d}"[:hw], pal["gold"], pal["panel"])
            put_str(6, hx, f"BEST       {self.best:>8d}"[:hw], pal["text"], pal["panel"])
            put_str(7, hx, f"SOLVED     {self.solved:>8d}"[:hw], pal["good"], pal["panel"])
            put_str(8, hx, f"STREAK     {'x' + str(max(1, self.streak)):>8s}"[:hw], pal["accent2"], pal["panel"])
            put_str(9, hx, f"TRUST      {pips:>8s}"[:hw], pal["good"] if self.trust == 3 else pal["bad"], pal["panel"])

            # All 3 Suspects Cross-Check Summary
            put_str(11, hx, "─" * hw, pal["border"], pal["panel"])
            put_str(12, hx, "SUSPECT CROSS-CHECK"[:hw], pal["accent"], pal["panel"])
            for idx, sp in enumerate(self.suspects):
                rr = 13 + idx * 2
                if rr + 1 >= h - 10:
                    break
                sel = (idx == self.sel_suspect)
                st_c = pal["good"] if sp["phase"] == 3 else (pal["bad"] if sp["phase"] == 2 else pal["text"])
                put_str(rr, hx, f"{'▸' if sel else ' '}[{idx + 1}] {sp['name']:<7s} {int(sp['bpm']):3d} BPM"[:hw], pal["gold"] if sel else st_c, pal["panel"])
                clm, _ = self._current_claim(sp)
                put_str(rr + 1, hx, f"    {clm}"[:hw], pal["muted"], pal["panel"])

            # Persistent Event Log (8 lines)
            log_r = min(h - 11, 20)
            if log_r + 3 < h:
                put_str(log_r, hx, "─" * hw, pal["border"], pal["panel"])
                put_str(log_r + 1, hx, "INTERROGATION TRANSCRIPT"[:hw], pal["accent"], pal["panel"])
                max_ev = min(8, h - log_r - 3)
                for i, (ltxt, lkey) in enumerate(self.log_lines[-max_ev:]):
                    put_str(log_r + 2 + i, hx, f"› {ltxt}"[:hw], pal.get(lkey, pal["text"]), pal["panel"])

        # Particles & Popups
        for px, py, _, _, ch, ttl, mttl, c0, c1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _mix(c0, c1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, key in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(1, min(stage_w - len(txt) - 2, int(round(px))))
            put_str(ri, ci, txt, pal.get(key, pal["gold"]), pal["bg2"])

        # Centered Help & Symbol Legend Overlay
        if self.show_help:
            ow = min(w - 4, 68)
            oh = min(h - 2, 17)
            ox = (w - ow) // 2
            oy = (h - oh) // 2
            draw_box(oy, ox, ow, oh, "THE BUREAU OF ASH · DETECTIVE MANUAL", pal["gold"], pal["panel"], pal["gold"])
            lines = [
                ("GOAL: Catch the lone liar in 2 phases before Trust hits 0!", pal["text"]),
                ("HOW TO CRACK A CASE:", pal["accent"]),
                ("  PHASE 1 (ALIBI): Two suspects' places were OPEN; the culprit's", pal["text"]),
                ("    claimed location was CLOSED @ crime time. Slam that ALIBI LOG!", pal["warn"]),
                ("  PHASE 2 (PANIC): Culprit's pulse spikes to 124 BPM & they sweat.", pal["text"]),
                ("    They invent a frantic excuse -> slam the LAB REPORT to break!", pal["good"]),
                ("POLYGRAPH SIGNALS:", pal["accent"]),
                ("  72 BPM (Green)  = Composed     124 BPM (Amber) = Alibi Cracked", pal["good"]),
                ("  135 BPM (Red)   = Confessed    Sweat drops '   = High Stress", pal["bad"]),
                ("CONTROLS:", pal["accent"]),
                ("  [←/→] or [1-3] Focus Suspect    [↑/↓] or [4-7] Select Evidence", pal["text"]),
                ("  [Space/Enter]  Slam Contradiction (or Advance Next Case)", pal["text"]),
                ("  [c/x] Toggle Detective Hint     [r] Instant New Run", pal["text"]),
                ("Press [?], [Esc], or [Space] to resume interrogation.", pal["gold"]),
            ]
            for i, (txt, col) in enumerate(lines):
                if oy + 1 + i < oy + oh - 1:
                    put_str(oy + 1 + i, ox + 2, txt[: ow - 4], col, pal["panel"])

        return self._encode_rows(ch_buf, fg_buf, bg_buf, use_color)
