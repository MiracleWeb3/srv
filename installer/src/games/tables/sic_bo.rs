//! Golden Sic Bo — Imperial crimson & gold luxury felt table, 64-bit HD crystal glass shaker dome
//! (`stroke_ellipse_hd` + curved speculars + `radial_glow_hd`) shaking 3 beveled 3D dice,
//! and Asian luxury betting grid (МАЛО 4-10, МНОГО 11-17, СУММА, ПАРЫ, ЛЮБОЙ ТРИПЛ, ТОЧНЫЙ ТРИПЛ)!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::kits::{draw_chip_stack_px, draw_die_px};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    die_glyph, draw_mini_chip_hd, draw_signature_table, fmt_rub, stage_bounds, CASINO_GREEN,
    CASINO_RED, CHIP_STEPS, GOLD_TRIM,
};
use crate::term::Key;
use std::f32::consts::PI;

/// Authentic Macau Sic Bo payout multiplier (`N:1`) for exact 3-dice total `4..=17`.
fn sum_payout_mult(sum: u8) -> i64 {
    match sum {
        4 | 17 => 50,
        5 | 16 => 18,
        6 | 15 => 14,
        7 | 14 => 12,
        8 | 13 => 8,
        _ => 6, // 9, 10, 11, 12
    }
}

pub fn create_sic_bo(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SicBoGame::new(w, h))
}

struct SicBoGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    started: bool,
    played: bool,
    show_help: bool,
    t: f32,

    bankroll: i64,
    best: i64,
    chip_idx: usize,
    cursor: usize,   // 0..6 bet card
    target_sum: u8,  // 4..=17 for СУММА
    target_face: u8, // 1..=6 for ПАРЫ (8:1) & ТОЧНЫЙ ТРИПЛ (150:1)
    bets: [i64; 6],

    dice: [u8; 3],
    disp_dice: [u8; 3],
    rolling: bool,
    roll_t: f32,
    roll_dur: f32,
    flicker_acc: f32,

    has_rolled: bool,
    win_cards: [bool; 6],
    banner: String,
    banner_col: Rgb,
    history: Vec<(u8, bool)>, // (sum, is_triple)

    particles: ParticlePool,
    popups: PopupManager,
}

