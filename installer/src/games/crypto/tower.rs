//! Tower Climb — Tall 8-floor illuminated treasure tower filling 80% of screen height,
//! 3 wide doors per floor with pixel-art treasure chests vs iron trap spikes,
//! animated climber indicator, and floor multipliers ×1.45 .. ×22.0.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, step_bet, StageRect, BET_STEPS,
    COL_CYAN_HI, COL_EMERALD_HI, COL_GOLD_HI, COL_GOLD_LO, COL_GOLD_MID, COL_RUBY_HI,
    COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const FLOORS: usize = 8;
const DOORS: usize = 3;
const FLOOR_MULTS: [f64; FLOORS] = [1.45, 2.15, 3.20, 4.75, 7.05, 10.5, 15.5, 22.0];

// 10×8 Golden Treasure Chest
const CHEST_SPRITE: &[&str] = &[
    "..GGGGGG..",
    ".GYYYYYYG.",
    "GGGGGGGGGG",
    "GOOGWWGOOG",
    "GOOGGGGOOG",
    "GDDDDDDDDG",
    ".GDDDDDDG.",
    "..GGGGGG..",
];

const CHEST_PAL: &[(char, Rgb)] = &[
    ('Y', COL_GOLD_HI),
    ('G', COL_GOLD_MID),
    ('W', rgb(252, 250, 238)),
    ('O', rgb(156, 94, 42)),
    ('D', rgb(104, 58, 28)),
];

// 10×8 Crimson Iron Spike Trap
const TRAP_SPRITE: &[&str] = &[
    ".R..RR..R.",
    ".R..RR..R.",
    "SRS.RR.SRS",
    "SRSSRRSSRS",
    "SSSSSSSSSS",
    "DDDDDDDDDD",
    "DDDDDDDDDD",
    ".DDDDDDDD.",
];

const TRAP_PAL: &[(char, Rgb)] = &[
    ('R', COL_RUBY_HI),
    ('S', COL_SILVER_HI),
    ('D', COL_SILVER_LO),
];

// 7×9 Illuminated Adventurer Climber
const CLIMBER_SPRITE: &[&str] = &[
    "..GGG..",
    ".GWWWG.",
    "..WWW..",
    ".CCCCC.",
    "CCCGCCC",
    ".CCCCC.",
    "..C.C..",
    ".CC.CC.",
    ".OO.OO.",
];

