//! Dice // Limbo — Sleek 32-bit HD neon probability slider with smooth gradient win/loss zones,
//! animated 3D glowing pointer needle (`fill_poly_grad_hd` + `fill_sphere_hd` + `radial_glow_hd`),
//! HUGE BigFont rolling display, Over/Under & Dice/Limbo mode toggle, HD `aa_line_hd` equity curve,
//! and [X] Auto ×25 simulator.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_die};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, Camera3D, GlyphInstance, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, emit_bottom_dock, emit_hud_banner,
    emit_hud_modal, fmt_money, fmt_rub, fmt_signed_money, fmt_signed_rub, handle_zoom_key,
    pick_big_scale, push_world_hit, step_bet, step_zoom, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID,
    COL_SILVER_HI, START_BANK,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;

const CHANCE_PRESETS: &[i32] = &[10, 25, 50, 75];

pub struct DiceLimbo {
    w: usize,
    h: usize,
    th: Theme,
    lang: Lang,
    cam_zoom: f32,
    cam_target_zoom: f32,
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
    die_spin: Vec3,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl DiceLimbo {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            th: THEMES[theme_index_by_key("arctic")],
            lang: Lang::Ru,
            cam_zoom: 1.0,
            cam_target_zoom: 1.0,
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
            die_spin: Vec3::new(0.25, 0.5, 0.15),
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.9, 0.0), 32, COL_EMERALD_HI);
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.9, 0.0), 16, COL_GOLD_HI);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (st.y0 + 5) as f32,
                format!("ПОБЕДА! {}", fmt_signed_rub(self.last_delta)),
                self.th.bg,
                self.th.good,
            );
        } else {
            sfx.play(SfxKind::Hit);
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.6, 0.0), 14, COL_RUBY_HI);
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Cell(pct, _) => {
                self.chance = pct.clamp(2, 95);
                sfx.play(SfxKind::Select);
            }
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                self.on_key(Key::Alt, sfx);
            }
            HitAction::Custom(3) => self.on_key(Key::Tab, sfx),
            HitAction::Custom(4) => self.on_key(Key::Action, sfx),
            HitAction::Custom(5) => self.on_key(Key::Left, sfx),
            HitAction::Custom(6) => self.on_key(Key::Right, sfx),
            HitAction::Custom(7) => self.on_key(Key::Down, sfx),
            HitAction::Custom(8) => self.on_key(Key::Up, sfx),
            HitAction::Custom(id) if (10..14).contains(&id) => {
                self.chance = CHANCE_PRESETS[(id - 10) as usize];
                sfx.play(SfxKind::Select);
            }
            _ => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if handle_zoom_key(&mut self.cam_target_zoom, key) {
            return;
        }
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
        step_zoom(&mut self.cam_zoom, self.cam_target_zoom, dt);
        let spin_mul = if self.rolling || self.auto_rem > 0 { 11.5 } else { 0.85 };
        self.die_spin.x += dt * spin_mul * 0.9;
        self.die_spin.y += dt * spin_mul * 1.3;
        self.die_spin.z += dt * spin_mul * 0.6;
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let lang = self.lang;
        let broke = self.bank < BET_STEPS[0] && self.auto_rem == 0;
        let mult = self.multiplier();
        let cutoff = self.cutoff();
        let pot_profit = (self.bet as f64 * mult).round() as i64 - self.bet;

        // 1. Isometric Chamber Camera & Lighting
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.36;
        cam.pitch = 0.44;
        cam.unit_px = 46.0;
        cam.target = Vec3::new(0.0, 0.9, 0.2);
        cam.zoom = self.cam_zoom;
        cam.target_zoom = self.cam_target_zoom;
        scene.camera = cam;

        scene.light_rig.key_dir = Vec3::new(-0.55, 0.72, 0.42).normalize();
        scene.light_rig.key_color = rgb(216, 232, 252);
        scene.light_rig.key_intensity = 0.88;
        scene.light_rig.ambient_color = rgb(52, 64, 92);
        scene.light_rig.ambient_intensity = 0.26;

        let result_col = if self.rolling {
            COL_GOLD_HI
        } else {
            match self.last_won {
                Some(true) => COL_EMERALD_HI,
                Some(false) => COL_RUBY_HI,
                None => COL_CYAN_HI,
            }
        };

        // Dynamic lights & shadows before meshes
        let die_pos = Vec3::new(0.0, 1.85 + (self.t * 2.6).sin() * 0.14, -0.35);
        scene.add_light(PointLight {
            pos: die_pos.add(Vec3::new(0.0, 0.7, 0.6)),
            color: result_col,
            radius: 7.5,
            intensity: 1.75 + self.needle_flash_t * 1.1,
        });
        scene.emit_world_glow(die_pos, 2.1, result_col, 0.34 + self.needle_flash_t * 0.25);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(0.0, 0.0, -0.35),
            radius: 0.95,
            height: 2.1,
        });

        let bar_x0 = -5.0f32;
        let bar_len = 10.0f32;
        let ptr_x = bar_x0 + (self.displayed_val / 100.0) as f32 * bar_len;
        let ptr_pos = Vec3::new(ptr_x, 0.58, 2.05);
        scene.add_light(PointLight {
            pos: ptr_pos.add(Vec3::new(0.0, 0.5, 0.2)),
            color: result_col,
            radius: 4.5,
            intensity: 1.45,
        });
        scene.emit_world_glow(ptr_pos, 1.35 + self.needle_flash_t * 0.7, result_col, 0.42);

        // 2. Monolith Obsidian Floor + Twin Flanking Obelisks
        World3D::floor_grid(scene, 10, 5, 0.66, rgb(54, 64, 92), MaterialRamp::Stone);
        let pillar = mesh_box(0.55, 2.9, 0.55, 3, rgb(76, 88, 122), MaterialRamp::Masonry, 0.16);
        scene.emit_mesh(&pillar, Vec3::new(-4.8, 1.45, -2.2), 0.0, 1.0, 0.72, None);
        scene.emit_mesh(&pillar, Vec3::new(4.8, 1.45, -2.2), 0.0, 1.0, 0.72, None);
        scene.emit_world_glow(Vec3::new(-4.8, 3.0, -2.2), 1.0, COL_EMERALD_HI, 0.24);
        scene.emit_world_glow(Vec3::new(4.8, 3.0, -2.2), 1.0, COL_RUBY_HI, 0.24);

        // 3. Centerpiece Spinning 3D `mesh_die` above Pedestal!
        let ped = mesh_box(1.55, 0.36, 1.55, 2, rgb(66, 78, 106), MaterialRamp::Metal, 0.18);
        scene.emit_mesh(&ped, Vec3::new(0.0, 0.18, -0.35), 0.0, 1.0, 0.74, None);
        let face = ((self.displayed_val as u32) % 6 + 1) as u8;
        let die_mesh = mesh_die(
            face,
            self.die_spin.x,
            self.die_spin.y,
            self.die_spin.z,
            rgb(238, 240, 248),
            result_col,
        );
        scene.emit_mesh(&die_mesh, die_pos, 0.0, 1.35, 0.72, None);
        push_world_hit(
            scene,
            die_pos,
            1.25,
            1.25,
            HitAction::Custom(1),
            tr(lang, "Бросить кость", "Roll Die"),
        );

        // 4. Holographic 3D Threshold Bar (`WorldCell`s emerald win zone vs crimson bust zone!)
        let cols = 40i32;
        for ci in 0..=cols {
            let pct = (ci as f64 / cols as f64) * 100.0;
            let is_win = if self.roll_under { pct < cutoff } else { pct >= cutoff };
            let bx = bar_x0 + (ci as f32 / cols as f32) * bar_len;
            let c = if is_win { COL_EMERALD_HI } else { COL_RUBY_HI };
            for rz in [-0.30f32, 0.0, 0.30] {
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(bx, 0.22, 2.05 + rz),
                    normal: Vec3::UP,
                    base_color: c,
                    ramp: MaterialRamp::Emissive,
                    emissive: if rz == 0.0 { 0.85 } else { 0.52 },
                    glyph_override: Some(if is_win { b'#' } else { b'=' }),
                    scale_mul: 0.84,
                });
            }
        }
        // Clickable regions along the 3D threshold bar (15%, 35%, 50%, 65%, 85%)
        for &pct in &[15i32, 35, 50, 65, 85] {
            let hx = bar_x0 + (pct as f32 / 100.0) * bar_len;
            push_world_hit(
                scene,
                Vec3::new(hx, 0.25, 2.05),
                0.85,
                0.45,
                HitAction::Cell(pct, 0),
                format!("{}%", pct),
            );
        }

        // Golden Cutoff Divider & Animated Pointer Crystal
        let cut_x = bar_x0 + (cutoff / 100.0) as f32 * bar_len;
        let divider = mesh_box(0.18, 0.92, 0.72, 2, COL_GOLD_HI, MaterialRamp::Emissive, 0.95);
        scene.emit_mesh(&divider, Vec3::new(cut_x, 0.56, 2.05), 0.0, 1.0, 0.70, None);
        let pointer = mesh_box(0.28, 0.96, 0.28, 2, result_col, MaterialRamp::Emissive, 0.98);
        scene.emit_mesh(&pointer, ptr_pos, self.t * 3.0, 1.0, 0.74, None);

        // 5. Elevated 3D Equity Curve Ribbon along Back Wall
        let n_eq = self.equity.len();
        if n_eq >= 2 {
            let mut lo_b = START_BANK.min(self.bank);
            let mut hi_b = START_BANK.max(self.bank);
            for &v in &self.equity {
                lo_b = lo_b.min(v);
                hi_b = hi_b.max(v);
            }
            let span_b = (hi_b - lo_b).max(200) as f64;
            let eq_col = if self.bank >= START_BANK { COL_EMERALD_HI } else { COL_RUBY_HI };
            let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
            let step = (n_eq / 32).max(1);
            for (i, &val) in self.equity.iter().enumerate().step_by(step) {
                let fx = i as f32 / (n_eq - 1) as f32;
                let fy = ((val - lo_b) as f64 / span_b).clamp(0.0, 1.0) as f32;
                let ep = Vec3::new(-4.2 + fx * 8.4, 0.8 + fy * 2.2, -2.9);
                let (sx, sy, d) = scene.camera.project(ep, scene.view_w, scene.view_h);
                scene.emit_glyph(GlyphInstance {
                    sx,
                    sy,
                    depth: d + 0.02,
                    scale: (unit * 0.28).clamp(6.0, 18.0),
                    rotation: 0.0,
                    ch: b'*',
                    color: eq_col,
                    alpha: 230,
                });
            }
        }

        self.particles3d.render(scene);

        // 6. Crisp Bilingual HUD
        CardHud::top_bar(
            scene,
            self.th,
            if self.limbo_mode {
                "LIMBO 3D // TARGET · RTP 99%"
            } else {
                "DICE & LIMBO 3D // RTP 99%"
            },
            format!(
                "{}: {}  │  {}: {}  │  {}: ×{:.2} ({}%)",
                tr(lang, "Банк", "Bank"),
                fmt_money(lang, self.bank),
                tr(lang, "Ставка", "Bet"),
                fmt_money(lang, self.bet),
                tr(lang, "Цель", "Target"),
                mult,
                self.chance,
            ),
            format!("{}: {}", tr(lang, "Рекорд", "Best"), fmt_money(lang, self.best)),
        );

        let (b_txt, b_col) = if !self.started {
            (
                tr(
                    lang,
                    "НАСТРОЙ ПОРОГ ПОБЕДЫ [←/→], БРОСАЙ 3D-КОСТЬ [SPACE] ИЛИ АВТО ×25 [X]!",
                    "DIAL YOUR THRESHOLD [←/→], ROLL THE 3D DIE [SPACE] OR AUTO ×25 [X]!",
                ),
                self.th.accent2,
            )
        } else if broke {
            (
                tr(
                    lang,
                    "БАНК ПУСТ — НАЖМИ ПОПОЛНИТЬ [R] ДЛЯ НОВЫХ 1 000 ₽!",
                    "BANKROLL EMPTY — CLICK REFILL [R] FOR FREE $1,000!",
                ),
                self.th.warn,
            )
        } else if self.auto_rem > 0 {
            (
                tr(lang, "АВТО-СЕРИЯ ×25 В ПРОЦЕССЕ…", "AUTO ×25 ROLL BATCH RUNNING…"),
                self.th.gold,
            )
        } else if let Some(w) = self.last_won {
            if w {
                (
                    tr(
                        lang,
                        "ПОПАДАНИЕ В ИЗУМРУДНУЮ ЗОНУ ПОБЕДЫ! [SPACE] БРОСОК · [TAB] DICE/LIMBO",
                        "LANDED IN THE EMERALD WIN ZONE! [SPACE] ROLL · [TAB] DICE/LIMBO",
                    ),
                    self.th.good,
                )
            } else {
                (
                    tr(
                        lang,
                        "КРАСНАЯ ЗОНА — МЕНЯЙ ЦЕЛЬ [←/→] ИЛИ БРОСАЙ СНОВА [SPACE]!",
                        "BUST ZONE — TUNE TARGET [←/→] OR ROLL AGAIN [SPACE]!",
                    ),
                    self.th.bad,
                )
            }
        } else {
            (
                tr(
                    lang,
                    "НАСТРОЙ ШАНС [←/→], РЕЖИМ [TAB], ИНВЕРТ [Z] И ЖМИ БРОСОК [SPACE]!",
                    "ADJUST TARGET [←/→], MODE [TAB], OVER/UNDER [Z] AND ROLL [SPACE]!",
                ),
                self.th.accent2,
            )
        };
        emit_hud_banner(scene, self.th, lang, b_txt, b_col);

        // Center-upper live Roll Value / Limbo Multiplier Readout
        let big_str = if self.limbo_mode {
            format!("×{:.2}", self.displayed_mult)
        } else {
            format!("{:05.2}", self.displayed_val)
        };
        let cond_str = if self.limbo_mode {
            format!("{} ≥ ×{:.2} ({}%)", tr(lang, "Цель", "Target"), mult, self.chance)
        } else if self.roll_under {
            format!("{} < {:.0}.00 · ×{:.2}", tr(lang, "Меньше", "Under"), cutoff, mult)
        } else {
            format!("{} ≥ {:.0}.00 · ×{:.2}", tr(lang, "Больше", "Over"), cutoff, mult)
        };
        scene.hud_box(HudBox {
            x: 0.34,
            y: 0.142,
            w: 0.32,
            h: 0.120,
            bg: self.th.panel,
            border: Some(result_col),
            alpha: 0.86,
            radius: 7.0,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.180,
            text: big_str,
            color: result_col,
            size: 26.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.234,
            text: format!(
                "{} · {}: {}",
                cond_str,
                tr(lang, "Профит", "Profit"),
                fmt_signed_money(lang, pot_profit)
            ),
            color: self.th.text,
            size: 11.8,
            bold: false,
            align: HudAlign::Center,
        });

        // Quick Chance Presets (upper-left) & Mode/Invert buttons (upper-right)
        for (i, &cp) in CHANCE_PRESETS.iter().enumerate() {
            scene.hud_button(
                0.018 + i as f32 * 0.068,
                0.146,
                0.062,
                0.042,
                format!("{}%", cp),
                HitAction::Custom(10 + i as u32),
                COL_CYAN_HI,
                self.chance == cp,
            );
        }
        scene.hud_button(
            0.70,
            0.146,
            0.135,
            0.042,
            if self.limbo_mode { "LIMBO [Tab]" } else { "DICE [Tab]" },
            HitAction::Custom(3),
            COL_GOLD_HI,
            self.limbo_mode,
        );
        scene.hud_button(
            0.845,
            0.146,
            0.138,
            0.042,
            if self.roll_under {
                tr(lang, "Меньше [Z]", "Under [Z]")
            } else {
                tr(lang, "Больше [Z]", "Over [Z]")
            },
            HitAction::Custom(4),
            self.th.good,
            !self.roll_under,
        );

        // Bottom clickable action dock (Roll / Auto x25 / Target- / Target+ / Bet- / Bet+)
        let dock: Vec<(String, HitAction, Rgb, bool)> = if broke {
            vec![(
                tr(lang, "Пополнить 1 000 ₽ [R]", "Refill $1,000 [R]").to_string(),
                HitAction::Key(Key::Restart),
                self.th.gold,
                true,
            )]
        } else {
            vec![
                (tr(lang, "БРОСОК [Space]", "ROLL [Space]").to_string(), HitAction::Custom(1), self.th.good, true),
                (tr(lang, "Авто ×25 [X]", "Auto ×25 [X]").to_string(), HitAction::Custom(2), self.th.gold, false),
                (tr(lang, "Цель - [←]", "Target - [←]").to_string(), HitAction::Custom(5), self.th.accent2, false),
                (tr(lang, "Цель + [→]", "Target + [→]").to_string(), HitAction::Custom(6), self.th.accent2, false),
                (tr(lang, "Ставка -", "Bet -").to_string(), HitAction::Custom(7), self.th.accent, false),
                (tr(lang, "Ставка +", "Bet +").to_string(), HitAction::Custom(8), self.th.accent, false),
            ]
        };
        emit_bottom_dock(scene, &dock);

        if !self.started {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                "DICE & LIMBO 3D",
                tr(
                    lang,
                    "Вращающаяся 3D-кость и голографический порог победы (99% RTP)!",
                    "Spinning 3D ASCII die & glowing holographic threshold bar (99% RTP)!",
                ),
                &[
                    tr(lang, "• [←/→] или клик по шкале — настрой шанс 2%–95% (до ×49.5)", "• [←/→] or click bar — tune win chance 2%–95% (up to ×49.5)"),
                    tr(lang, "• [Space] — бросок 3D-кости · [X] — авто-серия ×25", "• [Space] — roll 3D die · [X] — instant Auto ×25 batch"),
                    tr(lang, "• [Tab] — переключить Dice / Limbo · [Z] — Меньше / Больше", "• [Tab] — switch Dice / Limbo · [Z] — toggle Under / Over"),
                ],
                tr(lang, "СДЕЛАТЬ БРОСОК [Space]", "ROLL DIE [Space]"),
                HitAction::Key(Key::Space),
                COL_CYAN_HI,
            );
        } else if broke {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "БАНК ИСЧЕРПАН", "BANKROLL EMPTY"),
                tr(lang, "На счёте меньше минимальной ставки.", "Balance below minimum bet."),
                &[tr(lang, "• Бесплатное пополнение на 1 000 ₽!", "• Free $1,000 bankroll refill!")],
                tr(lang, "ПОПОЛНИТЬ [R]", "REFILL [R]"),
                HitAction::Key(Key::Restart),
                self.th.gold,
            );
        } else if self.show_help {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПРАВИЛА: DICE & LIMBO", "RULES: DICE & LIMBO"),
                tr(lang, "99% RTP · Мгновенная настройка множителя", "99% RTP · Live target multiplier tuning"),
                &[
                    tr(lang, "• [Space] — бросок, [X] — авто-серия ×25.", "• [Space] — roll, [X] — Auto ×25 batch."),
                    tr(lang, "• [←/→ / 1-4] — шанс победы, [↑/↓] — ставка.", "• [←/→ / 1-4] — win chance, [↑/↓] — stake."),
                    tr(lang, "• [Tab] — Dice/Limbo, [Z] — Меньше/Больше, [+/-] — зум.", "• [Tab] — Dice/Limbo, [Z] — Over/Under, [+/-] — zoom."),
                ],
                tr(lang, "ЗАКРЫТЬ [Esc]", "CLOSE [Esc]"),
                HitAction::Key(Key::Esc),
                self.th.accent2,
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
