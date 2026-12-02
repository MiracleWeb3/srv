//! Dice // Limbo — Sleek 32-bit HD neon probability slider with smooth gradient win/loss zones,
//! animated 3D glowing pointer needle (`fill_poly_grad_hd` + `fill_sphere_hd` + `radial_glow_hd`),
//! HUGE BigFont rolling display, Over/Under & Dice/Limbo mode toggle, HD `aa_line_hd` equity curve,
//! and [X] Auto ×25 simulator.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, fmt_rub, fmt_signed_rub, pick_big_scale,
    step_bet, StageRect, BET_STEPS, COL_CYAN_HI, COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI,
    COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, START_BANK,
};
use crate::term::Key;

const CHANCE_PRESETS: &[i32] = &[10, 25, 50, 75];

pub struct DiceLimbo {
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
    chance: i32,      // 2..=95 (%)
    roll_under: bool, // true = < chance, false = >= (100 - chance)
    limbo_mode: bool, // false = Dice (00.00..99.99), true = Limbo (×1.00..×99.00)

    displayed_val: f64,
    start_val: f64,
    target_val: f64,
    displayed_mult: f64,
    start_mult: f64,
    target_mult: f64,
    anim_t: f32,
    anim_dur: f32,
    rolling: bool,
    last_won: Option<bool>,
    last_delta: i64,
    total_rolls: u32,
    needle_flash_t: f32,

    // Auto ×25 batch simulator
    auto_rem: usize,
    auto_cd: f32,
    auto_wins: usize,
    auto_net: i64,