const CLIMBER_PAL: &[(char, Rgb)] = &[
    ('G', COL_GOLD_HI),
    ('W', rgb(246, 222, 194)),
    ('C', COL_CYAN_HI),
    ('O', rgb(156, 96, 48)),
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

    // For each floor 0..8: which door (0..3) is the trap
    trap_door: [usize; FLOORS],
    opened_door: [Option<usize>; FLOORS],
    cur_floor: usize, // 0..8
    sel_door: usize,  // 0..3
    climber_y_f: f32, // smoothly animates toward cur_floor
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
            trap_door: [0; FLOORS],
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

    fn reset_tower(&mut self) {
        for f in 0..FLOORS {
            self.trap_door[f] = self.rng.range_usize(0, DOORS);
            self.opened_door[f] = None;
        }
        self.cur_floor = 0;
        self.sel_door = 1;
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
            FLOOR_MULTS[(self.cur_floor - 1).min(FLOORS - 1)]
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
        let d = self.sel_door;
        self.opened_door[f] = Some(d);

        let st = StageRect::compute(self.w, self.h, 2);
        let floor_frac = 1.0 - (f as f32 + 0.5) / FLOORS as f32;
        let fx = st.cx_px() as f32 + (d as f32 - 1.0) * (st.pw as f32 * 0.16);
        let fy = st.py0 as f32 + 4.0 + floor_frac * (st.ph as f32 - 8.0);

        if d == self.trap_door[f] {
            self.state = ClimbState::Trapped;
            self.shake_t = 0.36;
            self.bet = clamp_bet(self.bet, self.bank);
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, fx, fy, 42, 54.0, COL_RUBY_HI, COL_GOLD_HI, 22.0);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (fy / 2.0).max(3.0),
                format!("ЛОВУШКА! -{}", fmt_rub(self.bet)),
                self.th.bg,
                self.th.bad,
            );
        } else {
            self.cur_floor += 1;
            let m = self.current_mult();
            let pot = (self.bet as f64 * m).round() as i64;
            sfx.play(SfxKind::Coin);
            self.particles.burst(&mut self.rng, fx, fy, 24, 38.0, COL_GOLD_HI, COL_EMERALD_HI, 16.0);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (fy / 2.0).max(3.0),
                format!("ЭТАЖ {} · ×{:.2} ({})", self.cur_floor, m, fmt_rub(pot)),
                self.th.bg,
                self.th.gold,
            );

            if self.cur_floor >= FLOORS {
                // Summit victory!
                self.bank += pot;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_payout = pot;
                self.state = ClimbState::SummitWin;
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, st.cx_px() as f32, st.py0 as f32 + 10.0, 52, 64.0, COL_GOLD_HI, COL_EMERALD_HI, 20.0);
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
        self.particles.burst(&mut self.rng, st.cx_px() as f32, st.cy_px() as f32, 34, 48.0, COL_GOLD_HI, COL_EMERALD_HI, 18.0);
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

        match key {
            Key::Left => {
                self.sel_door = (self.sel_door + DOORS - 1) % DOORS;
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.sel_door = (self.sel_door + 1) % DOORS;
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=3).contains(&d) => {
                self.sel_door = (d - 1) as usize;
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                if !self.bet_locked || self.state != ClimbState::Climbing {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Down => {
                if !self.bet_locked || self.state != ClimbState::Climbing {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    sfx.play(SfxKind::Chip);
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

        let broke = !self.bet_locked && self.bank < BET_STEPS[0];
        let cur_m = self.current_mult();
        let cur_pot = (self.bet as f64 * cur_m).round() as i64;

        draw_top_stats(
            canvas,
            &self.th,
            "TOWER CLIMB · 8 ЭТАЖЕЙ",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Этаж:", format!("{}/8", self.cur_floor), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("ПОДНИМАЙСЯ ПО 8 ЭТАЖАМ БАШНИ — 2 СУНДУКА И 1 ЛОВУШКА НА ЭТАЖЕ!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.state {
                ClimbState::Climbing if self.cur_floor == 0 => (
                    "ВЫБЕРИ ДВЕРЬ [←/→/1-3] И ОТКРОЙ [SPACE] · [↑/↓] СТАВКА",
                    self.th.accent,
                ),
                ClimbState::Climbing => (
                    "СУНДУК ОТКРЫТ! ИДИ ВЫШЕ [SPACE] ИЛИ ЗАБИРАЙ КУШ [X]!",
                    self.th.good,
                ),
                ClimbState::CashedOut => (
                    "ВЫИГРЫШ ЗАБРАН В БАНК! ЖМИ [SPACE] ДЛЯ НОВОГО ВОСХОЖДЕНИЯ",
                    self.th.good,
                ),
                ClimbState::SummitWin => (
                    "ВЕРШИНА ПОКОРЕНА! ×22.0 ГРАНД-ДЖЕКПОТ БАШНИ!",
                    self.th.gold,
                ),
                ClimbState::Trapped => (
                    "ШИПЫ! ТЫ ПОПАЛ В ЛОВУШКУ — ЖМИ [SPACE] ДЛЯ НОВОЙ ПОПЫТКИ",
                    self.th.bad,
                ),
            }
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_x = if self.shake_t > 0.0 {
            ((self.t * 76.0).sin() * 2.5 * (self.shake_t / 0.36)).round() as i32
        } else {
            0
        };

        // Compute tower dimensions filling ~82% of stage height!
        let crown_h_px = if st.ph >= 64 { 6 } else { 2 };
        let avail_ph = (st.ph - crown_h_px - 2).max(16);
        let floor_ph = (avail_ph / FLOORS as i32).max(4);
        let tower_ph = floor_ph * FLOORS as i32;
        let tower_y0 = st.py0 + crown_h_px + (avail_ph - tower_ph) / 2;

        let door_gap = if st.pw >= 120 { 4 } else { 2 };
        let door_w = (((st.pw - 34) / 3).min(floor_ph * 3 + 12)).clamp(10, 32);
        let tower_pw = door_w * 3 + door_gap * 4;
        let tower_x0 = st.cx_px() - tower_pw / 2 + shake_x;

        // Stone tower architectural body + battlements crown!
        let stone_dark = rgb(24, 26, 35);
        let stone_mid = rgb(36, 39, 52);
        canvas.fill_rect_grad_v(tower_x0 - 2, tower_y0, tower_pw + 4, tower_ph + 2, stone_mid, stone_dark);
        canvas.stroke_rect_px(tower_x0 - 2, tower_y0, tower_pw + 4, tower_ph + 2, COL_GOLD_LO);

        // Battlements crown above Floor 8
        if crown_h_px >= 4 {
            let merlon_w = (tower_pw / 9).max(3);
            let mut mx = tower_x0 - 2;
            while mx + merlon_w <= tower_x0 + tower_pw + 2 {
                canvas.fill_rect_px(mx, tower_y0 - 4, merlon_w, 4, stone_mid);
                canvas.stroke_rect_px(mx, tower_y0 - 4, merlon_w, 4, COL_GOLD_MID);
                mx += merlon_w * 2;
            }
        }

        let reveal_all = self.state != ClimbState::Climbing;
        let icon_sc = (((floor_ph - 2) as f32 / 8.5).min((door_w - 4) as f32 / 10.5)).clamp(0.45, 1.4);

        // Draw all 8 floors from bottom (0) to top (7)
        for f in 0..FLOORS {
            let fy = tower_y0 + ((FLOORS - 1 - f) as i32) * floor_ph;
            let is_active = self.state == ClimbState::Climbing && f == self.cur_floor;
            let is_cleared = f < self.cur_floor;

            // Subtle floor ledge divider
            canvas.fill_rect_px(tower_x0, fy + floor_ph - 1, tower_pw, 1, if is_active { COL_GOLD_MID } else { self.th.border });

            // Left Multiplier Rail + Right Payout Rail!
            let mid_r = ((fy + floor_ph / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let m_val = FLOOR_MULTS[f];
            let m_txt = format!("Э{} ×{:.2}", f + 1, m_val);
            let m_col = if is_active {
                self.th.gold
            } else if is_cleared {
                self.th.good
            } else {
                self.th.muted
            };
            let left_rail_x = (tower_x0 - 3 - m_txt.chars().count() as i32).max(st.x0 as i32) as usize;
            if left_rail_x + m_txt.chars().count() < (tower_x0 - 2).max(0) as usize {
                canvas.put_text(left_rail_x, mid_r, &m_txt, m_col, None, is_active || is_cleared);
            }

            let pot_f = (self.bet as f64 * m_val).round() as i64;
            let p_txt = fmt_rub(pot_f);
            let right_rail_x = (tower_x0 + tower_pw + 4) as usize;
            if right_rail_x + p_txt.chars().count() < st.x0 + st.w {
                canvas.put_text(right_rail_x, mid_r, &p_txt, m_col, None, is_active);
            }

            // 3 wide doors on this floor
            for d in 0..DOORS {
                let dx = tower_x0 + door_gap + (d as i32) * (door_w + door_gap);
                let dy = fy + 1;
                let dh = (floor_ph - 2).max(3);
                let is_sel = is_active && d == self.sel_door;
                let was_picked = self.opened_door[f] == Some(d);
                let is_trap = self.trap_door[f] == d;
                let show_contents = was_picked || (reveal_all && f >= self.cur_floor) || is_cleared;

                if show_contents {
                    let dim = !was_picked;
                    let bg = if is_trap {
                        if was_picked {
                            lerp_rgb(self.th.panel, self.th.bad, 0.45)
                        } else {
                            lerp_rgb(stone_dark, self.th.bad, 0.14)
                        }
                    } else if was_picked {
                        lerp_rgb(self.th.panel, COL_GOLD_MID, 0.28)
                    } else {
                        lerp_rgb(stone_dark, self.th.good, 0.10)
                    };
                    let bdr = if is_trap {
                        if was_picked { self.th.bad } else { scale_rgb(self.th.bad, 0.48) }
                    } else if was_picked {
                        COL_GOLD_HI
                    } else {
                        scale_rgb(self.th.good, 0.45)
                    };
                    canvas.fill_rect_px(dx, dy, door_w, dh, bg);
                    canvas.stroke_rect_px(dx, dy, door_w, dh, bdr);

                    let cx = dx + door_w / 2;
                    let cy = dy + dh / 2;
                    let flash = if dim {
                        Some(if is_trap { scale_rgb(COL_RUBY_MID, 0.52) } else { scale_rgb(COL_GOLD_LO, 0.65) })
                    } else {
                        None
                    };
                    if dh >= 5 {
                        if is_trap {
                            blit_sprite_centered(canvas, TRAP_SPRITE, TRAP_PAL, cx, cy, icon_sc, icon_sc, false, Some(OUTLINE_DARK), flash);
                        } else {
                            blit_sprite_centered(canvas, CHEST_SPRITE, CHEST_PAL, cx, cy, icon_sc, icon_sc, false, Some(OUTLINE_DARK), flash);
                        }
                    } else {
                        let ch = if is_trap { "✕ ШИПЫ" } else { "◆ КЛАД" };
                        canvas.put_text_centered(
                            dx.max(0) as usize,
                            door_w as usize,
                            mid_r,
                            ch,
                            if is_trap { self.th.bad } else { self.th.gold },
                            Some(bg),
                            !dim,
                        );
                    }
                } else {
                    // Closed illuminated or locked archway door
                    let d_top = if is_sel {
                        lerp_rgb(self.th.panel, COL_GOLD_MID, 0.30)
                    } else if is_active {
                        lerp_rgb(stone_mid, self.th.accent, 0.16)
                    } else {
                        stone_mid
                    };
                    let d_bot = if is_sel {
                        lerp_rgb(stone_dark, COL_GOLD_LO, 0.28)
                    } else {
                        stone_dark
                    };
                    canvas.fill_rect_grad_v(dx, dy, door_w, dh, d_top, d_bot);

                    // Archway trim & bronze door handle
                    let bdr = if is_sel {
                        let pulse = 0.5 + 0.5 * (self.t * 6.5).sin();
                        lerp_rgb(self.th.accent, COL_GOLD_HI, pulse)
                    } else if is_active {
                        self.th.accent
                    } else {
                        scale_rgb(self.th.border, 0.65)
                    };
                    canvas.stroke_rect_px(dx, dy, door_w, dh, bdr);
                    if is_sel {
                        canvas.stroke_rect_px(dx - 1, dy - 1, door_w + 2, dh + 2, bdr);
                    }
                    // Door handle pixel
                    canvas.fill_rect_px(dx + door_w - 4, dy + dh / 2, 2, 1, if is_active { COL_GOLD_HI } else { COL_SILVER_MID });

                    if is_active {
                        let badge = format!("[{}]", d + 1);
                        canvas.put_text_centered(
                            dx.max(0) as usize,
                            door_w as usize,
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

        // Animated Climber Indicator standing right beside the active floor!
        let climber_fy = tower_y0 as f32 + ((FLOORS - 1) as f32 - self.climber_y_f) * floor_ph as f32 + floor_ph as f32 * 0.5;
        let climber_x = (tower_x0 - 15).max(st.px0 + 4);
        let cl_bob = ((self.t * 5.0).sin() * 1.2).round() as i32;
        if climber_x > st.px0 + 2 && tower_x0 - st.px0 > 18 {
            let cl_sc = (floor_ph as f32 / 8.5).clamp(0.7, 1.6);
            blit_sprite_centered(
                canvas,
                CLIMBER_SPRITE,
                CLIMBER_PAL,
                climber_x,
                climber_fy.round() as i32 + cl_bob,
                cl_sc,
                cl_sc,
                false,
                Some(OUTLINE_DARK),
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
        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.state != ClimbState::Climbing {
            vec![
                ActionBtn::primary("Space", "НОВОЕ ВОСХОЖДЕНИЕ", self.th.gold),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent2),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else if self.cur_floor > 0 {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ДВЕРЬ", self.th.accent),
                ActionBtn::primary("X", &cash_lbl, self.th.good),
                ActionBtn::normal("←/→/1-3", "Выбор двери", self.th.accent2),
            ]
        } else {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ДВЕРЬ", self.th.gold),
                ActionBtn::normal("←/→/1-3", "Выбор двери", self.th.accent2),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "TOWER CLIMB",
                "Поднимайся по 8-этажной башне сокровищ от ×1.45 до ×22.0!",
                &[
                    ("КЛАД", COL_GOLD_MID, "2 из 3 дверей на этаже — золотой сундук"),
                    ("ШИПЫ", COL_RUBY_MID, "1 из 3 дверей — ловушка (ставка сгорает)"),
                    ("×22", self.th.good, "Забирай выигрыш [X] на любом этаже!"),
                ],
                &[
                    ("← / → / 1-3", "Выбрать дверь на текущем этаже"),
                    ("Space", "Открыть дверь"),
                    ("X", "ЗАБРАТЬ накопленный приз"),
                    ("↑ / ↓", "Размер ставки (на 1-м этаже)"),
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
                    "• Башня состоит из 8 этажей. На каждом этаже ровно 3 двери: 2 клада и 1 ловушка.",
                    "• Выбирай дверь клавишами [←/→] или [1/2/3] и жми [Space] чтобы открыть.",
                    "• Каждый пройденный этаж умножает ставку: ×1.45 → ×2.15 → … → ×22.0!",
                    "• В любой момент после 1-го этажа нажми [X], чтобы безопасно ЗАБРАТЬ приз.",
                    "• На 1-м этаже [↑/↓] меняет размер ставки. [R] пополняет пустой банк на 1 000 ₽.",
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
