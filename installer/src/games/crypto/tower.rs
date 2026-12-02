//! Tower Climb — 32-bit shaded medieval/cyber stone tower with beveled brick tiers,
//! glowing wall torch sconces, `draw_hd_icon` ("chest" | "diamond" | "skull") inside arched doors,
//! HD knight climber, and 3 difficulty levels (Лёгкий / Средний / Хардкор).

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_gladiator, draw_hd_icon, HD_OUTLINE};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, fmt_rub, fmt_signed_rub, step_bet, StageRect,
    BET_STEPS, COL_CYAN_HI, COL_EMERALD_HI, COL_GOLD_HI, COL_GOLD_LO, COL_GOLD_MID, COL_RUBY_HI,
    COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const FLOORS: usize = 8;
const MAX_DOORS: usize = 4;

#[derive(Clone, Copy)]
struct Difficulty {
    name: &'static str,
    doors: usize,
    traps: usize,
    mults: [f64; FLOORS],
}

const DIFFS: [Difficulty; 3] = [
    Difficulty {
        name: "Лёгкий",
        doors: 4,
        traps: 1,
        mults: [1.28, 1.68, 2.22, 2.95, 3.90, 5.20, 7.00, 9.60],
    },
    Difficulty {
        name: "Средний",
        doors: 3,
        traps: 1,
        mults: [1.45, 2.15, 3.20, 4.75, 7.05, 10.5, 15.5, 22.0],
    },
    Difficulty {
        name: "Хардкор",
        doors: 3,
        traps: 2,
        mults: [2.85, 8.20, 23.5, 65.0, 145.0, 240.0, 325.0, 420.0],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClimbState {
    Climbing,
    CashedOut,
    Trapped,
    SummitWin,
}

pub struct TowerClimb {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    started: bool,
    ever_played: bool,
    show_help: bool,

    bank: i64,
    best: i64,
    bet: i64,
    bet_locked: bool,
    diff_idx: usize,

    // For each floor 0..8 and door 0..4: true = trap (skull)
    traps: [[bool; MAX_DOORS]; FLOORS],
    opened_door: [Option<usize>; FLOORS],
    cur_floor: usize,
    sel_door: usize,
    climber_y_f: f32,
    state: ClimbState,
    last_payout: i64,

    t: f32,
    shake_t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl TowerClimb {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("obsidian")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 100,
            bet_locked: false,
            diff_idx: 1, // Средний default
            traps: [[false; MAX_DOORS]; FLOORS],
            opened_door: [None; FLOORS],
            cur_floor: 0,
            sel_door: 1,
            climber_y_f: 0.0,
            state: ClimbState::Climbing,
            last_payout: 0,
            t: 0.0,
            shake_t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.reset_tower();
        g
    }

    fn diff(&self) -> Difficulty {
        DIFFS[self.diff_idx]
    }

    fn reset_tower(&mut self) {
        let d_cfg = self.diff();
        for f in 0..FLOORS {
            self.traps[f] = [false; MAX_DOORS];
            let mut order = [0usize, 1, 2, 3];
            self.rng.shuffle(&mut order[..d_cfg.doors]);
            for &idx in order.iter().take(d_cfg.traps) {
                self.traps[f][idx] = true;
            }
            self.opened_door[f] = None;
        }
        self.cur_floor = 0;
        self.sel_door = (d_cfg.doors / 2).min(d_cfg.doors - 1);
        self.climber_y_f = 0.0;
        self.state = ClimbState::Climbing;
        self.bet_locked = false;
        self.last_payout = 0;
        self.bet = clamp_bet(self.bet, self.bank);
    }

    fn current_mult(&self) -> f64 {
        if self.cur_floor == 0 {
            1.0
        } else {
            self.diff().mults[(self.cur_floor - 1).min(FLOORS - 1)]
        }
    }

    fn open_door(&mut self, sfx: &mut Sfx) {
        if self.state != ClimbState::Climbing {
            if self.bank >= BET_STEPS[0] {
                self.reset_tower();
                sfx.play(SfxKind::Select);
            }
            return;
        }

        if !self.bet_locked {
            if self.bank < BET_STEPS[0] {
                return;
            }
            self.bet = clamp_bet(self.bet, self.bank);
            self.bank -= self.bet;
            self.bet_locked = true;
        }

        let f = self.cur_floor;
        let d = self.sel_door.min(self.diff().doors - 1);
        self.opened_door[f] = Some(d);

        let st = StageRect::compute(self.w, self.h, 2);
        let floor_frac = 1.0 - (f as f32 + 0.5) / FLOORS as f32;
        let fx = st.cx_px() as f32 + (d as f32 - (self.diff().doors as f32 - 1.0) * 0.5) * (st.pw as f32 * 0.14);
        let fy = st.py0 as f32 + 4.0 + floor_frac * (st.ph as f32 - 8.0);

        if self.traps[f][d] {
            self.state = ClimbState::Trapped;
            self.shake_t = 0.36;
            self.bet = clamp_bet(self.bet, self.bank);
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, fx, fy, 44, 56.0, COL_RUBY_HI, COL_GOLD_HI, 22.0);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (fy / 2.0).max(3.0),
                format!("ЧЕРЕП! ЛОВУШКА -{}", fmt_rub(self.bet)),
                self.th.bg,
                self.th.bad,
            );
        } else {
            self.cur_floor += 1;
            let m = self.current_mult();
            let pot = (self.bet as f64 * m).round() as i64;
            sfx.play(SfxKind::Coin);
            let burst_col = if f >= 5 { COL_CYAN_HI } else { COL_GOLD_HI };
            self.particles.burst(&mut self.rng, fx, fy, 26, 40.0, burst_col, COL_EMERALD_HI, 16.0);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (fy / 2.0).max(3.0),
                format!("ЭТАЖ {} · ×{:.2} ({})", self.cur_floor, m, fmt_rub(pot)),
                self.th.bg,
                if f >= 5 { COL_CYAN_HI } else { self.th.gold },
            );

            if self.cur_floor >= FLOORS {
                self.bank += pot;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_payout = pot;
                self.state = ClimbState::SummitWin;
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, st.cx_px() as f32, st.py0 as f32 + 10.0, 54, 66.0, COL_GOLD_HI, COL_EMERALD_HI, 20.0);
            }
        }
    }

    fn cashout(&mut self, sfx: &mut Sfx) {
        if self.state != ClimbState::Climbing || self.cur_floor == 0 {
            return;
        }
        let m = self.current_mult();
        let payout = (self.bet as f64 * m).round() as i64;
        self.bank += payout;
        if self.bank > self.best {
            self.best = self.bank;
        }
        self.last_payout = payout;
        self.state = ClimbState::CashedOut;
        sfx.play(SfxKind::Win);
        let st = StageRect::compute(self.w, self.h, 2);
        self.particles.burst(&mut self.rng, st.cx_px() as f32, st.cy_px() as f32, 36, 48.0, COL_GOLD_HI, COL_EMERALD_HI, 18.0);
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + 5) as f32,
            format!("ЗАБРАНО {} ({})", fmt_rub(payout), fmt_signed_rub(payout - self.bet)),
            self.th.bg,
            self.th.good,
        );
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.reset_tower();
        sfx.play(SfxKind::Coin);
    }

    /// Wall-mounted glowing torch sconce with iron bracket + flickering volumetric firelight!
    fn draw_torch_hd(&self, canvas: &mut PixelCanvas, hx: i32, hy: i32, dir: f32, seed: f32) {
        let fl = 0.72 + 0.28 * (self.t * 11.5 + seed).sin();
        let fx = hx as f32 + dir * 5.0;
        let fy = hy as f32 - 1.5;
        canvas.radial_glow_hd(fx as i32, fy as i32, (22.0 * fl) as i32, (10.0 * fl) as i32, rgb(252, 146, 52), 0.36 * fl);
        // Wrought-iron sconce bracket
        canvas.fill_capsule_hd(hx as f32, hy as f32 + 1.5, fx, hy as f32 + 0.5, 0.85, rgb(124, 132, 152), rgb(44, 48, 62), Some(HD_OUTLINE));
        // Multi-layer flame polygon
        let outer = [
            (fx - 2.6, fy + 1.5),
            (fx + (self.t * 14.0 + seed).sin() * 1.1, fy - 3.6 * fl),
            (fx + 2.6, fy + 1.5),
        ];
        canvas.fill_poly_grad_hd(&outer, COL_GOLD_HI, rgb(236, 86, 42), None);
        canvas.set_hd(fx as i32, fy as i32, rgb(255, 254, 236));
    }
}