    equity: Vec<i64>,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl DiceLimbo {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            th: THEMES[theme_index_by_key("arctic")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 50,
            chance: 50,
            roll_under: true,
            limbo_mode: false,
            displayed_val: 50.0,
            start_val: 50.0,
            target_val: 50.0,
            displayed_mult: 1.98,
            start_mult: 1.98,
            target_mult: 1.98,
            anim_t: 0.0,
            anim_dur: 0.30,
            rolling: false,
            last_won: None,
            last_delta: 0,
            total_rolls: 0,
            needle_flash_t: 0.0,
            auto_rem: 0,
            auto_cd: 0.0,
            auto_wins: 0,
            auto_net: 0,
            equity: vec![START_BANK],
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn multiplier(&self) -> f64 {
        let raw = 99.0 / (self.chance.clamp(2, 95) as f64);
        (raw * 100.0).round() / 100.0
    }

    fn cutoff(&self) -> f64 {
        if self.roll_under {
            self.chance as f64
        } else {
            (100 - self.chance) as f64
        }
    }

    fn resolve_single_roll(&mut self, instant: bool, sfx: &mut Sfx) -> bool {
        if self.bank < BET_STEPS[0] {
            self.auto_rem = 0;
            return false;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;

        let roll = ((self.rng.next_u64() % 10000) as f64) / 100.0; // 0.00..99.99
        // Corresponding Limbo crash multiplier from same uniform draw (99% RTP!)
        let u_win = if self.roll_under {
            (roll / 100.0).max(0.01)
        } else {
            ((100.0 - roll) / 100.0).max(0.01)
        };
        let rolled_m = ((0.99 / u_win).clamp(1.00, 99.0) * 100.0).floor() / 100.0;

        let cutoff = self.cutoff();
        let won = if self.roll_under {
            roll < cutoff
        } else {
            roll >= cutoff
        };
        let payout = if won {
            (self.bet as f64 * self.multiplier()).round() as i64
        } else {
            0
        };
        self.bank += payout;
        if self.bank > self.best {
            self.best = self.bank;
        }
        let delta = payout - self.bet;

        self.start_val = self.displayed_val;
        self.target_val = roll;
        self.start_mult = 1.0;
        self.target_mult = rolled_m;
        self.last_won = Some(won);
        self.last_delta = delta;
        self.total_rolls += 1;

        self.equity.push(self.bank);
        if self.equity.len() > 88 {
            self.equity.remove(0);
        }

        if instant {
            self.displayed_val = roll;
            self.displayed_mult = rolled_m;
            self.rolling = false;
            self.needle_flash_t = 0.35;
            self.auto_net += delta;
            if won {
                self.auto_wins += 1;
            }
            sfx.play(if won { SfxKind::Coin } else { SfxKind::Select });
        } else {
            self.rolling = true;
            self.anim_t = 0.0;
            self.anim_dur = 0.30;
            sfx.play(SfxKind::Card);
        }
        true
    }

    fn finish_roll_fx(&mut self, sfx: &mut Sfx) {
        self.needle_flash_t = 0.65;
        let st = StageRect::compute(self.w, self.h, 2);
        if self.last_won == Some(true) {
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                st.cx_px() as f32,
                (st.py0 + st.ph / 3) as f32,
                28,
                44.0,
                COL_EMERALD_HI,
                COL_GOLD_HI,
                16.0,
            );
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (st.y0 + 5) as f32,
                format!("ПОБЕДА! {}", fmt_signed_rub(self.last_delta)),
                self.th.bg,
                self.th.good,
            );
        } else {
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 50;
        self.auto_rem = 0;
        self.equity.push(self.bank);
        sfx.play(SfxKind::Coin);
    }
}

impl Game for DiceLimbo {
    fn title(&self) -> &str {
        "Dice // Limbo"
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
                self.resolve_single_roll(false, sfx);
            }
            return;
        }

        let broke = self.bank < BET_STEPS[0] && self.auto_rem == 0;
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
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
            Key::Space | Key::Enter => {
                self.auto_rem = 0;
                self.resolve_single_roll(false, sfx);
            }
            Key::Alt => {
                self.auto_rem = 25;
                self.auto_cd = 0.0;
                self.auto_wins = 0;
                self.auto_net = 0;
                sfx.play(SfxKind::Boost);
            }
            Key::Left => {
                self.chance = (self.chance - 2).clamp(2, 95);
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.chance = (self.chance + 2).clamp(2, 95);
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                self.bet = step_bet(self.bet, 1, self.bank);
                sfx.play(SfxKind::Chip);
            }
            Key::Down => {
                self.bet = step_bet(self.bet, -1, self.bank);
                sfx.play(SfxKind::Chip);
            }
            Key::Action => {
                self.roll_under = !self.roll_under;
                sfx.play(SfxKind::Select);
            }
            Key::Tab => {
                self.limbo_mode = !self.limbo_mode;
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=4).contains(&d) => {
                self.chance = CHANCE_PRESETS[(d - 1) as usize];
                sfx.play(SfxKind::Select);
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        if self.needle_flash_t > 0.0 {
            self.needle_flash_t = (self.needle_flash_t - dt * 1.8).max(0.0);
        }

        if self.rolling {
            self.anim_t += dt;
            let p = (self.anim_t / self.anim_dur).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - p) * (1.0 - p) * (1.0 - p);
            self.displayed_val = self.start_val + (self.target_val - self.start_val) * ease as f64;
            self.displayed_mult = self.start_mult + (self.target_mult - self.start_mult) * ease as f64;
            if p >= 1.0 {
                self.displayed_val = self.target_val;
                self.displayed_mult = self.target_mult;
                self.rolling = false;
                self.finish_roll_fx(sfx);
            }
        }

        if self.started && self.auto_rem > 0 {
            self.auto_cd -= dt;
            if self.auto_cd <= 0.0 {
                if self.resolve_single_roll(true, sfx) {
                    self.auto_rem -= 1;
                    self.auto_cd = 0.032;
                    if self.auto_rem == 0 {
                        let st = StageRect::compute(self.w, self.h, 2);
                        self.popups.push(
                            (st.x0 + st.w / 2) as f32,
                            (st.y0 + 5) as f32,
                            format!(
                                "АВТО ×25: {}/25 побед ({})",
                                self.auto_wins,
                                fmt_signed_rub(self.auto_net)
                            ),
                            self.th.bg,
                            if self.auto_net >= 0 { self.th.good } else { self.th.bad },
                        );
                    }
                } else {
                    self.auto_rem = 0;
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.bank < BET_STEPS[0] && self.auto_rem == 0;
        let mult = self.multiplier();
        let cutoff = self.cutoff();
        let pot_profit = (self.bet as f64 * mult).round() as i64 - self.bet;

        draw_top_stats(
            canvas,
            &self.th,
            if self.limbo_mode {
                "LIMBO // TARGET · RTP 99%"
            } else {
                "DICE // LIMBO · RTP 99%"
            },
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Цель:", format!("×{:.2} ({}%)", mult, self.chance), self.th.good),
                ("Рекорд:", fmt_rub(self.best), self.th.gold),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("НАСТРОЙ НЕОНОВЫЙ СЛАЙДЕР [←/→], БРОСАЙ [SPACE] ИЛИ АВТО ×25 [X]!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if self.auto_rem > 0 {
            ("АВТО-СЕРИЯ ×25 В ПРОЦЕССЕ — СЛЕДИ ЗА КРИВОЙ КАПИТАЛА!", self.th.gold)
        } else if let Some(w) = self.last_won {
            if w {
                ("ПОПАДАНИЕ В НЕОНОВУЮ ЗОНУ ПОБЕДЫ! [SPACE] БРОСОК · [TAB] DICE/LIMBO", self.th.good)
            } else {
                ("МИМО ЗОНЫ ПОБЕДЫ — МЕНЯЙ ШАНС [←/→], ИНВЕРТ [Z] ИЛИ БРОСАЙ СНОВА!", self.th.bad)
            }
        } else {
            ("НАСТРОЙ ШАНС [←/→], СТАВКУ [↑/↓], РЕЖИМ [TAB] И ЖМИ [SPACE]!", self.th.accent2)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);

        // Sleek studio obsidian backdrop with ambient result halo
        canvas.fill_rect_grad_v_hd(
            st.hx0(),
            st.hy0(),
            st.hdw(),
            st.hdh(),
            rgb(11, 15, 24),
            rgb(17, 22, 34),
        );
        let halo_col = if self.rolling {
            COL_GOLD_MID
        } else {
            match self.last_won {
                Some(true) => COL_EMERALD_MID,
                Some(false) => COL_RUBY_MID,
                None => rgb(52, 92, 148),
            }
        };
        canvas.radial_glow_hd(st.hcx(), st.hy0() + st.hdh() / 4, st.hdw() / 3, st.hdh() / 3, halo_col, 0.22);
        canvas.stroke_rect_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), self.th.border);

        // 1. UPPER SECTION: HUGE BigFont Rolling Result (Dice value or Limbo Multiplier!) + Side Cards
        let big_str = if self.limbo_mode {
            format!("×{:.2}", self.displayed_mult)
        } else {
            format!("{:05.2}", self.displayed_val)
        };
        let (sx, sy) = pick_big_scale(st.pw / 2, st.ph / 3, &big_str, 3, 3);
        let (tc, bc) = if self.rolling {
            (COL_GOLD_HI, self.th.accent)
        } else {
            match self.last_won {
                Some(true) => (COL_EMERALD_HI, self.th.good),
                Some(false) => (COL_RUBY_HI, self.th.bad),
                None => (self.th.text, self.th.accent2),
            }
        };
        let big_y = st.py0 + 4;
        draw_big_centered(canvas, st.cx_px(), big_y, &big_str, sx, sy, tc, bc, true);

        if st.w >= 76 {
            let side_w = ((st.w - 36) / 2).clamp(18, 36);
            let card_h = if st.h >= 24 { 5 } else { 3 };
            let card_y = st.y0 + 2;
            let lx = st.x0 + 3;
            let rx = (st.x0 + st.w).saturating_sub(side_w + 3);

            canvas.draw_panel(
                lx,
                card_y,
                side_w,
                card_h,
                self.th.panel,
                self.th.border,
                Some((if self.limbo_mode { "LIMBO ЦЕЛЬ" } else { "DICE УСЛОВИЕ" }, self.th.accent2)),
                false,
            );
            let cond = if self.limbo_mode {
                format!("ЦЕЛЬ ≥ ×{:.2}", mult)
            } else if self.roll_under {
                format!("МЕНЬШЕ < {:.0}.00", cutoff)
            } else {
                format!("БОЛЬШЕ ≥ {:.0}.00", cutoff)
            };
            canvas.put_text_centered(lx + 1, side_w - 2, card_y + 1, &cond, self.th.good, Some(self.th.panel), true);
            if card_h >= 5 {
                canvas.put_text_centered(
                    lx + 1,
                    side_w - 2,
                    card_y + 3,
                    &format!("Шанс {}% · [Z] Инверт · [Tab]", self.chance),
                    self.th.muted,
                    Some(self.th.panel),
                    false,
                );
            }

            canvas.draw_panel(rx, card_y, side_w, card_h, self.th.panel, self.th.border, Some(("ВЫПЛАТА", self.th.gold)), false);
            canvas.put_text_centered(
                rx + 1,
                side_w - 2,
                card_y + 1,
                &format!("×{:.2} (+{})", mult, fmt_rub(pot_profit)),
                COL_GOLD_HI,
                Some(self.th.panel),
                true,
            );
            if card_h >= 5 {
                canvas.put_text_centered(
                    rx + 1,
                    side_w - 2,
                    card_y + 3,
                    &format!("Бросков: {} · [1-4] Пресет", self.total_rolls),
                    self.th.muted,
                    Some(self.th.panel),
                    false,
                );
            }
        }

        // 2. MIDDLE SECTION: SLEEK 32-BIT NEON PROBABILITY SLIDER BAR + 3D GLOWING NEEDLE!
        let bar_hdw = ((st.hdw() as f32) * 0.84).round().max(64.0) as i32;
        let bar_hx0 = st.hcx() - bar_hdw / 2;
        let bar_h = if st.hdh() >= 72 {
            10
        } else if st.hdh() >= 44 {
            7
        } else {
            5
        };
        let lo_by = st.hy0() + 8;
        let hi_by = (st.hy0() + (st.hdh() * 55 / 100)).max(lo_by);
        let bar_hy = (big_y + 7 * sy + 7).clamp(lo_by, hi_by);

        // Brushed 3D metallic slider chassis bezel
        draw_bevel_tile_hd(
            canvas,
            bar_hx0 - 5,
            bar_hy - 3,
            bar_hdw + 10,
            bar_h + 6,
            rgb(44, 52, 72),
            rgb(20, 24, 36),
            rgb(96, 110, 138),
            rgb(8, 10, 16),
            Some(HD_OUTLINE),
        );

        let cut_hx = bar_hx0 + ((cutoff / 100.0) * bar_hdw as f64).round() as i32;
        let win_l = rgb(36, 162, 108);
        let win_r = rgb(118, 246, 206);
        let lose_l = rgb(148, 36, 52);
        let lose_r = rgb(62, 20, 32);

        if self.roll_under {
            let w1 = (cut_hx - bar_hx0).max(1);
            let w2 = (bar_hx0 + bar_hdw - cut_hx).max(1);
            canvas.fill_rect_grad_h_hd(bar_hx0, bar_hy, w1, bar_h, win_l, win_r);
            canvas.fill_rect_grad_h_hd(cut_hx, bar_hy, w2, bar_h, lose_l, lose_r);
        } else {
            let w1 = (cut_hx - bar_hx0).max(1);
            let w2 = (bar_hx0 + bar_hdw - cut_hx).max(1);
            canvas.fill_rect_grad_h_hd(bar_hx0, bar_hy, w1, bar_h, lose_r, lose_l);
            canvas.fill_rect_grad_h_hd(cut_hx, bar_hy, w2, bar_h, win_r, win_l);
        }
        // Glossy top glass specular reflection strip across slider!
        canvas.fill_rect_alpha_hd(bar_hx0, bar_hy, bar_hdw, (bar_h / 3).max(1), rgb(255, 255, 255), 0.24);
        canvas.fill_rect_alpha_hd(bar_hx0, bar_hy + bar_h - 1, bar_hdw, 1, rgb(8, 10, 16), 0.45);

        // Glowing golden cutoff divider seam
        canvas.radial_glow_hd(cut_hx, bar_hy + bar_h / 2, 10, bar_h, COL_GOLD_HI, 0.32);
        canvas.fill_rect_hd(cut_hx - 1, bar_hy - 2, 3, bar_h + 4, COL_GOLD_HI);
        canvas.stroke_rect_hd(cut_hx - 2, bar_hy - 2, 5, bar_h + 4, HD_OUTLINE);

        // Graduated ruler notches along lower chassis
        for tick_10 in 0..=10 {
            let tx = bar_hx0 + (bar_hdw * tick_10) / 10;
            let maj = tick_10 % 5 == 0;
            canvas.fill_rect_hd(tx, bar_hy + bar_h + 1, 1, if maj { 2 } else { 1 }, if maj { COL_SILVER_HI } else { rgb(86, 98, 122) });
        }

        // ANIMATED 3D GLOWING POINTER NEEDLE!
        let ind_hx = bar_hx0 + ((self.displayed_val / 100.0) * (bar_hdw - 1) as f64).round() as i32;
        let ind_col = if self.rolling {
            COL_GOLD_HI
        } else if self.last_won == Some(true) {
            COL_EMERALD_HI
        } else if self.last_won == Some(false) {
            COL_RUBY_HI
        } else {
            COL_CYAN_HI
        };

        // Needle motion glow trail while rolling
        if self.rolling {
            let start_hx = bar_hx0 + ((self.start_val / 100.0) * (bar_hdw - 1) as f64).round() as i32;
            let trail_x = ind_hx + ((start_hx - ind_hx) as f32 * 0.22) as i32;
            canvas.aa_line_hd(trail_x as f32, (bar_hy + bar_h / 2) as f32, ind_hx as f32, (bar_hy + bar_h / 2) as f32, COL_GOLD_HI, 0.65);
        }

        // Volumetric needle glow bloom
        canvas.radial_glow_hd(
            ind_hx,
            bar_hy + bar_h / 2,
            18 + (self.needle_flash_t * 14.0) as i32,
            bar_h + 6,
            ind_col,
            0.40 + self.needle_flash_t * 0.45,
        );
        // Sculpted downward pointer triangle above slider
        let ptr = [
            (ind_hx as f32 - 6.0, (bar_hy - 6) as f32),
            (ind_hx as f32 + 6.0, (bar_hy - 6) as f32),
            (ind_hx as f32, (bar_hy - 1) as f32),
        ];
        canvas.fill_poly_grad_hd(&ptr, rgb(255, 255, 250), ind_col, Some(HD_OUTLINE));
        // Glowing vertical crystal needle blade crossing the bar
        canvas.fill_rect_hd(ind_hx - 2, bar_hy - 1, 5, bar_h + 2, HD_OUTLINE);
        canvas.fill_rect_grad_v_hd(ind_hx - 1, bar_hy - 1, 3, bar_h + 2, rgb(255, 255, 255), ind_col);
        // Gleaming 3D Phong jewel pivot orb at center of needle!
        canvas.fill_sphere_hd(ind_hx, bar_hy + bar_h / 2, 2.2, ind_col, rgb(255, 255, 255), COL_GOLD_HI, Some(HD_OUTLINE));

        // Ruler numeric labels 0, 25, 50, 75, 100
        let tick_r = ((bar_hy + bar_h + 4) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 2).max(st.y0) as i32) as usize;
        for tick in [0, 25, 50, 75, 100] {
            let tx_cell = (bar_hx0 + (bar_hdw * tick / 100)) / 2;
            let s = format!("{}", tick);
            let col = (tx_cell - s.len() as i32 / 2).clamp(st.x0 as i32 + 1, (st.x0 + st.w - s.len() - 1) as i32) as usize;
            canvas.put_text(col, tick_r, &s, self.th.muted, None, false);
        }

        // 3. LOWER SECTION: HD ANTI-ALIASED BANKROLL EQUITY CURVE (`aa_line_hd`)!
        let eq_hy0 = (bar_hy + bar_h + 8).min(st.hy0() + st.hdh() - 6);
        let eq_hdh = (st.hy0() + st.hdh() - 3 - eq_hy0).max(0);
        if eq_hdh >= 6 {
            let eq_bg = rgb(9, 13, 21);
            canvas.fill_rect_grad_v_hd(bar_hx0, eq_hy0, bar_hdw, eq_hdh, rgb(12, 16, 26), eq_bg);
            canvas.stroke_rect_hd(bar_hx0, eq_hy0, bar_hdw, eq_hdh, scale_rgb(self.th.border, 0.7));

            let mut lo_b = START_BANK.min(self.bank);
            let mut hi_b = START_BANK.max(self.bank);
            for &v in &self.equity {
                lo_b = lo_b.min(v);
                hi_b = hi_b.max(v);
            }
            let span_b = (hi_b - lo_b).max(200) as f64;
            let lo_f = lo_b as f64 - span_b * 0.1;
            let hi_f = hi_b as f64 + span_b * 0.1;
            let rng_f = (hi_f - lo_f).max(1.0);

            let val_y = |v: i64| -> f32 {
                let f = ((v as f64 - lo_f) / rng_f).clamp(0.0, 1.0) as f32;
                (eq_hy0 + eq_hdh - 2) as f32 - f * (eq_hdh - 4) as f32
            };

            let base_y = val_y(START_BANK).round() as i32;
            for gx in (bar_hx0 + 4..bar_hx0 + bar_hdw - 4).step_by(6) {
                canvas.fill_rect_hd(gx, base_y, 3, 1, scale_rgb(self.th.border, 0.7));
            }

            let n = self.equity.len();
            if n >= 2 {
                let line_col = if self.bank >= START_BANK { COL_EMERALD_HI } else { COL_RUBY_HI };
                let mut prev = ((bar_hx0 + 4) as f32, val_y(self.equity[0]));
                for (i, &val) in self.equity.iter().enumerate().skip(1) {
                    let nx = (bar_hx0 + 4) as f32 + (i as f32 / (n - 1) as f32) * (bar_hdw - 8) as f32;
                    let ny = val_y(val);
                    let x_lo = (prev.0.round() as i32).min(nx.round() as i32);
                    let x_hi = (prev.0.round() as i32).max(nx.round() as i32);
                    let y_lo = (ny.round() as i32).min(base_y);
                    let y_hi = (ny.round() as i32).max(base_y);
                    canvas.fill_rect_alpha_hd(x_lo, y_lo, (x_hi - x_lo).max(1), (y_hi - y_lo).max(1), line_col, 0.16);
                    prev = (nx, ny);
                }
                prev = ((bar_hx0 + 4) as f32, val_y(self.equity[0]));
                for (i, &val) in self.equity.iter().enumerate().skip(1) {
                    let nx = (bar_hx0 + 4) as f32 + (i as f32 / (n - 1) as f32) * (bar_hdw - 8) as f32;
                    let ny = val_y(val);
                    canvas.aa_line_hd(prev.0, prev.1, nx, ny, line_col, 0.95);
                    canvas.aa_line_hd(prev.0, prev.1 + 0.7, nx, ny + 0.7, line_col, 0.55);
                    prev = (nx, ny);
                }
                canvas.radial_glow_hd(prev.0 as i32, prev.1 as i32, 10, 5, COL_GOLD_HI, 0.45);
                canvas.fill_sphere_hd(prev.0 as i32, prev.1 as i32, 1.8, COL_GOLD_HI, rgb(255, 255, 255), line_col, Some(HD_OUTLINE));
            }

            let eq_lbl_r = ((eq_hy0 + 1) / 2).max(0) as usize;
            let eq_lbl = format!(" График капитала · Пик: {} ", fmt_rub(self.best));
            canvas.put_text(
                (bar_hx0 / 2 + 1).max(0) as usize,
                eq_lbl_r,
                &eq_lbl,
                self.th.muted,
                Some(eq_bg),
                false,
            );
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            vec![
                ActionBtn::primary("Space", "БРОСОК", self.th.good),
                ActionBtn::primary("X", "АВТО ×25", self.th.gold),
                ActionBtn::normal("←/→", "Шанс / Цель", self.th.accent2),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent),
                ActionBtn::normal("Z / Tab", "Инверт / Limbo", self.th.muted),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "DICE // LIMBO",
                "Неоновый 32-битный слайдер шанса 2%–95% и режим Limbo с 99% возврата!",
                &[
                    ("ЗЕЛ.", self.th.good, "Неоновая зона победы — двигай клавишами [←/→]"),
                    ("×25", self.th.gold, "Кнопка [X] — мгновенная авто-серия 25 ставок"),
                    ("LIMBO", COL_CYAN_HI, "[Tab] переключает Dice (00..99) и Limbo (×1..×99)"),
                ],
                &[
                    ("Space", "Сделать бросок"),
                    ("X", "Авто-серия ×25 ставок"),
                    ("← / → / 1-4", "Изменить шанс / целевой множитель"),
                    ("↑ / ↓ / Z / Tab", "Ставка, Меньше/Больше и режим Dice/Limbo"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На счету меньше минимальной ставки (10 ₽).",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽!",
                &format!("Лучший банк: {} · Всего бросков: {}", fmt_rub(self.best), self.total_rolls),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: DICE // LIMBO",
                &[
                    "• Выбери шанс победы 2%–95% клавишами [←/→] или пресетами [1-4].",
                    "• Чем меньше шанс, тем выше множитель (до ×49.5 при 2% шанса, RTP 99%).",
                    "• [Space] — один анимированный бросок со светящейся 3D-стрелкой.",
                    "• [X] — мгновенная серия АВТО ×25 для проверки стратегии на HD-графике.",
                    "• [Z] — Меньше/Больше, [Tab] — режим Dice/Limbo, [↑/↓] — ставка.",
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

pub fn create_dice_limbo(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DiceLimbo::new(w, h))
}