impl SicBoGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3]; // Warm Sandstone / Imperial Gold default
        Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            bankroll: 1_000,
            best: 1_000,
            chip_idx: 2, // 50 ₽
            cursor: 0,
            target_sum: 10,
            target_face: 6,
            bets: [0; 6],
            dice: [2, 5, 4],
            disp_dice: [2, 5, 4],
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.76,
            flicker_acc: 0.0,
            has_rolled: false,
            win_cards: [false; 6],
            banner: "Выбери сектор [←/→ / 1-6], фишку [↑/↓] и встряхни хрустальный купол [Space]!".into(),
            banner_col: th.gold,
            history: vec![(9, false), (14, false), (12, true), (7, false), (15, false)],
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn total_bet(&self) -> i64 {
        self.bets.iter().sum()
    }

    fn chip_val(&self) -> i64 {
        CHIP_STEPS[self.chip_idx]
    }

    fn card_title(&self, idx: usize) -> String {
        match idx {
            0 => "МАЛО 4–10 (1:1)".into(),
            1 => "МНОГО 11–17 (1:1)".into(),
            2 => format!("СУММА {} ({}:1)", self.target_sum, sum_payout_mult(self.target_sum)),
            3 => format!("ПАРЫ {}{} (8:1)", die_glyph(self.target_face), die_glyph(self.target_face)),
            4 => "ЛЮБОЙ ТРИПЛ (30:1)".into(),
            _ => format!(
                "ТРИПЛ {}{}{} (150:1)",
                die_glyph(self.target_face),
                die_glyph(self.target_face),
                die_glyph(self.target_face)
            ),
        }
    }

    fn place_chip(&mut self, sfx: &mut Sfx) -> bool {
        if self.rolling || self.bankroll <= 0 {
            return false;
        }
        let stake = self.chip_val().min(self.bankroll);
        if stake <= 0 {
            return false;
        }
        self.bankroll -= stake;
        self.bets[self.cursor] += stake;
        self.banner = format!(
            "Фишка {} на «{}» · На столе: {}",
            fmt_rub(stake),
            self.card_title(self.cursor),
            fmt_rub(self.total_bet())
        );
        self.banner_col = self.theme.gold;
        sfx.play(SfxKind::Chip);
        true
    }

    fn clear_bets(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        let tot = self.total_bet();
        if tot > 0 {
            self.bankroll += tot;
            self.bets = [0; 6];
            self.banner = "Фишки возвращены в банк · Выбери новую ставку".into();
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Select);
        }
    }

    fn cycle_custom_target(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.cursor == 2 {
            self.target_sum = if self.target_sum >= 17 { 4 } else { self.target_sum + 1 };
            self.banner = format!(
                "Точная СУММА = {} · Выплата {}:1!",
                self.target_sum,
                sum_payout_mult(self.target_sum)
            );
        } else {
            self.target_face = (self.target_face % 6) + 1;
            self.banner = format!(
                "Целевая грань для ПАР (8:1) и ТРИПЛА (150:1): [{}]!",
                die_glyph(self.target_face)
            );
        }
        self.banner_col = self.theme.gold;
        sfx.play(SfxKind::Select);
    }

    fn start_roll(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.total_bet() == 0 {
            if !self.place_chip(sfx) {
                self.banner = "Банк пуст — нажми [R] для 1 000 ₽!".into();
                self.banner_col = self.theme.bad;
                sfx.play(SfxKind::Hit);
                return;
            }
        }
        for d in &mut self.dice {
            *d = self.rng.range_i32(1, 6) as u8;
        }
        self.rolling = true;
        self.roll_t = 0.0;
        self.flicker_acc = 0.0;
        self.win_cards = [false; 6];
        self.banner = format!("Хрустальный купол встряхнут! На кону {}...", fmt_rub(self.total_bet()));
        self.banner_col = self.theme.accent;
        sfx.play(SfxKind::Confirm);
    }

    fn resolve_roll(&mut self, sfx: &mut Sfx) {
        self.rolling = false;
        self.has_rolled = true;
        self.disp_dice = self.dice;
        let sum = self.dice[0] + self.dice[1] + self.dice[2];
        let is_triple = self.dice[0] == self.dice[1] && self.dice[1] == self.dice[2];
        let face_cnt = self.dice.iter().filter(|&&d| d == self.target_face).count();

        self.win_cards = [
            !is_triple && (4..=10).contains(&sum),   // [1] МАЛО 4-10
            !is_triple && (11..=17).contains(&sum),  // [2] МНОГО 11-17
            sum == self.target_sum,                  // [3] СУММА N
            face_cnt >= 2,                           // [4] ПАРЫ (8:1)
            is_triple,                               // [5] ЛЮБОЙ ТРИПЛ (30:1)
            is_triple && self.dice[0] == self.target_face, // [6] ТОЧНЫЙ ТРИПЛ (150:1)
        ];

        self.history.insert(0, (sum, is_triple));
        if self.history.len() > 14 {
            self.history.pop();
        }

        let mults: [i64; 6] = [
            2,                                      // 1:1
            2,                                      // 1:1
            sum_payout_mult(self.target_sum) + 1,   // 6:1..50:1
            9,                                      // 8:1
            31,                                     // 30:1
            151,                                    // 150:1
        ];
        let staked = self.total_bet();
        let mut payout: i64 = 0;
        for i in 0..6 {
            if self.win_cards[i] && self.bets[i] > 0 {
                payout += self.bets[i] * mults[i];
            }
        }
        self.bankroll += payout;
        if self.bankroll > self.best {
            self.best = self.bankroll;
        }
        self.bets = [0; 6];

        let kind_ru = if is_triple {
            format!("ТРИПЛ {}-{}-{}!", self.dice[0], self.dice[1], self.dice[2])
        } else if sum <= 10 {
            format!("Сумма {} (МАЛО 4-10)", sum)
        } else {
            format!("Сумма {} (МНОГО 11-17)", sum)
        };

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 3) as f32;
        if payout > staked {
            let prof = payout - staked;
            self.banner = format!(
                "{} · ПОБЕДА +{} (возврат {})!",
                kind_ru,
                fmt_rub(prof),
                fmt_rub(payout)
            );
            self.banner_col = if is_triple { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                cx,
                cy * 2.0,
                if is_triple { 58 } else { 34 },
                44.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.popups.push(
                cx,
                cy,
                format!("+{}", fmt_rub(prof)),
                self.theme.bg,
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        } else if payout > 0 {
            self.banner = format!("{} · Возврат {}", kind_ru, fmt_rub(payout));
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Coin);
        } else if self.bankroll == 0 {
            self.banner = format!("{} · Банк пуст — жми [R] для 1 000 ₽!", kind_ru);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else {
            self.banner = format!("{} · Мимо — выбери ставку или [Space] снова!", kind_ru);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill_or_reset(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        self.bets = [0; 6];
        self.bankroll = 1_000;
        self.win_cards = [false; 6];
        self.banner = "Банк пополнен: 1 000 ₽ · Императорский стол ждёт!".into();
        self.banner_col = self.theme.good;
        sfx.play(SfxKind::Coin);
    }

    /// 64-bit HD shaded crystal glass dome shaker with Fresnel rim, curved speculars,
    /// overhead lantern glow, ornate gold-brass pedestal, and Phong finial!
    fn draw_hd_crystal_dome(
        &self,
        canvas: &mut PixelCanvas,
        d_hcx: i32,
        base_y: i32,
        dome_rx_hd: i32,
        dome_ry: i32,
        is_triple: bool,
    ) {
        let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();

        // Warm imperial overhead spotlight & crystal glow aura
        let glow_col = if is_triple {
            rgb(255, 218, 102)
        } else {
            rgb(236, 176, 108)
        };
        canvas.radial_glow_hd(
            d_hcx,
            base_y - dome_ry / 2,
            (dome_rx_hd * 105) / 100,
            dome_ry,
            glow_col,
            if is_triple { 0.34 + 0.12 * pulse } else { 0.18 },
        );

        // Smooth translucent crystal hemisphere with subtle Fresnel rim tint (sqrt-free inner loop!)
        let glass_deep = rgb(34, 18, 26);
        let glass_rim = rgb(214, 216, 224);
        let glass_cyan = rgb(164, 216, 232);
        let top_y = (base_y - dome_ry).max(2);
        let inv_rx = 1.0 / dome_rx_hd.max(1) as f32;
        let inv_ry = 1.0 / dome_ry.max(1) as f32;
        for y in top_y..=base_y {
            let ny = (base_y - y) as f32 * inv_ry;
            let ny2 = ny * ny;
            let rem = 1.0 - ny2;
            if rem < 0.0 {
                continue;
            }
            let half_x = (rem.sqrt() * dome_rx_hd as f32).round() as i32;
            let x0 = (d_hcx - half_x).max(0);
            let x1 = (d_hcx + half_x).min(canvas.hdw as i32 - 1);
            for x in x0..=x1 {
                let nx = (x - d_hcx) as f32 * inv_rx;
                let r2 = nx * nx + ny2;
                if r2 > 0.88 {
                    canvas.blend_hd(x, y, glass_rim, 0.72);
                } else if r2 > 0.72 {
                    canvas.blend_hd(x, y, glass_cyan, 0.28);
                } else {
                    canvas.blend_hd(x, y, glass_deep, 0.38);
                }
            }
        }

        // Crisp curved crystal specular reflection arc on upper-left of dome
        let spec_steps = 22;
        for i in 0..spec_steps {
            let a0 = PI + 0.36 + (i as f32 / spec_steps as f32) * 0.68;
            let a1 = PI + 0.36 + ((i + 1) as f32 / spec_steps as f32) * 0.68;
            let x0 = d_hcx as f32 + a0.cos() * (dome_rx_hd as f32 * 0.78);
            let y0 = base_y as f32 + a0.sin() * (dome_ry as f32 * 0.82);
            let x1 = d_hcx as f32 + a1.cos() * (dome_rx_hd as f32 * 0.78);
            let y1 = base_y as f32 + a1.sin() * (dome_ry as f32 * 0.82);
            canvas.aa_line_hd(x0, y0, x1, y1, rgb(252, 250, 244), 0.70);
            canvas.aa_line_hd(x0 + 2.0, y0 + 1.0, x1 + 2.0, y1 + 1.0, rgb(214, 236, 248), 0.34);
        }

        // Secondary subtle right rim catchlight
        for i in 0..10 {
            let a = -0.35 - (i as f32 / 10.0) * 0.50;
            let gx = d_hcx + (a.cos() * dome_rx_hd as f32 * 0.88).round() as i32;
            let gy = base_y + (a.sin() * dome_ry as f32 * 0.88).round() as i32;
            canvas.blend_hd(gx, gy, rgb(248, 224, 152), 0.48);
        }

        // Crisp glass dome rim contour (`stroke_ellipse_hd`) + crimson velvet platter ellipse!
        canvas.fill_ellipse_hd(d_hcx, base_y, dome_rx_hd, 3, rgb(104, 24, 34));
        canvas.stroke_ellipse_hd(d_hcx, base_y, dome_rx_hd, 3, rgb(246, 214, 126));

        // Ornate stepped imperial gold & dark lacquer pedestal base
        canvas.fill_rect_grad_h_hd(
            d_hcx - dome_rx_hd - 4,
            base_y + 1,
            dome_rx_hd * 2 + 8,
            2,
            rgb(172, 126, 46),
            rgb(252, 222, 126),
        );
        canvas.fill_rect_grad_h_hd(
            d_hcx - dome_rx_hd,
            base_y + 3,
            dome_rx_hd * 2,
            2,
            rgb(64, 24, 22),
            rgb(112, 42, 34),
        );
        canvas.stroke_rect_hd(
            d_hcx - dome_rx_hd - 4,
            base_y + 1,
            dome_rx_hd * 2 + 8,
            4,
            HD_OUTLINE,
        );

        // Gleaming 3D Phong gold finial sphere crowning the crystal dome
        let apex_y = (base_y - dome_ry - 1).max(4);
        canvas.fill_sphere_hd(
            d_hcx,
            apex_y,
            2.2,
            GOLD_TRIM,
            rgb(255, 252, 220),
            rgb(154, 102, 32),
            Some(HD_OUTLINE),
        );
    }
}

impl Game for SicBoGame {
    fn title(&self) -> &str {
        "Golden Sic Bo"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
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
                self.played = true;
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        self.played = true;
        match key {
            Key::Restart => self.refill_or_reset(sfx),
            Key::Left => {
                if !self.rolling {
                    self.cursor = (self.cursor + 5) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling {
                    self.cursor = (self.cursor + 1) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.rolling {
                    self.chip_idx = (self.chip_idx + 1).min(CHIP_STEPS.len() - 1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.rolling {
                    self.chip_idx = self.chip_idx.saturating_sub(1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=6).contains(&d) => {
                if !self.rolling {
                    self.cursor = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Action => self.cycle_custom_target(sfx),
            Key::Enter => {
                self.place_chip(sfx);
            }
            Key::Alt => self.clear_bets(sfx),
            Key::Space => self.start_roll(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if self.rolling {
            self.roll_t += dt;
            self.flicker_acc += dt;
            if self.flicker_acc >= 0.05 {
                self.flicker_acc = 0.0;
                for d in &mut self.disp_dice {
                    *d = self.rng.range_i32(1, 6) as u8;
                }
            }
            if self.roll_t >= self.roll_dur {
                self.resolve_roll(sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;
        let pulse = 0.5 + 0.5 * (self.t * 4.8).sin();

        // Imperial crimson-and-gold Asian luxury felt
        draw_signature_table(
            canvas,
            th,
            rgb(68, 18, 24),
            rgb(26, 8, 12),
            GOLD_TRIM,
        );

        let sum_now: u8 = self.disp_dice.iter().sum();
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            ("НА КОНУ:", fmt_rub(self.total_bet()), th.accent2),
            ("ФИШКА:", fmt_rub(self.chip_val()), th.text),
            ("СУММА:", format!("{}", sum_now), th.gold),
        ];
        draw_top_stats(canvas, th, "GOLDEN SIC BO", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let (stage_top, stage_bot) = stage_bounds(h);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // Upper HD Crystal Dome Shaker (~50%) + Lower 2×3 Crimson-Gold Betting Grid (~50%)
        let card_h = if stage_h >= 38 {
            7
        } else if stage_h >= 28 {
            5
        } else if stage_h >= 20 {
            4
        } else {
            3
        };
        let cards_total_h = card_h * 2 + 1;
        let dome_rows = stage_h.saturating_sub(cards_total_h + 1).max(7);
        let dome_ph = (dome_rows * 2) as i32;
        let dome_cx = (tx0 + table_w / 2) as i32;
        let shake_dx = if self.rolling {
            let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
            ((p * PI * 14.0).sin() * 2.5 * (1.0 - p)).round() as i32
        } else {
            0
        };
        let d_cx = dome_cx + shake_dx;
        let d_hcx = d_cx * 2 + 1;
        let base_y = (stage_top * 2) as i32 + dome_ph - 4;

        let dome_ry = (dome_ph - 8).clamp(10, 42);
        let dome_rx_cells = ((dome_ry as f32 * 1.85).round() as i32)
            .min((table_w as i32 / 2) - 4)
            .max(20);
        let dome_rx_hd = dome_rx_cells * 2;

        let is_triple = self.has_rolled
            && !self.rolling
            && self.disp_dice[0] == self.disp_dice[1]
            && self.disp_dice[1] == self.disp_dice[2];

        // 1) Draw Crystal Dome backdrop + speculars + pedestal
        self.draw_hd_crystal_dome(canvas, d_hcx, base_y, dome_rx_hd, dome_ry, is_triple);

        // 2) THREE GLEAMING 3D BEVELED HD DICE inside the crystal dome!
        let die_size = ((dome_ry as f32 * 0.54).round() as i32)
            .min((dome_rx_cells * 2 / 4).max(8))
            .clamp(8, 19);
        let die_spacing = (die_size + (dome_rx_cells / 6).clamp(3, 10)).min((dome_rx_cells * 2) / 3);
        let die_base_cy = base_y - die_size / 2 - 2;

        for i in 0..3 {
            let offset = (i as i32 - 1) * die_spacing;
            let (px, py, hop) = if self.rolling {
                let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
                let phase = p * PI * 3.5 + i as f32 * 1.1;
                let h_off = (phase.sin().abs() * (dome_ry as f32 * 0.34) * (1.0 - p)).round() as i32;
                let sway = (phase.cos() * 4.0 * (1.0 - p)).round() as i32;
                (d_cx + offset + sway, die_base_cy - h_off, h_off)
            } else {
                (d_cx + offset, die_base_cy, 0)
            };
            if hop > 1 {
                canvas.fill_ellipse_hd(px * 2 + 1, base_y - 1, die_size, 2, rgb(18, 6, 8));
            }
            let hi = is_triple
                || (self.has_rolled && !self.rolling && self.win_cards[3] && self.disp_dice[i] == self.target_face);
            draw_die_px(canvas, px, py, die_size, self.disp_dice[i], hi, self.rolling);
        }

        // Front crystal glass rim stroke drawn gently over the lower edge of the dome
        canvas.stroke_ellipse_hd(d_hcx, base_y, dome_rx_hd, 3, rgb(252, 224, 134));

        // Big sculpted sum readout right beside the dome on medium/wide screens!
        if !self.rolling && table_w >= 100 && dome_rows >= 10 {
            let right_cx = (d_cx + dome_rx_cells + (tx0 + table_w) as i32) / 2;
            if right_cx + 12 < (tx0 + table_w) as i32 {
                let sum_txt = format!("{}", sum_now);
                let sc = if table_w >= 170 && dome_rows >= 16 { 2 } else { 1 };
                let top_c = if is_triple {
                    th.gold
                } else if sum_now <= 10 {
                    th.accent2
                } else {
                    th.accent
                };
                draw_big_centered(
                    canvas,
                    right_cx,
                    die_base_cy - (7 * sc) / 2,
                    &sum_txt,
                    sc,
                    sc,
                    top_c,
                    scale_rgb(top_c, 0.72),
                    true,
                );
                let sub = if is_triple {
                    "★ ТРИПЛ! ★"
                } else if sum_now <= 10 {
                    "МАЛО 4–10"
                } else {
                    "МНОГО 11–17"
                };
                canvas.put_text_centered(
                    (right_cx - 10).max(0) as usize,
                    20,
                    ((die_base_cy + (7 * sc) / 2 + 2) / 2) as usize,
                    sub,
                    top_c,
                    None,
                    true,
                );
            }
        }

        // Recent roll history pills on left of dome when wide
        if table_w >= 96 {
            let left_end = (d_cx - dome_rx_cells - 2).max(tx0 as i32 + 2) as usize;
            if left_end > tx0 + 12 {
                canvas.put_text(tx0 + 2, stage_top, "ИСТОРИЯ:", GOLD_TRIM, None, true);
                for (idx, &(s, tr)) in self
                    .history
                    .iter()
                    .take(dome_rows.saturating_sub(2).min(7))
                    .enumerate()
                {
                    let lbl = if tr {
                        format!("{:2} ★3×", s)
                    } else if s <= 10 {
                        format!("{:2} МАЛ", s)
                    } else {
                        format!("{:2} МНГ", s)
                    };
                    let bg = if tr {
                        GOLD_TRIM
                    } else if s <= 10 {
                        rgb(46, 86, 118)
                    } else {
                        CASINO_RED
                    };
                    let fg = if tr { th.bg } else { rgb(248, 244, 236) };
                    canvas.put_pill(tx0 + 2, stage_top + 1 + idx, &lbl, fg, bg, tr);
                }
            }
        }

        // --- LOWER 6 IMPERIAL CRIMSON & GOLD BET CARDS (2 rows × 3 cols) ---
        let cards_top = stage_top + dome_rows + 1;
        let gap_x = 2usize;
        let card_w = (table_w.saturating_sub(gap_x * 2)) / 3;
        let sub_descs = [
            "Сумма 4–10 (кроме трипла)",
            "Сумма 11–17 (кроме трипла)",
            "Точная сумма 4–17 · [Z] число",
            "2+ кости грани · [Z] грань",
            "Три любые одинаковые кости!",
            "Три кости грани · [Z] грань",
        ];
        let base_tints = [
            rgb(44, 62, 86),  // Small sapphire
            rgb(112, 30, 38), // Big imperial crimson
            rgb(96, 56, 26),  // Exact Sum amber
            rgb(88, 42, 68),  // Pairs plum-crimson
            rgb(118, 84, 24), // Any Triple gold
            rgb(128, 62, 22), // Exact Triple dragon-gold
        ];

        for i in 0..6 {
            let r = i / 3;
            let c = i % 3;
            let cx = tx0 + c * (card_w + gap_x);
            let cy = cards_top + r * (card_h + 1);
            if cy + card_h > stage_bot {
                break;
            }
            let focused = self.cursor == i;
            let won = self.has_rolled && !self.rolling && self.win_cards[i];
            let staked = self.bets[i];
            let bg = if won {
                lerp_rgb(CASINO_GREEN, th.gold, 0.30 + 0.16 * pulse)
            } else if focused {
                lerp_rgb(base_tints[i], th.gold, 0.24)
            } else {
                lerp_rgb(base_tints[i], th.panel, 0.28)
            };
            let bdr = if focused {
                th.gold
            } else if won {
                lerp_rgb(th.gold, rgb(255, 252, 224), pulse)
            } else if staked > 0 {
                GOLD_TRIM
            } else {
                scale_rgb(GOLD_TRIM, 0.55)
            };

            if focused || won {
                canvas.draw_focus_panel(cx, cy, card_w, card_h, bg, bdr);
            } else {
                canvas.draw_panel(cx, cy, card_w, card_h, bg, bdr, None, false);
            }

            if won {
                canvas.radial_glow_hd(
                    ((cx + card_w / 2) * 2) as i32,
                    ((cy + card_h / 2) * 2) as i32,
                    (card_w as i32).max(12),
                    (card_h as i32 + 2).max(4),
                    rgb(255, 218, 102),
                    0.22 + 0.14 * pulse,
                );
            }

            let title = if card_w < 26 {
                match i {
                    0 => "[1] МАЛО 4-10".into(),
                    1 => "[2] МНОГО 11-17".into(),
                    2 => format!("[3] СУММА {} ({}:1)", self.target_sum, sum_payout_mult(self.target_sum)),
                    3 => format!("[4] ПАРЫ {} (8:1)", die_glyph(self.target_face)),
                    4 => "[5] ТРИПЛ (30:1)".into(),
                    _ => format!("[6] 3×{} (150:1)", die_glyph(self.target_face)),
                }
            } else {
                format!("[{}] {}", i + 1, self.card_title(i))
            };
            let title_fg = if won {
                th.bg
            } else if focused {
                rgb(255, 250, 232)
            } else {
                th.text
            };
            canvas.put_text_centered(
                cx + 1,
                card_w.saturating_sub(2),
                cy + 1,
                &title,
                title_fg,
                Some(bg),
                true,
            );

            if card_h >= 4 {
                let info = if staked > 0 {
                    format!("Ставка: {}", fmt_rub(staked))
                } else if won {
                    "★ ВЫИГРАЛА! ★".into()
                } else {
                    sub_descs[i].into()
                };
                let info_col = if won {
                    th.bg
                } else if staked > 0 {
                    th.gold
                } else {
                    th.muted
                };
                canvas.put_text_centered(
                    cx + 1,
                    card_w.saturating_sub(2),
                    cy + card_h - 2,
                    &info,
                    info_col,
                    Some(bg),
                    staked > 0 || won,
                );
            }

            // 3D HD chip markers & stacked piles on staked cards!
            if staked > 0 {
                if card_h >= 7 && card_w >= 26 {
                    draw_chip_stack_px(
                        canvas,
                        (cx + 5) as i32,
                        ((cy + card_h - 2) * 2) as i32,
                        staked,
                        "",
                    );
                } else if card_h >= 4 && card_w >= 18 {
                    draw_mini_chip_hd(
                        canvas,
                        ((cx + card_w - 4) * 2) as i32,
                        ((cy + 1) * 2 + 1) as i32,
                        staked,
                    );
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons
        let compact = w < 100;
        if self.bankroll == 0 && self.total_bet() == 0 && !self.rolling {
            let btns = [ActionBtn::primary("R", "Новые 1 000 ₽", th.good)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.rolling {
            let btns = [ActionBtn::disabled("Space", "Трясём купол...", th.muted)];
            draw_action_buttons(canvas, th, &btns);
        } else {
            let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
            btns.push(ActionBtn::primary(
                "Space",
                if compact { "Бросить" } else { "Бросить 3 кости" },
                th.good,
            ));
            if self.bankroll > 0 {
                btns.push(ActionBtn::normal(
                    "Enter",
                    if compact { "Фишка" } else { "Поставить фишку" },
                    th.gold,
                ));
            }
            if self.total_bet() > 0 {
                btns.push(ActionBtn::normal("X", "Очистить", th.bad));
            } else {
                btns.push(ActionBtn::normal(
                    "↑/↓",
                    if compact { "Фишка" } else { "Размер фишки" },
                    th.accent2,
                ));
            }
            if !compact {
                let z_lbl = if self.cursor == 2 {
                    "Число суммы"
                } else {
                    "Грань пар/трипла"
                };
                btns.push(ActionBtn::normal("Z", z_lbl, th.accent));
            }
            draw_action_buttons(canvas, th, &btns);
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "GOLDEN SIC BO",
                "Императорский стол и 3 кости под хрустальным куполом — выплаты до 150:1!",
                &[
                    ("1:1", th.accent2, "МАЛО (4–10) и МНОГО (11–17) — классика Макао"),
                    ("6–50:1", th.accent, "Точная СУММА (4..17) и ПАРЫ (8:1) — настройка [Z]"),
                    ("150:1", th.gold, "ЛЮБОЙ ТРИПЛ (30:1) и ТОЧНЫЙ ТРИПЛ (150:1)!"),
                ],
                &[
                    ("← / → / 1-6", "Выбор сектора ставки"),
                    ("↑ / ↓", "Размер фишки (10–500 ₽)"),
                    ("Enter / Space", "Поставить фишку / Бросить 3 кости"),
                    ("X / Z", "Очистить ставки / Сменить сумму или грань"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: GOLDEN SIC BO",
                &[
                    "3 кости трясутся под хрустальным куполом (сумма от 3 до 18).",
                    "МАЛО (4–10) и МНОГО (11–17) платят 1:1 (кроме любого Трипла).",
                    "СУММА (6:1..50:1): угадай точную сумму 4..17 (выбирается кнопкой [Z]).",
                    "ПАРЫ (8:1): выпало 2+ кости выбранной грани ([Z]).",
                    "ЛЮБОЙ ТРИПЛ платит 30:1, а ТОЧНЫЙ ТРИПЛ (3× выбранной грани) — 150:1!",
                    "Ставь сразу на несколько зон [Enter] и бросай [Space]. [R] — 1 000 ₽.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.bankroll
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.played
    }
}
