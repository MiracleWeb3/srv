//! Golden Sic Bo — Imperial crimson & gold luxury felt table, 64-bit HD crystal glass shaker dome
//! (`stroke_ellipse_hd` + curved speculars + `radial_glow_hd`) shaking 3 beveled 3D dice,
//! and Asian luxury betting grid (МАЛО 4-10, МНОГО 11-17, СУММА, ПАРЫ, ЛЮБОЙ ТРИПЛ, ТОЧНЫЙ ТРИПЛ)!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::kits::{draw_chip_stack_px, draw_die_px};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_chip_stack, mesh_die, mesh_sphere};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText, MeshPoint};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    chip_color, die_glyph, draw_mini_chip_hd, draw_signature_table, fmt_cur, fmt_rub, hud_banner,
    hud_help_overlay, hud_start_overlay, stage_bounds, ZoomCtrl, CASINO_GREEN, CASINO_RED,
    CHIP_STEPS, GOLD_TRIM,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;
use std::f32::consts::{PI, TAU};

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
    lang: Lang,
    zoom: ZoomCtrl,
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
    banner_en: String,
    banner_col: Rgb,
    history: Vec<(u8, bool)>, // (sum, is_triple)

    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl SicBoGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3]; // Warm Sandstone / Imperial Gold default
        Self {
            w,
            h,
            theme: th,
            lang: Lang::Ru,
            zoom: ZoomCtrl::new(1.0),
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
            banner_en: "Click or select bets [1-6], choose chip size, and shake the lantern dome [Space]!".into(),
            banner_col: th.gold,
            history: vec![(9, false), (14, false), (12, true), (7, false), (15, false)],
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        }
    }

    fn set_banner(&mut self, ru: impl Into<String>, en: impl Into<String>, col: Rgb) {
        self.banner = ru.into();
        self.banner_en = en.into();
        self.banner_col = col;
    }

    fn banner_text(&self) -> &str {
        match self.lang {
            Lang::Ru => &self.banner,
            Lang::En => &self.banner_en,
        }
    }

    fn total_bet(&self) -> i64 {
        self.bets.iter().sum()
    }

    fn chip_val(&self) -> i64 {
        CHIP_STEPS[self.chip_idx]
    }

    fn card_title_lang(&self, idx: usize, lang: Lang) -> String {
        match (idx, lang) {
            (0, Lang::Ru) => "МАЛО 4–10 (1:1)".into(),
            (0, Lang::En) => "SMALL 4–10 (1:1)".into(),
            (1, Lang::Ru) => "МНОГО 11–17 (1:1)".into(),
            (1, Lang::En) => "BIG 11–17 (1:1)".into(),
            (2, Lang::Ru) => format!("СУММА {} ({}:1)", self.target_sum, sum_payout_mult(self.target_sum)),
            (2, Lang::En) => format!("SUM {} ({}:1)", self.target_sum, sum_payout_mult(self.target_sum)),
            (3, Lang::Ru) => format!("ПАРЫ {}{} (8:1)", die_glyph(self.target_face), die_glyph(self.target_face)),
            (3, Lang::En) => format!("PAIR {}{} (8:1)", die_glyph(self.target_face), die_glyph(self.target_face)),
            (4, Lang::Ru) => "ЛЮБОЙ ТРИПЛ (30:1)".into(),
            (4, Lang::En) => "ANY TRIPLE (30:1)".into(),
            (_, Lang::Ru) => format!(
                "ТРИПЛ {}{}{} (150:1)",
                die_glyph(self.target_face),
                die_glyph(self.target_face),
                die_glyph(self.target_face)
            ),
            (_, Lang::En) => format!(
                "TRIPLE {}{}{} (150:1)",
                die_glyph(self.target_face),
                die_glyph(self.target_face),
                die_glyph(self.target_face)
            ),
        }
    }

    fn card_title(&self, idx: usize) -> String {
        self.card_title_lang(idx, Lang::Ru)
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
        let tot = self.total_bet();
        self.set_banner(
            format!("Фишка {} на «{}» · На столе: {}", fmt_rub(stake), self.card_title_lang(self.cursor, Lang::Ru), fmt_rub(tot)),
            format!("Chip {} on {} · Total bet: {}", fmt_cur(Lang::En, stake), self.card_title_lang(self.cursor, Lang::En), fmt_cur(Lang::En, tot)),
            self.theme.gold,
        );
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
            self.set_banner(
                "Фишки возвращены в банк · Выбери новую ставку",
                "Chips returned to bankroll · Pick your next bet",
                self.theme.accent2,
            );
            sfx.play(SfxKind::Select);
        }
    }

    fn cycle_custom_target(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.cursor == 2 {
            self.target_sum = if self.target_sum >= 17 { 4 } else { self.target_sum + 1 };
            let m = sum_payout_mult(self.target_sum);
            self.set_banner(
                format!("Точная СУММА = {} · Выплата {}:1!", self.target_sum, m),
                format!("Exact SUM target = {} · Pays {}:1!", self.target_sum, m),
                self.theme.gold,
            );
        } else {
            self.target_face = (self.target_face % 6) + 1;
            let g = die_glyph(self.target_face);
            self.set_banner(
                format!("Целевая грань для ПАР (8:1) и ТРИПЛА (150:1): [{}]!", g),
                format!("Target die face for PAIR (8:1) & TRIPLE (150:1): [{}]!", g),
                self.theme.gold,
            );
        }
        sfx.play(SfxKind::Select);
    }

    fn start_roll(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.total_bet() == 0 {
            if !self.place_chip(sfx) {
                self.set_banner(
                    "Банк пуст — нажми [R] для 1 000 ₽!",
                    "Out of chips — press [R] for $1 000!",
                    self.theme.bad,
                );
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
        let tot = self.total_bet();
        self.set_banner(
            format!("Хрустальный купол встряхнут! На кону {}...", fmt_rub(tot)),
            format!("Lantern dome shaking! {} on the felt...", fmt_cur(Lang::En, tot)),
            self.theme.accent,
        );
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

        let (kind_ru, kind_en) = if is_triple {
            (
                format!("ТРИПЛ {}-{}-{}!", self.dice[0], self.dice[1], self.dice[2]),
                format!("TRIPLE {}-{}-{}!", self.dice[0], self.dice[1], self.dice[2]),
            )
        } else if sum <= 10 {
            (format!("Сумма {} (МАЛО 4-10)", sum), format!("Total {} (SMALL 4-10)", sum))
        } else {
            (format!("Сумма {} (МНОГО 11-17)", sum), format!("Total {} (BIG 11-17)", sum))
        };

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 3) as f32;
        if payout > staked {
            let prof = payout - staked;
            self.set_banner(
                format!("{} · ПОБЕДА +{} (возврат {})!", kind_ru, fmt_rub(prof), fmt_rub(payout)),
                format!("{} · WIN +{} (payout {})!", kind_en, fmt_cur(Lang::En, prof), fmt_cur(Lang::En, payout)),
                if is_triple { self.theme.gold } else { self.theme.good },
            );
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
            self.particles3d.spawn_sparks(
                &mut self.rng,
                Vec3::new(0.0, 1.35, -0.35),
                if is_triple { 42 } else { 28 },
                self.theme.gold,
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
            self.set_banner(
                format!("{} · Возврат {}", kind_ru, fmt_rub(payout)),
                format!("{} · Returned {}", kind_en, fmt_cur(Lang::En, payout)),
                self.theme.accent2,
            );
            sfx.play(SfxKind::Coin);
        } else if self.bankroll == 0 {
            self.set_banner(
                format!("{} · Банк пуст — жми [R] для 1 000 ₽!", kind_ru),
                format!("{} · Out of chips — press [R] for $1 000!", kind_en),
                self.theme.bad,
            );
            sfx.play(SfxKind::Hit);
        } else {
            self.set_banner(
                format!("{} · Мимо — выбери ставку или [Space] снова!", kind_ru),
                format!("{} · Missed — place bets or press [Space] again!", kind_en),
                self.theme.bad,
            );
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
        self.set_banner(
            "Банк пополнен: 1 000 ₽ · Императорский стол ждёт!",
            "Bankroll refilled: $1 000 · Imperial table awaits!",
            self.theme.good,
        );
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(id) => {
                if self.show_help {
                    return;
                }
                if !self.started {
                    self.started = true;
                    self.played = true;
                }
                self.played = true;
                match id {
                    10..=15 => {
                        if !self.rolling {
                            self.cursor = (id - 10) as usize;
                            self.place_chip(sfx);
                        }
                    }
                    20 => self.on_key(Key::Down, sfx),
                    21 => self.on_key(Key::Up, sfx),
                    _ => {}
                }
            }
            HitAction::Cell(_, _) => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        match key {
            Key::ZoomIn => {
                self.zoom.zoom_in();
                return;
            }
            Key::ZoomOut => {
                self.zoom.zoom_out();
                return;
            }
            _ => {}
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
        self.zoom.step(dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let pulse = 0.5 + 0.5 * (self.t * 4.8).sin();

        // Ornate imperial crimson & gold 3D Sic Bo table
        Table3D::setup(
            scene,
            th,
            rgb(112, 34, 42),
            rgb(218, 174, 72),
            rgb(255, 208, 122),
            11,
            6,
        );
        scene.camera.zoom = self.zoom.current;
        scene.camera.target = Vec3::new(0.0, 0.30, 0.25);

        let p = if self.rolling {
            (self.roll_t / self.roll_dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let shake_x = if self.rolling {
            (p * PI * 14.0).sin() * 0.42 * (1.0 - p)
        } else {
            0.0
        };
        let dome_origin = Vec3::new(shake_x, 0.08, -0.35);

        let is_triple = self.has_rolled
            && !self.rolling
            && self.disp_dice[0] == self.disp_dice[1]
            && self.disp_dice[1] == self.disp_dice[2];

        // Warm imperial lantern light crowning the crystal shaker dome
        let lantern_pos = Vec3::new(dome_origin.x, 2.85, dome_origin.z);
        scene.add_light(PointLight {
            pos: lantern_pos,
            color: if is_triple { rgb(255, 224, 108) } else { rgb(255, 198, 114) },
            radius: 8.0,
            intensity: if is_triple { 1.85 + 0.4 * pulse } else { 1.35 },
        });
        scene.emit_world_glow(
            Vec3::new(dome_origin.x, 1.35, dome_origin.z),
            2.95,
            if is_triple { th.gold } else { rgb(246, 194, 118) },
            if is_triple { 0.30 + 0.12 * pulse } else { 0.16 },
        );

        // Golden circular platter base ring + shadow beneath the lantern shaker
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(dome_origin.x, 0.0, dome_origin.z),
            radius: 2.55,
            height: 1.65,
        });
        let mut base_ring = Vec::with_capacity(32);
        for i in 0..32 {
            let a = (i as f32 / 32.0) * TAU;
            let (s, c) = a.sin_cos();
            base_ring.push(MeshPoint {
                pos: Vec3::new(c * 2.48, 0.08, s * 2.48),
                normal: Vec3::new(c * 0.4, 0.9, s * 0.4).normalize(),
                color: GOLD_TRIM,
                ramp: MaterialRamp::Metal,
                emissive: 0.45,
                scale_mul: 0.80,
                glyph_override: Some(if i % 4 == 0 { b'*' } else { b'=' }),
            });
        }
        scene.emit_mesh(&base_ring, dome_origin, 0.0, 1.0, 0.78, None);

        // Three tumbling 3D shaded ASCII dice inside the shaker dome!
        let die_xs = [-1.25f32, 0.0, 1.25];
        let die_zs = [-0.22f32, 0.32, -0.18];
        for i in 0..3 {
            let phase = p * PI * 3.6 + i as f32 * 1.15;
            let hop = if self.rolling {
                phase.sin().abs() * 1.45 * (1.0 - p)
            } else {
                0.0
            };
            let swirl = if self.rolling { phase.cos() * 0.32 * (1.0 - p) } else { 0.0 };
            let dp = Vec3::new(
                dome_origin.x + die_xs[i] + swirl,
                0.52 + hop,
                dome_origin.z + die_zs[i],
            );
            let (rx, ry, rz) = if self.rolling {
                let sp = (1.0 - p) * 15.0;
                (sp + i as f32, sp * 1.3, sp * 0.9 + i as f32)
            } else {
                (0.0, (i as f32 - 1.0) * 0.24, 0.0)
            };
            let hi = is_triple
                || (self.has_rolled
                    && !self.rolling
                    && self.win_cards[3]
                    && self.disp_dice[i] == self.target_face);
            let body_col = if hi { rgb(255, 244, 206) } else { rgb(246, 238, 224) };
            let pip_col = if self.disp_dice[i] == 1 || self.disp_dice[i] == 4 {
                CASINO_RED
            } else {
                rgb(46, 52, 72)
            };
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(dp.x, 0.0, dp.z),
                radius: (0.62 - hop * 0.12).clamp(0.32, 0.68),
                height: 0.95 + hop * 0.4,
            });
            let die = mesh_die(self.disp_dice[i], rx, ry, rz, body_col, pip_col);
            scene.emit_mesh(&die, dp, 0.0, 1.06, 0.76, None);
        }

        // Translucent glowing wireframe lantern dome (`mesh_sphere` upper hemisphere + golden finial)
        let dome_raw = mesh_sphere(
            2.52,
            190,
            if is_triple { rgb(255, 226, 128) } else { rgb(216, 236, 246) },
            MaterialRamp::Emissive,
            if is_triple { 0.58 } else { 0.28 },
        );
        let mut dome_wire: Vec<MeshPoint> = dome_raw
            .into_iter()
            .filter(|pt| pt.pos.y >= 0.08)
            .map(|mut pt| {
                pt.scale_mul = 0.62;
                pt.glyph_override = Some(if pt.pos.y > 2.05 { b'+' } else { b'.' });
                pt
            })
            .collect();
        // Finial knob crowning the dome
        let finial = mesh_sphere(0.28, 24, GOLD_TRIM, MaterialRamp::Metal, 0.80);
        for mut fp in finial {
            fp.pos.y += 2.58;
            dome_wire.push(fp);
        }
        scene.emit_mesh(&dome_wire, dome_origin, self.t * 0.22, 1.0, 0.72, None);

        // 3D Chip Stacks for active bets & bankroll reserve flanking the lantern shaker
        for i in 0..6 {
            let amt = self.bets[i];
            if amt > 0 {
                let side_x = if i < 3 { -4.4 + i as f32 * 0.78 } else { 3.1 + (i - 3) as f32 * 0.78 };
                let sp = Vec3::new(side_x, 0.05, 1.25 - (i % 2) as f32 * 0.45);
                let layers = ((amt / 25).max(1) as usize).min(9);
                let stack = mesh_chip_stack(layers, chip_color(amt));
                scene.add_shadow(ShadowCaster { pos: sp, radius: 0.44, height: 0.25 + layers as f32 * 0.11 });
                scene.emit_mesh(&stack, sp, 0.0, 0.96, 0.74, None);
            }
        }
        if self.bankroll > 0 {
            let cnt = ((self.bankroll / 150).clamp(2, 9)) as usize;
            let sp = Vec3::new(4.95, 0.05, -1.65);
            scene.add_shadow(ShadowCaster { pos: sp, radius: 0.46, height: 0.25 + cnt as f32 * 0.11 });
            let stack = mesh_chip_stack(cnt, GOLD_TRIM);
            scene.emit_mesh(&stack, sp, 0.0, 1.05, 0.76, None);
        }

        self.particles3d.render(scene);

        // --- CRISP BILINGUAL HUD & CLICKABLE HIT REGIONS ---
        let sum_now: u8 = self.disp_dice.iter().sum();
        CardHud::top_bar(
            scene,
            th,
            "GOLDEN SIC BO",
            format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "БАНК", "BANK"),
                fmt_cur(lang, self.bankroll),
                tr(lang, "НА КОНУ", "BET"),
                fmt_cur(lang, self.total_bet()),
                tr(lang, "ФИШКА", "CHIP"),
                fmt_cur(lang, self.chip_val())
            ),
            format!(
                "{}{}{} = {}",
                die_glyph(self.disp_dice[0]),
                die_glyph(self.disp_dice[1]),
                die_glyph(self.disp_dice[2]),
                sum_now
            ),
        );
        hud_banner(scene, th, self.banner_text(), self.banner_col);

        // Compact roll history strip (top-left)
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.138,
            w: 0.34,
            h: 0.052,
            bg: th.panel,
            border: Some(th.border),
            alpha: 0.84,
            radius: 5.0,
        });
        let hist: String = self
            .history
            .iter()
            .take(6)
            .map(|&(s, tri)| {
                if tri {
                    format!("{}★", s)
                } else if s <= 10 {
                    format!("{}{}", s, tr(lang, "М", "S"))
                } else {
                    format!("{}{}", s, tr(lang, "Б", "B"))
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.164,
            text: format!("{}: {}", tr(lang, "ИСТОРИЯ", "HISTORY"), hist),
            color: th.text,
            size: 12.0,
            bold: false,
            align: HudAlign::Left,
        });

        // Row 1 (y = 0.725): 6 clickable Sic Bo bet cards
        let accents = [
            rgb(88, 152, 224),
            CASINO_RED,
            rgb(232, 148, 72),
            rgb(196, 108, 168),
            GOLD_TRIM,
            rgb(246, 184, 72),
        ];
        let bw = 0.155;
        for i in 0..6 {
            let amt = self.bets[i];
            let short = match (i, lang) {
                (0, Lang::Ru) => "МАЛО 4-10".to_string(),
                (0, Lang::En) => "SMALL 4-10".to_string(),
                (1, Lang::Ru) => "МНОГО 11-17".to_string(),
                (1, Lang::En) => "BIG 11-17".to_string(),
                (2, Lang::Ru) => format!("СУММА {}", self.target_sum),
                (2, Lang::En) => format!("SUM {}", self.target_sum),
                (3, Lang::Ru) => format!("ПАРЫ {}", die_glyph(self.target_face)),
                (3, Lang::En) => format!("PAIR {}", die_glyph(self.target_face)),
                (4, Lang::Ru) => "ТРИПЛ 30×".to_string(),
                (4, Lang::En) => "TRIPLE 30×".to_string(),
                (_, _) => format!("3×{} 150×", die_glyph(self.target_face)),
            };
            let lbl = if amt > 0 {
                format!("{} ({})", short, fmt_num(amt))
            } else {
                short
            };
            let active = self.cursor == i || (self.has_rolled && !self.rolling && self.win_cards[i]);
            scene.hud_button(
                0.016 + i as f32 * (bw + 0.007),
                0.725,
                bw,
                0.064,
                lbl,
                HitAction::Custom(10 + i as u32),
                if self.has_rolled && !self.rolling && self.win_cards[i] {
                    CASINO_GREEN
                } else {
                    accents[i]
                },
                active,
            );
        }

        // Row 2 (y = 0.806): Chip stepper + Cycle Sum/Face [Z] + Clear [X]
        scene.hud_button(0.016, 0.806, 0.068, 0.058, "−", HitAction::Custom(20), th.accent2, false);
        scene.hud_box(HudBox {
            x: 0.090,
            y: 0.806,
            w: 0.18,
            h: 0.058,
            bg: th.panel,
            border: Some(th.gold),
            alpha: 0.90,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.180,
            y: 0.835,
            text: format!("{}: {}", tr(lang, "ФИШКА", "CHIP"), fmt_cur(lang, self.chip_val())),
            color: th.gold,
            size: 13.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_button(0.276, 0.806, 0.068, 0.058, "+", HitAction::Custom(21), th.accent2, false);

        let target_lbl = if self.cursor == 2 {
            format!("{} ({}) [Z]", tr(lang, "СУММА", "SUM"), self.target_sum)
        } else {
            format!("{} {} [Z]", tr(lang, "ГРАНЬ", "FACE"), die_glyph(self.target_face))
        };
        scene.hud_button(0.370, 0.806, 0.29, 0.058, target_lbl, HitAction::Key(Key::Action), th.gold, false);
        scene.hud_button(
            0.680,
            0.806,
            0.304,
            0.058,
            tr(lang, "[X] ОЧИСТИТЬ СТАВКИ", "[X] CLEAR BETS"),
            HitAction::Key(Key::Alt),
            th.bad,
            false,
        );

        // Row 3 (y = 0.885): Primary Roll & Add Chip buttons
        if self.bankroll == 0 && self.total_bet() == 0 && !self.rolling {
            scene.hud_button(
                0.34,
                0.885,
                0.32,
                0.068,
                tr(lang, "[R] ПОПОЛНИТЬ 1 000 ₽", "[R] REFILL $1 000"),
                HitAction::Key(Key::Restart),
                th.good,
                true,
            );
        } else {
            scene.hud_button(
                0.14,
                0.885,
                0.42,
                0.068,
                if self.rolling {
                    tr(lang, "КУПОЛ ТРЯСЁТСЯ...", "SHAKING DOME...")
                } else {
                    tr(lang, "[Space] БРОСИТЬ 3 КОСТИ", "[Space] ROLL 3 DICE")
                },
                HitAction::Key(Key::Space),
                th.good,
                !self.rolling,
            );
            scene.hud_button(
                0.58,
                0.885,
                0.28,
                0.068,
                tr(lang, "[Enter] ДОБАВИТЬ ФИШКУ", "[Enter] ADD CHIP"),
                HitAction::Key(Key::Enter),
                th.gold,
                false,
            );
        }

        if !self.started {
            hud_start_overlay(
                scene,
                th,
                lang,
                "GOLDEN SIC BO",
                tr(
                    lang,
                    "Императорский стол и 3 3D-кости под светящимся куполом — выплаты до 150:1!",
                    "Imperial crimson-gold table & three 3D tumbling dice inside a lantern dome — up to 150:1!",
                ),
                &[
                    tr(lang, "1:1 — МАЛО (4–10) и МНОГО (11–17), кроме триплов", "1:1 — SMALL (4–10) & BIG (11–17), triples excluded"),
                    tr(lang, "6:1..50:1 — Точная СУММА · 8:1 ПАРЫ · настройка [Z]", "6:1..50:1 — Exact SUM · 8:1 PAIR · cycle target with [Z]"),
                    tr(lang, "30:1 ЛЮБОЙ ТРИПЛ · 150:1 ТОЧНЫЙ ТРИПЛ!", "30:1 ANY TRIPLE · 150:1 EXACT TRIPLE jackpot!"),
                ],
            );
        } else if self.show_help {
            hud_help_overlay(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: GOLDEN SIC BO", "RULES: GOLDEN SIC BO"),
                &[
                    tr(lang, "3 кости бросаются под куполом (сумма от 3 до 18).", "3 dice shake inside the lantern dome (sum 3..18)."),
                    tr(lang, "Мало 4–10 / Много 11–17 платят 1:1 (проигрывают на трипле).", "Small 4–10 / Big 11–17 pay 1:1 (lose on any triple)."),
                    tr(lang, "Сумма (6:1..50:1) и Пары (8:1) настраиваются кнопкой [Z].", "Exact Sum (6:1..50:1) & Pair (8:1) cycle via [Z]."),
                    tr(lang, "Любой Трипл = 30:1 · Точный Трипл = 150:1!", "Any Triple = 30:1 · Exact Triple = 150:1!"),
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
