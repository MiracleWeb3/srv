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


SUSPECT_POOL = ["VANCE", "KIRA", "ORLOV", "SLOAN", "NORA", "KANE", "VERA", "COLE"]
CRIME_POOL = ["VAULT HEIST", "LAB THEFT", "CIPHER LEAK", "DOCK MURDER", "SAFE CRACK"]
TIME_POOL = ["20:00", "21:00", "22:00", "23:00"]
LOC_POOL = ["DOCKS", "METRO", "LOUNGE", "HOTEL", "ROOF", "CAFE", "CLUB", "YARD"]
FORENSIC_PAIRS = [
    ("Burglar forced the lock!", "LOCK INTACT (KEY USED)"),
    ("Cameras were dead all night!", "CCTV ONLINE AT CRIME"),
    ("I never wore leather gloves!", "GLOVE FIBER AT SCENE"),
    ("I left the building at 19:00!", "BADGE EXIT LOG: 23:30"),
]


class Game:
    TITLE = "THE BUREAU OF ASH"
    CONTROLS = "[←/→] Допрос · [↑/↓] Улики · [Space] Уличить · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamically scales 7..22 rows, 52..112 cols
        self.sfx = sfx

        self.case_num = 0
        self.solved = 0
        self.streak = 0
        self.score = 0.0
        self.best = 0
        self.trust = 3

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 214

        self.t = 0.0
        self.ecg_phase = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.case_state = "INTERROGATE"  # INTERROGATE | SOLVED | LAWYER
        self.state_t = 0.0
        self.auto_step_t = 0.55

        self.sel_suspect = 0
        self.sel_evid = 0
        self.show_hint = False
        self.feedback = "[Space] CONTRADICT! Match lie & evidence"
        self.feedback_rgb = (180, 195, 225)
        self.feedback_t = 0.0

        self.particles = []
        self.popups = []

        self.suspects = []
        self.evidence = []
        self.culprit_idx = 0
        self.crime_name = "VAULT HEIST"
        self.crime_time = "21:00"
        self._generate_case()

    def _generate_case(self):
        self.case_num += 1
        self.trust = 3
        self.case_state = "INTERROGATE"
        self.state_t = 0.0
        self.show_hint = False

        names = random.sample(SUSPECT_POOL, 3)
        locs = random.sample(LOC_POOL, 3)
        self.crime_name = random.choice(CRIME_POOL)
        self.crime_time = random.choice(TIME_POOL)
        self.culprit_idx = random.randrange(3)
        panic_claim, forensic_ev = random.choice(FORENSIC_PAIRS)

        bad_loc = locs[0]
        ok_locs = [locs[1], locs[2]]
        ok_i = 0

        self.suspects = []
        for idx, name in enumerate(names):
            is_guilty = (idx == self.culprit_idx)
            if is_guilty:
                claim_p1 = f"At {bad_loc} @ {self.crime_time}"
                self.suspects.append({
                    "name": name,
                    "guilty": True,
                    "phase": 1,  # 1=alibi lie, 2=forensic lie, 3=confessed
                    "claim_p1": claim_p1,
                    "claim_p2": panic_claim,
                    "tag_p1": "alibi",
                    "tag_p2": "forensic",
                    "stress": 10.0,
                    "target_stress": 10.0,
                    "bpm": 72.0,
                    "target_bpm": 72.0,
                    "sweat_y": 0.0,
                })
            else:
                loc = ok_locs[ok_i]
                ok_i += 1
                self.suspects.append({
                    "name": name,
                    "guilty": False,
                    "phase": 1,
                    "claim_p1": f"At {loc} @ {self.crime_time}",
                    "claim_p2": "",
                    "tag_p1": None,
                    "tag_p2": None,
                    "stress": 8.0,
                    "target_stress": 8.0,
                    "bpm": float(random.randint(68, 76)),
                    "target_bpm": 72.0,
                    "sweat_y": 0.0,
                })

        self.evidence = [
            {"text": f"{bad_loc} SHUT @ {self.crime_time}", "tag": "alibi", "kind": "ALIBI"},
            {"text": f"{ok_locs[0]} OPEN @ {self.crime_time}", "tag": "ok0", "kind": "LOG  "},
            {"text": f"{ok_locs[1]} OPEN @ {self.crime_time}", "tag": "ok1", "kind": "LOG  "},
            {"text": forensic_ev, "tag": "forensic", "kind": "LAB  "},
        ]
        random.shuffle(self.evidence)

        # Built-in solvability proof: unique contradiction for Phase 1 and Phase 2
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
        self.feedback = "[Space] CONTRADICT! Match alibi & evid"
        self.feedback_rgb = (175, 195, 225)
        self.feedback_t = 0.0

    def _current_claim(self, s):
        if s["phase"] == 1:
            return s["claim_p1"], s["tag_p1"]
        if s["phase"] == 2:
            return s["claim_p2"], s["tag_p2"]
        return "I DID IT! I CONFESS!", None

    def _sparks(self, x, y, count, rgb0, rgb1=(180, 35, 55)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-1.2, 1.2),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-15.0, 15.0),
                random.uniform(-5.5, 5.5),
                random.choice(["✦", "✧", "*", "·", "'"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 1.05, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.case_num = 0
            self.solved = 0
            self.streak = 0
            self.score = 0.0
            self.crash_timer = 0.0
            self._generate_case()

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if self.case_state != "INTERROGATE":
            if action in ("action", "slow"):
                self._generate_case()
                self.sfx.play("select")
            return
        if action == "left":
            self.sel_suspect = (self.sel_suspect - 1) % 3
            self.sfx.play("select")
        elif action == "right":
            self.sel_suspect = (self.sel_suspect + 1) % 3
            self.sfx.play("select")
        elif action == "jump":
            self.sel_evid = (self.sel_evid - 1) % len(self.evidence)
            self.sfx.play("select")
        elif action == "down":
            self.sel_evid = (self.sel_evid + 1) % len(self.evidence)
            self.sfx.play("select")
        elif action == "slow":
            self.show_hint = not self.show_hint
            self.sfx.play("select")
        elif action == "action":
            self._contradict(from_user=True)

    def _contradict(self, from_user=False, download_done=False):
        if self.case_state != "INTERROGATE":
            return
        s = self.suspects[self.sel_suspect]
        ev = self.evidence[self.sel_evid]
        _, req_tag = self._current_claim(s)
        py_mid = max(2.0, min(self.h - 3.0, self.h * 0.35))

        if req_tag is not None and ev["tag"] == req_tag:
            self.hitstop_t = 0.052
            self.shake_t = 0.28
            self.shake_mag = 1.4
            if s["phase"] == 1:
                s["phase"] = 2
                s["target_stress"] = 68.0
                s["target_bpm"] = 124.0
                s["bpm"] = 118.0
                self.score += 100
                self.border_flash = 0.28
                self.border_flash_col = 208
                self._sparks(9.0, py_mid, 18, (255, 235, 130), (255, 75, 55))
                self.feedback = ">> CONTRADICTION! ALIBI CRACKED! PRESS AGAIN! <<"
                self.feedback_rgb = (255, 215, 95)
                self.feedback_t = 1.8
                if from_user:
                    self.sfx.play("deflect")
                    self._popup(20.0, py_mid, "CONTRADICT! 124 BPM!", (255, 200, 85))
            else:
                s["phase"] = 3
                s["target_stress"] = 100.0
                s["target_bpm"] = 135.0
                s["bpm"] = 135.0
                self.case_state = "SOLVED"
                self.state_t = 0.0
                self.solved += 1
                self.streak = min(5, self.streak + 1) if self.trust == 3 else 1
                bonus = (250 + self.trust * 50) * self.streak
                self.score += bonus
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("win")
                self.border_flash = 0.34
                self.border_flash_col = 226
                self._sparks(9.0, py_mid, 24, (255, 245, 155), (105, 255, 175))
                self.feedback = f">> CONFESSED! {s['name']} GUILTY! +{bonus} (x{self.streak}) <<"
                self.feedback_rgb = (120, 255, 165)
                self.feedback_t = 2.0
                if from_user:
                    self._popup(20.0, py_mid, f"BROKEN! 135 BPM +{bonus}", (125, 255, 170))
        else:
            self.trust -= 1
            self.streak = 0
            self.hitstop_t = 0.045
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.border_flash = 0.26
            self.border_flash_col = 196
            self._sparks(24.0, py_mid + 1.0, 12, (255, 115, 120), (165, 25, 40))
            if from_user:
                self.sfx.play("crash")
            if self.trust <= 0:
                self.case_state = "LAWYER"
                self.state_t = 0.0
                self.feedback = "LAWYER CALLED! CASE DISMISSED · [Space] NEW CASE"
                self.feedback_rgb = (255, 85, 105)
                if not self.auto_mode:
                    self.crash_timer = 0.45
                    self.score = 0.0
                    self.solved = 0
                    if download_done:
                        self.crashed_after_done = True
            else:
                self.feedback = f"NO CONTRADICTION! TRUST {self.trust}/3 LEFT"
                self.feedback_rgb = (255, 105, 115)
                self.feedback_t = 1.5
                if from_user:
                    self._popup(22.0, py_mid + 1.0, "FALSE LEAD! -1", (255, 85, 105))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.feedback_t = max(0.0, self.feedback_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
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

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.85, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.case_state != "INTERROGATE":
            self.state_t += dt
            if self.state_t >= 1.75:
                self._generate_case()
            return

        if self.auto_mode:
            self.auto_step_t -= dt
            if self.auto_step_t <= 0:
                self.auto_step_t = 0.50
                if self.sel_suspect != self.culprit_idx:
                    self.sel_suspect = (self.sel_suspect + 1) % 3
                else:
                    s = self.suspects[self.culprit_idx]
                    _, req_tag = self._current_claim(s)
                    if self.evidence[self.sel_evid]["tag"] != req_tag:
                        self.sel_evid = (self.sel_evid + 1) % len(self.evidence)
                    else:
                        self._contradict(from_user=False, download_done=download_done)
                        self.auto_step_t = 0.85

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[13, 10, 14] if r == 0 else [10, 9, 13 + (r % 2)] for _ in range(w)] for r in range(h)]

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

        s = self.suspects[self.sel_suspect]
        stress = s["stress"]
        bpm = int(round(s["bpm"]))
        stressed = stress >= 40.0
        cracked = s["phase"] == 3
        pulse = 0.5 + 0.5 * math.sin(self.t * (10.0 if stressed else 4.0))

        large_mode = (h >= 12 and w >= 66)
        lamp_rgb = _lerp_rgb((235, 165, 75), (245, 55, 75), min(1.0, stress / 100.0))
        frame_c = _lerp_rgb((155, 125, 90), (255, 95, 105), min(1.0, stress / 100.0))
        face_c = _lerp_rgb((235, 215, 185), (255, 175, 165), min(1.0, stress / 100.0))
        ecg_base_col = _lerp_rgb((65, 235, 140), (255, 65, 85), min(1.0, max(0.0, (s["bpm"] - 75.0) / 55.0)))

        if cracked:
            eye_s = "(x)   (x)"
            eye_l = " (x)     (x) "
            brow_l = " ╲__     __/ "
            mouth_s = " (─────) "
            mouth_l = "   (─────)   "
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

        if not large_mode:
            # COMPACT MODE (h = 7..11): 13x5 portrait + right interrogation desk
            add_glow(2, 7, lamp_rgb, 3, 9, 0.34 if not stressed else 0.44)
            nm = s["name"][:7]
            p_rows = [
                (f"╭─{nm:^9s}─╮", frame_c),
                (f"│ {eye_s} │", face_c),
                ("│    └─┘    │", face_c),
                (f"│ {mouth_s} │", face_c),
                (f"╰─STR:{int(stress):3d}%──╯", frame_c),
            ]
            for ri, (line, col) in enumerate(p_rows):
                for ci, ch in enumerate(line):
                    fg = frame_c if ch in ("╭", "╮", "╰", "╯", "│", "─") else col
                    put(1 + ri, 1 + ci, ch, fg)
            sweat_row = int(s["sweat_y"]) if stressed and not cracked else -1
            if 0 <= sweat_row <= 2:
                put(2 + sweat_row, 12, "'", (115, 235, 255))

            px0 = 15
            avail = max(20, w - 1 - px0)

            # Row 1: Suspect tabs
            cx = px0
            for idx, sp in enumerate(self.suspects):
                sel = (idx == self.sel_suspect)
                tag = f"{'▸' if sel else ' '}{idx + 1}:{sp['name']}"
                if sp["phase"] == 2:
                    tag += "!"
                elif sp["phase"] == 3:
                    tag += "*"
                t_fg = (255, 235, 130) if sel else (130, 125, 145)
                t_bg = (48, 34, 24) if sel else None
                for ch in tag:
                    if cx < w - 1:
                        put(1, cx, ch, t_fg, shake=False, bg_override=t_bg)
                        cx += 1
                cx += 1

            # Row 2: 1-row ECG Oscilloscope
            bpm_txt = f" {bpm:3d} BPM"
            ecg_lbl = "ECG "
            ecg_w = max(8, avail - len(ecg_lbl) - len(bpm_txt))
            put_str(2, px0, ecg_lbl, (125, 145, 165))
            for i in range(ecg_w):
                ph = (self.ecg_phase - i * (0.14 if bpm < 100 else 0.19)) % 1.0
                if 0.03 <= ph < 0.09:
                    ch, glow_m = "~", 0.75
                elif 0.13 <= ph < 0.17:
                    ch, glow_m = "╲", 0.90
                elif 0.17 <= ph < 0.23:
                    ch, glow_m = "╱" if ph < 0.20 else "│", 1.0
                    if i % 3 == 0:
                        add_glow(2, px0 + len(ecg_lbl) + i, ecg_base_col, 1, 2, 0.22)
                elif 0.23 <= ph < 0.28:
                    ch, glow_m = "╲", 0.90
                elif 0.36 <= ph < 0.44:
                    ch, glow_m = "~", 0.70
                else:
                    ch, glow_m = "─", 0.42
                put(2, px0 + len(ecg_lbl) + i, ch, _lerp_rgb((28, 42, 48), ecg_base_col, glow_m), shake=False)
            bpm_col = _lerp_rgb(ecg_base_col, (255, 245, 180), pulse * 0.45 if stressed else 0.0)
            put_str(2, px0 + len(ecg_lbl) + ecg_w, bpm_txt, bpm_col)

            # Row 3: Claim
            claim_txt, _ = self._current_claim(s)
            c_col = (255, 225, 145) if s["phase"] == 2 else ((130, 255, 175) if cracked else (240, 235, 220))
            put_str(3, px0, f"CLAIM: \"{claim_txt}\""[:avail], c_col)

            # Row 4: Evidence
            ev = self.evidence[self.sel_evid]
            put_str(4, px0, f"▸EVID {self.sel_evid + 1}/{len(self.evidence)}: {ev['text']}"[:avail], (115, 235, 255), bg_override=(18, 30, 44))

            # Row 5: Feedback
            fb_col = _lerp_rgb(self.feedback_rgb, (255, 255, 220), pulse * 0.5) if self.feedback_t > 0 else self.feedback_rgb
            put_str(5, px0, self.feedback[:avail], fb_col)

            # If h is 8..11, show extra evidence list lines cleanly!
            if h >= 9:
                for ei, evi in enumerate(self.evidence):
                    rr = 6 + ei
                    if rr >= h - 1:
                        break
                    sel_e = (ei == self.sel_evid)
                    put_str(
                        rr,
                        2,
                        f"{'▸' if sel_e else ' '} [{ei + 1}] {evi['kind']} · {evi['text']}"[: max(10, w - 4)],
                        (120, 240, 255) if sel_e else (120, 128, 152),
                        bg_override=(18, 32, 46) if sel_e else None,
                    )
        else:
            # FULL NOIR INTERROGATION ROOM (h >= 12, w >= 66)
            # Overhead swinging tungsten lamp + conical warm/crimson spotlight on portrait!
            sway = int(round(math.sin(self.t * 1.9) * 1.4))
            lamp_c = 10 + sway
            add_glow(2, lamp_c, lamp_rgb, 4, 10, 0.36 if not stressed else 0.48)
            add_glow(6, 10, lamp_rgb, 5, 11, 0.24 if not stressed else 0.36)
            put_str(1, max(1, lamp_c - 2), "═╤═", (255, 235, 165))
            put_str(2, max(1, lamp_c - 1), "╱░╲", _lerp_rgb((255, 220, 120), (255, 95, 95), min(1.0, stress / 100.0)))

            # Large Expressive ASCII Suspect Portrait (19 cols x 9 rows, rows 3..11)
            nm = s["name"][:9]
            hat_c = _lerp_rgb((82, 72, 86), (135, 62, 72), min(1.0, stress / 100.0))
            coat_c = (78, 72, 92)
            st_bars = int(round((stress / 100.0) * 8))
            st_meter = ("█" * st_bars) + ("░" * (8 - st_bars))
            big_rows = [
                (f"╭───{nm:^9s}───╮", frame_c),
                ("│   ▄███████▄   │", hat_c),
                (f"│ {brow_l} │", face_c),
                (f"│ {eye_l} │", face_c),
                ("│      └─┘      │", face_c),
                (f"│ {mouth_l} │", face_c),
                ("│  ╱╲_______╱╲  │", coat_c),
                (f"│ STR {st_meter} │", _lerp_rgb((235, 195, 95), (255, 70, 90), min(1.0, stress / 100.0))),
                (f"╰───{bpm:3d} BPM────╯", frame_c),
            ]
            for ri, (line, col) in enumerate(big_rows):
                rr = 3 + ri
                if rr >= h - 1:
                    break
                for ci, ch in enumerate(line):
                    fg = frame_c if ch in ("╭", "╮", "╰", "╯", "│", "─") and ri in (0, 8) else (frame_c if ci in (0, len(line) - 1) else col)
                    put(rr, 1 + ci, ch, fg)

            # Falling animated sweat drops "'" on temple when stressed, or cigar smoke when calm!
            if stressed and not cracked:
                sy1 = int(s["sweat_y"])
                sy2 = int((s["sweat_y"] + 1.8) % 4.0)
                if 0 <= sy1 <= 3 and 5 + sy1 < h - 1:
                    put(5 + sy1, 15, "'", (125, 240, 255))
                if 0 <= sy2 <= 3 and 5 + sy2 < h - 1:
                    put(5 + sy2, 3, "'", (105, 215, 245))
            elif not cracked:
                # Subtle drifting noir smoke curl on right of portrait
                sm_x = 16 + int(round(math.sin(self.t * 2.5)))
                put(7, sm_x, "~", (105, 102, 118))
                put(6, sm_x + (1 if int(self.t * 2) % 2 == 0 else -1), "·", (80, 78, 96))

            # Right Interrogation Desk (cols 20 .. w-2)
            px0 = 20
            avail = max(28, w - 1 - px0)

            # Row 1: Suspect Selector Tabs
            cx = px0
            for idx, sp in enumerate(self.suspects):
                sel = (idx == self.sel_suspect)
                st_ch = "*" if sp["phase"] == 3 else ("!" if sp["phase"] == 2 else " ")
                tag = f"{'▸' if sel else ' '}[{idx + 1}] {sp['name']}{st_ch}"
                t_fg = (255, 235, 130) if sel else (130, 125, 148)
                t_bg = (52, 36, 24) if sel else (16, 14, 20)
                for ch in tag:
                    if cx < w - 1:
                        put(1, cx, ch, t_fg, shake=False, bg_override=t_bg)
                        cx += 1
                cx += 2

            # Rows 2..4: 3-ROW HIGH-RES ECG OSCILLOSCOPE WAVEFORM!
            bpm_txt = f" {bpm:3d} BPM"
            ecg_lbl = "ECG "
            ecg_w = max(12, avail - len(ecg_lbl) - len(bpm_txt))
            put_str(3, px0, ecg_lbl, (130, 150, 175))
            freq_step = 0.11 if bpm < 95 else (0.14 if bpm < 128 else 0.16)
            for i in range(ecg_w):
                xx = px0 + len(ecg_lbl) + i
                ph = (self.ecg_phase - i * freq_step) % 1.0
                # Default faint oscilloscope grid dot
                if i % 6 == 0:
                    put(2, xx, "·", (26, 36, 40), shake=False)
                    put(4, xx, "·", (26, 36, 40), shake=False)
                if 0.03 <= ph < 0.09:
                    put(3, xx, "▀", _lerp_rgb((30, 50, 50), ecg_base_col, 0.72), shake=False)
                elif 0.13 <= ph < 0.16:
                    put(3, xx, "╲", ecg_base_col, shake=False)
                    put(4, xx, "╰", ecg_base_col, shake=False)
                elif 0.16 <= ph < 0.21:
                    # Towering R-PEAK across top & middle rows!
                    put(2, xx, "╱" if ph < 0.185 else "│", _lerp_rgb(ecg_base_col, (255, 255, 230), 0.45), shake=False)
                    put(3, xx, "│", ecg_base_col, shake=False)
                    if i % 2 == 0:
                        add_glow(2, xx, ecg_base_col, 1, 2, 0.26)
                elif 0.21 <= ph < 0.25:
                    put(2, xx, "╲", ecg_base_col, shake=False)
                    put(3, xx, "╲", ecg_base_col, shake=False)
                    put(4, xx, "╱", ecg_base_col, shake=False)
                elif 0.34 <= ph < 0.44:
                    put(3, xx, "~", _lerp_rgb((28, 48, 48), ecg_base_col, 0.78), shake=False)
                else:
                    put(3, xx, "─", _lerp_rgb((24, 38, 42), ecg_base_col, 0.48), shake=False)

            bpm_col = _lerp_rgb(ecg_base_col, (255, 245, 180), pulse * 0.45 if stressed else 0.0)
            put_str(3, px0 + len(ecg_lbl) + ecg_w, bpm_txt, bpm_col)
            st_lbl = "ALARM!" if bpm >= 125 else ("SPIKE!" if bpm >= 100 else "CALM  ")
            put_str(2, px0 + len(ecg_lbl) + ecg_w + 1, st_lbl, bpm_col)

            # Row 5: Active Suspect Claim Box
            claim_txt, _ = self._current_claim(s)
            c_col = (255, 225, 145) if s["phase"] == 2 else ((130, 255, 175) if cracked else (245, 238, 222))
            c_bg = (42, 26, 22) if s["phase"] == 2 else (20, 18, 26)
            put_str(5, px0, f"CLAIM: \"{claim_txt}\""[:avail].ljust(min(avail, 44)), c_col, bg_override=c_bg)

            # Rows 6..10: FULL MULTI-EVIDENCE CASEBOARD (all 4 cards visible!)
            put_str(6, px0, "EVIDENCE DOSSIER ([↑/↓] select, [Space] CONTRADICT):"[:avail], (145, 165, 195))
            for ei, evi in enumerate(self.evidence):
                rr = 7 + ei
                if rr >= h - 2:
                    break
                sel_e = (ei == self.sel_evid)
                prefix = "▸" if sel_e else " "
                line = f"{prefix}[{ei + 1}] {evi['kind']} │ {evi['text']}"[:avail]
                if sel_e:
                    line = line.ljust(min(avail, 44))
                    add_glow(rr, px0 + 12, (70, 215, 255), 1, 10, 0.18)
                put_str(
                    rr,
                    px0,
                    line,
                    (130, 245, 255) if sel_e else (140, 145, 168),
                    bg_override=(18, 36, 52) if sel_e else None,
                )

            # Feedback Banner below evidence list
            fb_r = min(h - 2, 11)
            fb_col = _lerp_rgb(self.feedback_rgb, (255, 255, 220), pulse * 0.5) if self.feedback_t > 0 else self.feedback_rgb
            put_str(fb_r, px0, self.feedback[:avail], fb_col)

            # Extra bottom section (h >= 15): Full 3-Suspect Alibi Timeline Cross-Reference Table!
            if h >= 15:
                ty = 13
                put_str(ty, 2, "─" * max(10, w - 4), (54, 46, 58))
                if ty + 1 < h - 1:
                    put_str(
                        ty + 1,
                        2,
                        f"ALIBI CROSS-CHECK ({self.crime_name} @ {self.crime_time}) · [←/→] Focus Suspect",
                        (235, 185, 105),
                    )
                for idx, sp in enumerate(self.suspects):
                    rr = ty + 2 + idx
                    if rr >= h - 1:
                        break
                    sel = (idx == self.sel_suspect)
                    clm, _ = self._current_claim(sp)
                    status = "CONFESSED" if sp["phase"] == 3 else ("PANICKING" if sp["phase"] == 2 else "COMPOSED ")
                    st_col = (125, 255, 170) if sp["phase"] == 3 else ((255, 185, 85) if sp["phase"] == 2 else (145, 150, 175))
                    row_txt = f"{'▸' if sel else ' '} {idx + 1}. {sp['name']:<6s} │ {int(sp['bpm']):3d} BPM │ {status} │ \"{clm}\""
                    put_str(
                        rr,
                        2,
                        row_txt[: max(10, w - 4)],
                        (255, 240, 185) if sel else st_col,
                        bg_override=(34, 24, 22) if sel else None,
                    )

        # Particles & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px))))
            col = _lerp_rgb((35, 28, 32), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Bottom playfield row (h - 1): Noir case brief / optional hint
        if self.show_hint:
            brief = "NOTE: Match SHUT location to alibi first, then break their panic excuse with LAB!"
            b_col = (255, 220, 125)
        else:
            brief = f"FILE #{self.case_num:02d}: {self.crime_name} @ {self.crime_time} · [←/→] Suspect · [↑/↓] Card · [Space] CONTRADICT"
            b_col = (145, 138, 160)
        put_str(h - 1, 1, brief[: max(1, w - 2)], b_col)

        # Row 0: Top HUD
        pips = "●" * self.trust + "○" * max(0, 3 - self.trust)
        st_tag = f" x{self.streak}" if self.streak > 1 else ""
        left_h = (
            f"BUREAU OF ASH · CASE #{self.case_num:02d}{st_tag}"
            if not self.auto_mode
            else f"AUTO DEMO · BUREAU #{self.case_num:02d}"
        )
        right_h = f"TRUST {pips} · SOLVED {self.solved} · BEST {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            right_h = f"TR {pips} · S:{self.solved} · B:{self.best}"
            left_h = left_h[: max(8, w - len(right_h) - 3)]
        put_str(0, 1, left_h, (245, 195, 105))
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            if rhx + i < w:
                put(0, rhx + i, ch, (255, 230, 130), shake=False)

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

        # Bottom rail (row height + 1): Suspect Stress / Composure bar
        fill = int(round((min(100.0, max(0.0, stress)) / 100.0) * w))
        if not use_color:
            rows.append(("━" * fill) + ("─" * (w - fill)))
            return rows
        rail = []
        if fill > 0:
            rc = _lerp_rgb((245, 190, 85), (255, 65, 85), min(1.0, stress / 100.0))
            rail.append(f"\x1b[38;2;{rc[0]};{rc[1]};{rc[2]};48;2;36;18;20m{'━' * fill}")
        if fill < w:
            rail.append(f"\x1b[38;2;65;55;68;48;2;12;10;15m{'─' * (w - fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