impl Game for TowerClimb {
    fn title(&self) -> &str {
        "Tower Climb"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.th = theme;
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.show_help {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.show_help = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.show_help = true;
            sfx.play(SfxKind::Select);
            return;
        }

        if !self.started {
            if matches!(key, Key::Space | Key::Enter) {
                self.started = true;
                self.ever_played = true;
                self.reset_tower();
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        let broke = !self.bet_locked && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            } else if self.state != ClimbState::Climbing {
                self.reset_tower();
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if broke {
            if matches!(key, Key::Space | Key::Enter) {
                self.refill(sfx);
            }
            return;
        }

        let doors = self.diff().doors;
        let can_cfg = !self.bet_locked || self.state != ClimbState::Climbing;

        match key {
            Key::Left => {
                self.sel_door = (self.sel_door + doors - 1) % doors;
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.sel_door = (self.sel_door + 1) % doors;
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=(doors as u8)).contains(&d) => {
                self.sel_door = (d - 1) as usize;
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                if can_cfg {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Down => {
                if can_cfg {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Action | Key::Tab => {
                if can_cfg {
                    self.diff_idx = (self.diff_idx + 1) % DIFFS.len();
                    self.reset_tower();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Space | Key::Enter => self.open_door(sfx),
            Key::Alt => self.cashout(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }
        let target_f = self.cur_floor.min(FLOORS - 1) as f32;
        self.climber_y_f += (target_f - self.climber_y_f) * (dt * 12.0).min(1.0);
        self.particles.step(dt);
        self.popups.step(dt);
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let d_cfg = self.diff();
        let broke = !self.bet_locked && self.bank < BET_STEPS[0];
        let cur_m = self.current_mult();
        let cur_pot = (self.bet as f64 * cur_m).round() as i64;

        draw_top_stats(
            canvas,
            &self.th,
            "TOWER CLIMB · БАШНЯ HD",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Сложность:", d_cfg.name.to_string(), self.th.accent),
                ("Этаж:", format!("{}/8", self.cur_floor), self.th.gold),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("КАМЕННАЯ КИБЕР-БАШНЯ: ОТКРЫВАЙ СУНДУКИ И АЛМАЗЫ, ОБХОДИ ЧЕРЕПА!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.state {
                ClimbState::Climbing if self.cur_floor == 0 => (
                    "ВЫБЕРИ ДВЕРЬ [←/→ / 1-4] · [SPACE] ОТКРЫТЬ · [Z / TAB] СЛОЖНОСТЬ · [↑/↓] СТАВКА",
                    self.th.accent,
                ),
                ClimbState::Climbing => (
                    "КЛАД НАЙДЕН! ПОДНИМАЙСЯ ВЫШЕ [SPACE] ИЛИ ЗАБИРАЙ КУШ [X]!",
                    self.th.good,
                ),
                ClimbState::CashedOut => (
                    "ВЫИГРЫШ ЗАБРАН В БАНК! ЖМИ [SPACE] ДЛЯ НОВОГО ВОСХОЖДЕНИЯ",
                    self.th.good,
                ),
                ClimbState::SummitWin => (
                    "ВЕРШИНА БАШНИ ПОКОРЕНА! ГРАНД-ДЖЕКПОТ В КАЗНЕ!",
                    self.th.gold,
                ),
                ClimbState::Trapped => (
                    "ЧЕРЕП! ЛОВУШКА СРАБОТАЛА — ЖМИ [SPACE] ДЛЯ НОВОЙ ПОПЫТКИ",
                    self.th.bad,
                ),
            }
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_hx = if self.shake_t > 0.0 {
            ((self.t * 76.0).sin() * 5.0 * (self.shake_t / 0.36)).round() as i32
        } else {
            0
        };

        // 1. MOODY NIGHT CASTLE SKY BACKDROP + FAINT STARS
        canvas.fill_rect_grad_v_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), rgb(10, 12, 24), rgb(20, 22, 36));
        for i in 0..32 {
            let sx = st.hx0() + ((i * 79 + 19) % st.hdw().max(1));
            let sy = st.hy0() + ((i * 37 + 7) % (st.hdh() * 65 / 100).max(4));
            let tw = 0.4 + 0.6 * (self.t * 2.1 + i as f32).sin().abs();
            canvas.set_hd(sx, sy, scale_rgb(rgb(186, 206, 242), tw));
        }

        // 2. COMPUTE TOWER GEOMETRY IN HD SPACE!
        let crown_h = if st.hdh() >= 64 { 6 } else { 3 };
        let avail_h = (st.hdh() - crown_h - 3).max(24);
        let floor_h = (avail_h / FLOORS as i32).max(5);
        let tower_h = floor_h * FLOORS as i32;
        let tower_hy0 = st.hy0() + crown_h + (avail_h - tower_h) / 2;

        let doors = d_cfg.doors;
        let door_gap = if st.hdw() >= 220 { 8 } else { 4 };
        let wall_pad = if st.hdw() >= 220 { 16 } else { 8 };
        let max_door_w = ((st.hdw() - 108 - wall_pad * 2 - door_gap * (doors as i32 + 1)) / doors as i32).max(16);
        let door_w = max_door_w.min(floor_h * 5 + 22).clamp(16, 62);
        let tower_hdw = door_w * doors as i32 + door_gap * (doors as i32 + 1) + wall_pad * 2;
        let tower_hx0 = st.hcx() - tower_hdw / 2 + shake_hx;

        // 3. 32-BIT SHADED MEDIEVAL / CYBER STONE TOWER WITH BEVELED BRICK TIERS!
        canvas.fill_rect_grad_v_hd(tower_hx0, tower_hy0, tower_hdw, tower_h + 2, rgb(42, 46, 62), rgb(22, 24, 34));

        // Castle battlements crown (beveled stone merlons with golden cyber inlays!)
        if crown_h >= 4 {
            let merlon_w = (tower_hdw / 9).max(8);
            let mut mx = tower_hx0;
            while mx + merlon_w <= tower_hx0 + tower_hdw + 2 {
                draw_bevel_tile_hd(
                    canvas,
                    mx,
                    tower_hy0 - 5,
                    merlon_w,
                    5,
                    rgb(64, 70, 92),
                    rgb(34, 38, 52),
                    rgb(108, 118, 146),
                    rgb(14, 16, 24),
                    Some(HD_OUTLINE),
                );
                canvas.fill_rect_hd(mx + 2, tower_hy0 - 3, (merlon_w - 4).max(2), 1, COL_GOLD_MID);
                mx += merlon_w * 2;
            }
        }

        // Beveled stone masonry bricks along left & right tower walls!
        for f in 0..FLOORS {
            let fy = tower_hy0 + ((FLOORS - 1 - f) as i32) * floor_h;
            let brick_h = (floor_h / 2).max(3);
            for row_b in 0..2 {
                let by = fy + row_b * brick_h;
                let bh = brick_h.min(fy + floor_h - by).max(2);
                let stagger = if (f + row_b as usize) % 2 == 0 { 0 } else { 2 };
                // Left wall stone block
                draw_bevel_tile_hd(
                    canvas,
                    tower_hx0 + 1,
                    by,
                    (wall_pad - 2 - stagger).max(4),
                    bh,
                    rgb(58, 64, 84),
                    rgb(32, 36, 48),
                    rgb(94, 104, 132),
                    rgb(14, 16, 24),
                    Some(HD_OUTLINE),
                );
                // Right wall stone block
                draw_bevel_tile_hd(
                    canvas,
                    tower_hx0 + tower_hdw - wall_pad + 1 + stagger,
                    by,
                    (wall_pad - 2 - stagger).max(4),
                    bh,
                    rgb(58, 64, 84),
                    rgb(32, 36, 48),
                    rgb(94, 104, 132),
                    rgb(14, 16, 24),
                    Some(HD_OUTLINE),
                );
            }
        }

        // Outer metallic gold-bronze tower frame
        canvas.stroke_rect_hd(tower_hx0, tower_hy0, tower_hdw, tower_h + 2, COL_GOLD_LO);

        // 4. GLOWING TORCH SCONCES ALONG BOTH TOWER WALLS!
        for f in (1..FLOORS).step_by(2) {
            let fy = tower_hy0 + ((FLOORS - 1 - f) as i32) * floor_h + floor_h / 2;
            self.draw_torch_hd(canvas, tower_hx0, fy, -1.0, f as f32 * 1.7);
            self.draw_torch_hd(canvas, tower_hx0 + tower_hdw, fy, 1.0, f as f32 * 2.3 + 1.0);
        }

        let reveal_all = self.state != ClimbState::Climbing;
        let icon_r = ((floor_h as f32 * 0.42).min(door_w as f32 * 0.22)).clamp(3.0, 8.0);
        let doors_hx0 = tower_hx0 + wall_pad;

        // 5. DRAW ALL 8 FLOORS, MULTIPLIER RAILS & ARCHED HD DOORS!
        for f in 0..FLOORS {
            let fy = tower_hy0 + ((FLOORS - 1 - f) as i32) * floor_h;
            let is_active = self.state == ClimbState::Climbing && f == self.cur_floor;
            let is_cleared = f < self.cur_floor;

            // Floor stone ledge trim (glows cyber-gold on active floor!)
            let ledge_c = if is_active {
                COL_GOLD_HI
            } else if is_cleared {
                COL_EMERALD_HI
            } else {
                rgb(66, 74, 96)
            };
            canvas.fill_rect_hd(tower_hx0 + wall_pad, fy + floor_h - 1, tower_hdw - wall_pad * 2, 1, ledge_c);

            // Left Multiplier Rail & Right Payout Rail
            let mid_r = ((fy + floor_h / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let m_val = d_cfg.mults[f];
            let m_txt = if m_val >= 100.0 {
                format!("Э{} ×{:.0}", f + 1, m_val)
            } else {
                format!("Э{} ×{:.2}", f + 1, m_val)
            };
            let m_col = if is_active {
                COL_GOLD_HI
            } else if is_cleared {
                self.th.good
            } else {
                self.th.muted
            };
            let left_cell_edge = (tower_hx0 / 2).max(st.x0 as i32 + 2) as usize;
            let l_x = left_cell_edge.saturating_sub(m_txt.chars().count() + 4).max(st.x0);
            if l_x + m_txt.chars().count() + 2 <= left_cell_edge {
                canvas.put_text(l_x, mid_r, &m_txt, m_col, None, is_active || is_cleared);
            }

            let pot_f = (self.bet as f64 * m_val).round() as i64;
            let p_txt = fmt_rub(pot_f);
            let right_rail_x = ((tower_hx0 + tower_hdw) / 2 + 5) as usize;
            if right_rail_x + p_txt.chars().count() < st.x0 + st.w {
                canvas.put_text(right_rail_x, mid_r, &p_txt, m_col, None, is_active);
            }

            for d in 0..doors {
                let dx = doors_hx0 + door_gap + (d as i32) * (door_w + door_gap);
                let dy = fy + 1;
                let dh = (floor_h - 2).max(4);
                let dcx = dx + door_w / 2;
                let dcy = dy + dh / 2;
                let is_sel = is_active && d == self.sel_door;
                let was_picked = self.opened_door[f] == Some(d);
                let is_trap = self.traps[f][d];
                let show_contents = was_picked || (reveal_all && f >= self.cur_floor) || is_cleared;

                if show_contents {
                    let dim = !was_picked;
                    let (top_c, bot_c, bdr) = if is_trap {
                        if was_picked {
                            (rgb(112, 28, 38), rgb(48, 14, 22), COL_RUBY_HI)
                        } else {
                            (rgb(36, 18, 26), rgb(20, 12, 18), scale_rgb(self.th.bad, 0.48))
                        }
                    } else if was_picked {
                        if f >= 5 {
                            (rgb(28, 66, 86), rgb(16, 36, 52), COL_CYAN_HI)
                        } else {
                            (rgb(74, 56, 26), rgb(38, 28, 14), COL_GOLD_HI)
                        }
                    } else {
                        (rgb(22, 34, 30), rgb(14, 22, 22), scale_rgb(self.th.good, 0.42))
                    };
                    draw_bevel_tile_hd(canvas, dx, dy, door_w, dh, top_c, bot_c, rgb(10, 12, 18), lerp_rgb(top_c, COL_SILVER_HI, 0.16), Some(bdr));

                    if dh >= 5 {
                        let ir = if dim { (icon_r * 0.80).max(3.0) } else { icon_r };
                        if is_trap {
                            canvas.radial_glow_hd(dcx, dcy, door_w / 2, dh / 2, COL_RUBY_MID, if dim { 0.16 } else { 0.50 });
                            draw_hd_icon(canvas, dcx, dcy, ir, "skull", self.t);
                        } else if f >= 5 {
                            canvas.radial_glow_hd(dcx, dcy, door_w / 2, dh / 2, COL_CYAN_HI, if dim { 0.14 } else { 0.42 });
                            draw_hd_icon(canvas, dcx, dcy, ir, "diamond", self.t);
                        } else {
                            canvas.radial_glow_hd(dcx, dcy, door_w / 2, dh / 2, COL_GOLD_HI, if dim { 0.14 } else { 0.38 });
                            draw_hd_icon(canvas, dcx, dcy, ir, "chest", self.t);
                        }
                    } else {
                        let ch = if is_trap { "✕ ЧЕРЕП" } else if f >= 5 { "◆ АЛМАЗ" } else { "★ КЛАД" };
                        canvas.put_text_centered(
                            (dx / 2).max(0) as usize,
                            (door_w / 2).max(4) as usize,
                            mid_r,
                            ch,
                            if is_trap { self.th.bad } else { COL_GOLD_HI },
                            Some(top_c),
                            !dim,
                        );
                    }
                } else {
                    // Closed 32-bit beveled medieval/cyber stone-iron archway door!
                    let (d_top, d_bot, hi_c) = if is_sel {
                        (
                            lerp_rgb(rgb(64, 58, 42), COL_GOLD_MID, 0.36),
                            lerp_rgb(rgb(32, 28, 22), COL_GOLD_LO, 0.32),
                            COL_GOLD_HI,
                        )
                    } else if is_active {
                        (rgb(54, 62, 86), rgb(26, 32, 48), rgb(112, 134, 174))
                    } else {
                        (rgb(42, 46, 60), rgb(22, 25, 34), rgb(74, 82, 104))
                    };
                    let bdr = if is_sel {
                        let pulse = 0.5 + 0.5 * (self.t * 6.5).sin();
                        lerp_rgb(self.th.accent, COL_GOLD_HI, pulse)
                    } else if is_active {
                        self.th.accent
                    } else {
                        HD_OUTLINE
                    };
                    draw_bevel_tile_hd(canvas, dx, dy, door_w, dh, d_top, d_bot, hi_c, rgb(10, 12, 18), Some(bdr));

                    // Cyber-medieval vertical door panel seams & brass handle
                    canvas.fill_rect_hd(dcx, dy + 2, 1, (dh - 4).max(1), rgb(18, 20, 28));
                    canvas.fill_rect_hd(dx + door_w - 6, dcy, 3, 1, if is_active { COL_GOLD_HI } else { COL_SILVER_MID });

                    if is_sel {
                        canvas.radial_glow_hd(dcx, dcy, door_w / 2, dh / 2, COL_GOLD_HI, 0.24);
                        canvas.stroke_rect_hd(dx - 1, dy - 1, door_w + 2, dh + 2, bdr);
                    }
                    if is_active {
                        let badge = format!("[{}]", d + 1);
                        canvas.put_text_centered(
                            (dx / 2).max(0) as usize,
                            (door_w / 2).max(3) as usize,
                            mid_r,
                            &badge,
                            if is_sel { COL_GOLD_HI } else { self.th.text },
                            None,
                            is_sel,
                        );
                    }
                }
            }
        }

        // 6. HD KNIGHT CLIMBER HERO STANDING BESIDE THE ACTIVE FLOOR!
        let climber_feet_y = tower_hy0 as f32 + ((FLOORS - 1) as f32 - self.climber_y_f + 1.0) * floor_h as f32 - 1.0;
        let climber_hx = tower_hx0 as f32 - 22.0;
        if climber_hx > (st.hx0() + 14) as f32 {
            // Carved stone ledge beneath hero
            canvas.fill_rect_grad_v_hd(climber_hx as i32 - 10, climber_feet_y as i32, 20, 2, rgb(86, 94, 118), rgb(34, 38, 52));
            let c_size = (floor_h as f32 * 0.92).clamp(9.0, 15.0);
            draw_hd_gladiator(
                canvas,
                climber_hx,
                climber_feet_y,
                c_size,
                0, // CyberKnight
                self.t * 4.5,
                true,
                false,
                COL_SILVER_HI,
                COL_CYAN_HI,
                None,
            );
        }

        if matches!(self.state, ClimbState::CashedOut | ClimbState::SummitWin) && self.last_payout > 0 {
            let win_s = format!(" ★ ВЫИГРЫШ ЗАБРАН: {} (×{:.2}) ★ ", fmt_rub(self.last_payout), cur_m);
            let wx = st.x0 + st.w.saturating_sub(win_s.chars().count() + 2) / 2;
            canvas.put_pill(wx, st.y0 + st.h - 1, &win_s, self.th.bg, self.th.good, true);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let cash_lbl = format!("ЗАБРАТЬ {}", fmt_rub(cur_pot));
        let door_keys = if doors == 4 { "←/→ / 1-4" } else { "←/→ / 1-3" };
        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.state != ClimbState::Climbing {
            vec![
                ActionBtn::primary("Space", "НОВОЕ ВОСХОЖДЕНИЕ", self.th.gold),
                ActionBtn::normal("Z / Tab", "Сложность", self.th.accent),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent2),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else if self.cur_floor > 0 {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ДВЕРЬ", self.th.accent),
                ActionBtn::primary("X", &cash_lbl, self.th.good),
                ActionBtn::normal(door_keys, "Выбор двери", self.th.accent2),
            ]
        } else {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ДВЕРЬ", self.th.gold),
                ActionBtn::normal(door_keys, "Выбор двери", self.th.accent2),
                ActionBtn::normal("Z / Tab", "Сложность", self.th.bad),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "TOWER CLIMB",
                "32-битная каменная кибер-башня: сундуки, алмазы, факелы и 3 уровня риска!",
                &[
                    ("КЛАД", COL_GOLD_MID, "Сундуки (1–5 эт.) и Алмазы (6–8 эт.) ведут выше"),
                    ("ЧЕРЕП", COL_RUBY_MID, "Ловушка сжигает ставку текущего восхождения"),
                    ("РИСК", self.th.accent, "Лёгкий (×9.6) · Средний (×22) · Хардкор (×420!)"),
                ],
                &[
                    ("← / → / 1-4", "Выбрать дверь на текущем этаже"),
                    ("Space", "Открыть дверь"),
                    ("X", "ЗАБРАТЬ накопленный приз"),
                    ("Z / Tab · ↑↓", "Сложность и размер ставки (на 1-м этаже)"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "Недостаточно средств для восхождения на башню.",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽!",
                &format!("Лучший банк: {}", fmt_rub(self.best)),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: TOWER CLIMB",
                &[
                    "• Башня из 8 этажей с факелами. Выбирай дверь [←/→ / 1-4] и открывай [Space].",
                    "• 3 уровня сложности [Z / Tab] на 1-м этаже: Лёгкий (3/4 клада), Средний (2/3), Хардкор (1/3 — до ×420!).",
                    "• Сундуки и Алмазы умножают твою ставку; Череп обрывает восхождение.",
                    "• В любой момент после 1-го этажа жми [X], чтобы безопасно ЗАБРАТЬ выигрыш!",
                    "• [↑/↓] меняет размер ставки; [R] пополняет пустой банк на 1 000 ₽.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.bank
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_tower_climb(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(TowerClimb::new(w, h))
}
