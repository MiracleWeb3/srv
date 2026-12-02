//! Crazy Wheel Show — Giant 54-sector rainbow wheel + animated Top Slot multiplier reel (×2..×25)
//! + 5 huge sector bet cards (×1, ×2, ×5, ×10, БОНУС) + interactive Coin Flip & Cash Hunt Bonus Finale!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::{draw_chip_stack_px, draw_wheel_px};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{draw_signature_table, fmt_rub, CHIP_STEPS, GOLD_TRIM};
use crate::term::Key;
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sector {
    X1,
    X2,
    X5,
    X10,
    Bonus,
}

impl Sector {
    const ALL: [Sector; 5] = [
        Sector::X1,
        Sector::X2,
        Sector::X5,
        Sector::X10,
        Sector::Bonus,
    ];

    fn index(self) -> usize {
        match self {
            Sector::X1 => 0,
            Sector::X2 => 1,
            Sector::X5 => 2,
            Sector::X10 => 3,
            Sector::Bonus => 4,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sector::X1 => "×1",
            Sector::X2 => "×2",
            Sector::X5 => "×5",
            Sector::X10 => "×10",
            Sector::Bonus => "БОНУС",
        }
    }

    fn color(self) -> Rgb {
        match self {
            Sector::X1 => rgb(96, 178, 224),
            Sector::X2 => rgb(88, 194, 138),
            Sector::X5 => rgb(224, 98, 122),
            Sector::X10 => rgb(174, 118, 226),
            Sector::Bonus => rgb(242, 198, 86),
        }
    }

    fn base_mult(self) -> i64 {
        match self {
            Sector::X1 => 1,
            Sector::X2 => 2,
            Sector::X5 => 5,
            Sector::X10 => 10,
            Sector::Bonus => 0,
        }
    }

    fn count_str(self) -> &'static str {
        match self {
            Sector::X1 => "21 сектор · 1:1",
            Sector::X2 => "13 секторов · 2:1",
            Sector::X5 => "7 секторов · 5:1",
            Sector::X10 => "4 сектора · 10:1",
            Sector::Bonus => "9 секторов · Финал!",
        }
    }
}

/// Evenly interleaved 54-sector show wheel (21×1, 13×2, 7×5, 4×10, 9×Bonus = 54).
fn build_54_wheel() -> [Sector; 54] {
    use Sector::*;
    [
        Bonus, X1, X2, X1, X5, X1, X2, X1, Bonus,
        X1, X10, X1, X2, X1, X5, X1, X2, Bonus,
        X1, X2, X1, X5, X1, X10, X1, X2, Bonus,
        X1, X2, X1, X5, X2, X1, Bonus, X1, X2,
        X1, X10, X1, Bonus, X1, X2, X5, X1, X2,
        Bonus, X1, X2, X5, Bonus, X10, Bonus, X2, X5,
    ]
}

const TOP_SLOT_MULTS: [i64; 7] = [2, 3, 5, 7, 10, 15, 25];

#[derive(Clone, Copy)]
enum Phase {
    Betting,
    Spinning,
    BonusCoinFlip {
        stake: i64,
        top_mult: i64,
        red_mult: i64,
        blue_mult: i64,
        pick_red: bool,
        flipping: bool,
        flip_t: f32,
        landed_red: bool,
        done: bool,
    },
    BonusCashHunt {
        stake: i64,
        top_mult: i64,
        cells: [i64; 9],
        cursor: usize,
        picked: Option<usize>,
    },
}

pub fn create_crazy_tty(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CrazyWheelGame::new(w, h))
}

struct CrazyWheelGame {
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
    cursor: usize,
    bets: [i64; 5],
    bonus_toggle: bool,

    wheel: [Sector; 54],
    wheel_colors: [Rgb; 54],
    wheel_angle: f32,
    spin_start_angle: f32,
    spin_target_angle: f32,
    spin_t: f32,
    spin_dur: f32,
    target_idx: usize,
    last_tick_idx: usize,

    // Top Slot reel
    top_sector: Sector,
    top_mult: i64,
    disp_top_sector: Sector,
    disp_top_mult: i64,
    top_locked: bool,
    top_flicker: f32,

    phase: Phase,
    last_sector: Option<Sector>,
    history: Vec<Sector>,
    banner: String,
    banner_col: Rgb,

    particles: ParticlePool,
    popups: PopupManager,
}

impl CrazyWheelGame {
    fn new(w: usize, h: usize) -> Self {
        let wheel = build_54_wheel();
        let mut wheel_colors = [rgb(0, 0, 0); 54];
        for i in 0..54 {
            wheel_colors[i] = wheel[i].color();
        }
        let th = THEMES[5]; // Noir Rose default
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
            bets: [0; 5],
            bonus_toggle: false,
            wheel,
            wheel_colors,
            wheel_angle: 0.0,
            spin_start_angle: 0.0,
            spin_target_angle: 0.0,
            spin_t: 0.0,
            spin_dur: 2.75,
            target_idx: 0,
            last_tick_idx: 0,
            top_sector: Sector::X5,
            top_mult: 5,
            disp_top_sector: Sector::X5,
            disp_top_mult: 5,
            top_locked: false,
            top_flicker: 0.0,
            phase: Phase::Betting,
            last_sector: None,
            history: vec![Sector::X2, Sector::Bonus, Sector::X1, Sector::X5, Sector::X1],
            banner: "Выбери сектор [←/→ / 1-5], размер ставки [↑/↓] и крути колесо [Space]!".into(),
            banner_col: th.gold,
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

    fn sector_under_pointer(&self) -> usize {
        let a = (-FRAC_PI_2 - self.wheel_angle).rem_euclid(TAU);
        ((a / TAU) * 54.0) as usize % 54
    }

    fn place_chip(&mut self, sfx: &mut Sfx) -> bool {
        if !matches!(self.phase, Phase::Betting) || self.bankroll <= 0 {
            return false;
        }
        let stake = self.chip_val().min(self.bankroll);
        if stake <= 0 {
            return false;
        }
        self.bankroll -= stake;
        self.bets[self.cursor] += stake;
        self.banner = format!(
            "Фишка {} на {} · Всего на кону: {}",
            fmt_rub(stake),
            Sector::ALL[self.cursor].label(),
            fmt_rub(self.total_bet())
        );
        self.banner_col = self.theme.gold;
        sfx.play(SfxKind::Chip);
        true
    }

    fn clear_bets(&mut self, sfx: &mut Sfx) {
        if !matches!(self.phase, Phase::Betting) {
            return;
        }
        let tot = self.total_bet();
        if tot > 0 {
            self.bankroll += tot;
            self.bets = [0; 5];
            self.banner = "Ставки сняты и возвращены в банк".into();
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Select);
        }
    }

    fn start_spin(&mut self, sfx: &mut Sfx) {
        if self.total_bet() == 0 {
            if !self.place_chip(sfx) {
                self.banner = "Банк пуст — нажми [R] для 1 000 ₽!".into();
                self.banner_col = self.theme.bad;
                sfx.play(SfxKind::Hit);
                return;
            }
        }
        self.target_idx = self.rng.range_usize(0, 54);
        // Exact alignment so target_idx stops dead-center under top pointer (-FRAC_PI_2)!
        let desired_mod = (-FRAC_PI_2 - (self.target_idx as f32 + 0.5) * TAU / 54.0).rem_euclid(TAU);
        let cur_mod = self.wheel_angle.rem_euclid(TAU);
        let delta_mod = (desired_mod - cur_mod).rem_euclid(TAU);
        let turns = self.rng.range_i32(4, 6) as f32;
        self.spin_start_angle = self.wheel_angle;
        self.spin_target_angle = self.wheel_angle + turns * TAU + delta_mod;
        self.spin_t = 0.0;
        self.spin_dur = 2.7;

        // Roll Top Slot target sector + multiplier
        self.top_sector = Sector::ALL[self.rng.range_usize(0, 5)];
        let mult_roll = self.rng.range_usize(0, 100);
        self.top_mult = if mult_roll < 30 {
            TOP_SLOT_MULTS[0]
        } else if mult_roll < 55 {
            TOP_SLOT_MULTS[1]
        } else if mult_roll < 74 {
            TOP_SLOT_MULTS[2]
        } else if mult_roll < 86 {
            TOP_SLOT_MULTS[3]
        } else if mult_roll < 93 {
            TOP_SLOT_MULTS[4]
        } else if mult_roll < 98 {
            TOP_SLOT_MULTS[5]
        } else {
            TOP_SLOT_MULTS[6]
        };
        self.top_locked = false;
        self.top_flicker = 0.0;
        self.phase = Phase::Spinning;
        self.banner = "Колесо шоу и Top Slot запущены! Ждём множитель...".into();
        self.banner_col = self.theme.accent;
        sfx.play(SfxKind::Confirm);
    }

    fn resolve_wheel(&mut self, sfx: &mut Sfx) {
        self.wheel_angle = self.spin_target_angle.rem_euclid(TAU);
        let win_sec = self.wheel[self.target_idx];
        self.last_sector = Some(win_sec);
        self.history.insert(0, win_sec);
        if self.history.len() > 14 {
            self.history.pop();
        }
        let top_boost = if self.top_sector == win_sec {
            self.top_mult
        } else {
            1
        };

        // Check interactive Bonus Finale!
        if win_sec == Sector::Bonus {
            let bonus_stake = self.bets[Sector::Bonus.index()];
            self.bets = [0; 5];
            if bonus_stake > 0 {
                self.bonus_toggle = !self.bonus_toggle;
                if self.bonus_toggle {
                    let red_m = self.rng.range_i32(6, 25) as i64 * top_boost;
                    let blue_m = self.rng.range_i32(6, 25) as i64 * top_boost;
                    self.phase = Phase::BonusCoinFlip {
                        stake: bonus_stake,
                        top_mult: top_boost,
                        red_mult: red_m,
                        blue_mult: blue_m,
                        pick_red: true,
                        flipping: false,
                        flip_t: 0.0,
                        landed_red: self.rng.f32() < 0.5,
                        done: false,
                    };
                    self.banner = format!(
                        "БОНУС: МОНЕТКА УДАЧИ! Выбери сторону [←/→] и брось [Space] (ставка {})",
                        fmt_rub(bonus_stake)
                    );
                } else {
                    let mut cells = [5i64, 7, 10, 12, 15, 20, 25, 35, 50];
                    for c in &mut cells {
                        *c *= top_boost;
                    }
                    self.rng.shuffle(&mut cells);
                    self.phase = Phase::BonusCashHunt {
                        stake: bonus_stake,
                        top_mult: top_boost,
                        cells,
                        cursor: 4,
                        picked: None,
                    };
                    self.banner = format!(
                        "БОНУС: CASH HUNT! Наведи прицел [←→↑↓] на 1 из 9 целей и стреляй [Space]!"
                    );
                }
                self.banner_col = self.theme.gold;
                sfx.play(SfxKind::Win);
                return;
            } else {
                self.phase = Phase::Betting;
                self.banner = if self.bankroll == 0 {
                    "Выпал БОНУС! Банк пуст — жми [R] для 1 000 ₽!".into()
                } else {
                    "Выпал БОНУС! Поставь на [5] БОНУС чтобы попасть в призовой финал!".into()
                };
                self.banner_col = self.theme.warn;
                sfx.play(SfxKind::Hit);
                return;
            }
        }

        let staked = self.total_bet();
        let hit_stake = self.bets[win_sec.index()];
        let eff_mult = win_sec.base_mult() * top_boost;
        let payout = if hit_stake > 0 {
            hit_stake * (eff_mult + 1)
        } else {
            0
        };
        self.bets = [0; 5];
        self.bankroll += payout;
        if self.bankroll > self.best {
            self.best = self.bankroll;
        }
        self.phase = Phase::Betting;

        let cx = ((self.w * 46 / 100) / 2) as f32;
        let cy = (self.h / 2) as f32;
        if payout > 0 {
            let prof = payout - staked;
            self.banner = if top_boost > 1 {
                format!(
                    "TOP SLOT ×{} + {} = ×{}!! Выигрыш {}!",
                    top_boost,
                    win_sec.label(),
                    eff_mult,
                    fmt_rub(payout)
                )
            } else {
                format!(
                    "Выпал сектор {}! Выплата {} (итог {:+} ₽)",
                    win_sec.label(),
                    fmt_rub(payout),
                    prof
                )
            };
            self.banner_col = if top_boost > 1 { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                cx,
                cy * 2.0,
                if top_boost > 1 { 56 } else { 32 },
                44.0,
                self.theme.gold,
                win_sec.color(),
                22.0,
            );
            self.popups.push(
                cx,
                cy,
                format!("×{} · +{}", eff_mult, fmt_rub(payout)),
                self.theme.bg,
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        } else if self.bankroll == 0 {
            self.banner = format!(
                "Выпал сектор {} · Банк пуст — жми [R] для 1 000 ₽!",
                win_sec.label()
            );
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else {
            self.banner = format!(
                "Выпал сектор {} · Мимо — выбери сектор и крути снова!",
                win_sec.label()
            );
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill_or_reset(&mut self, sfx: &mut Sfx) {
        if matches!(self.phase, Phase::Spinning) {
            return;
        }
        self.bets = [0; 5];
        self.bankroll = 1_000;
        self.phase = Phase::Betting;
        self.banner = "Банк пополнен: 1 000 ₽ · Шоу продолжается!".into();
        self.banner_col = self.theme.good;
        sfx.play(SfxKind::Coin);
    }

    fn render_bonus_coin_flip(
        &self,
        canvas: &mut PixelCanvas,
        stage_top: usize,
        stage_bot: usize,
        stake: i64,
        top_mult: i64,
        red_mult: i64,
        blue_mult: i64,
        pick_red: bool,
        flipping: bool,
        flip_t: f32,
        landed_red: bool,
        done: bool,
    ) {
        let th = &self.theme;
        let w = canvas.w;
        let stage_h = stage_bot - stage_top;
        let box_w = w.saturating_sub(10).clamp(54, 180);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if top_mult > 1 {
            format!("★ БОНУС: МОНЕТКА УДАЧИ (TOP SLOT ×{}) ★", top_mult)
        } else {
            "★ БОНУС: МОНЕТКА УДАЧИ ★".into()
        };
        canvas.draw_panel(
            x0,
            stage_top,
            box_w,
            stage_h,
            lerp_rgb(th.panel, rgb(38, 22, 54), 0.55),
            th.gold,
            Some((&title, th.gold)),
            true,
        );

        let cx = (x0 + box_w / 2) as i32;
        let cy = ((stage_top + stage_h / 2) * 2) as i32;
        let coin_r = ((stage_h as i32) * 2 / 5).clamp(7, 20);
        let phase_a = if flipping { flip_t * 18.0 } else { 0.0 };
        let cos_a = if flipping { phase_a.cos() } else { 1.0 };
        let show_red = if done {
            landed_red
        } else if flipping {
            cos_a >= 0.0
        } else {
            pick_red
        };
        let rx = ((coin_r as f32) * cos_a.abs().max(0.14)).round() as i32;
        let face_col = if show_red { rgb(214, 74, 92) } else { rgb(74, 146, 226) };
        canvas.fill_ellipse_px(cx, cy, rx + 1, coin_r + 1, GOLD_TRIM);
        canvas.fill_ellipse_px(cx, cy, rx.max(1), coin_r.saturating_sub(1).max(1), face_col);

        let mult_now = if show_red { red_mult } else { blue_mult };
        if !flipping || cos_a.abs() > 0.45 {
            let lbl = format!("×{}", mult_now);
            let sc = if coin_r >= 14 { 2 } else { 1 };
            draw_big_centered(
                canvas,
                cx,
                cy - (7 * sc) / 2,
                &lbl,
                sc,
                sc,
                rgb(252, 248, 232),
                GOLD_TRIM,
                true,
            );
        }

        // Left (Red) & Right (Blue) side cards
        let side_w = ((box_w - 10) / 3).clamp(16, 38);
        let side_h = 5.min(stage_h.saturating_sub(4));
        let side_y = stage_top + stage_h.saturating_sub(side_h) / 2;
        let sides = [
            (true, x0 + 3, "КРАСНАЯ", red_mult, rgb(206, 68, 86)),
            (false, x0 + box_w - side_w - 3, "СИНЯЯ", blue_mult, rgb(66, 134, 214)),
        ];
        for &(is_r, sx, name, m, col) in &sides {
            let sel = pick_red == is_r;
            let won = done && landed_red == is_r;
            let bg = lerp_rgb(col, th.panel, if sel || won { 0.25 } else { 0.65 });
            let bdr = if won { th.good } else if sel { th.gold } else { th.border };
            if sel || won {
                canvas.draw_focus_panel(sx, side_y, side_w, side_h, bg, bdr);
            } else {
                canvas.draw_panel(sx, side_y, side_w, side_h, bg, bdr, None, false);
            }
            canvas.put_text_centered(sx + 1, side_w - 2, side_y + 1, name, th.text, Some(bg), true);
            let sub = format!("×{} ({})", m, fmt_rub(stake * m));
            canvas.put_text_centered(sx + 1, side_w - 2, side_y + side_h - 2, &sub, th.gold, Some(bg), true);
        }
    }

    fn render_bonus_cash_hunt(
        &self,
        canvas: &mut PixelCanvas,
        stage_top: usize,
        stage_bot: usize,
        stake: i64,
        top_mult: i64,
        cells: &[i64; 9],
        cursor: usize,
        picked: Option<usize>,
    ) {
        let th = &self.theme;
        let w = canvas.w;
        let stage_h = stage_bot - stage_top;
        let box_w = w.saturating_sub(10).clamp(54, 168);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if top_mult > 1 {
            format!("★ БОНУС: CASH HUNT (TOP SLOT ×{}) ★", top_mult)
        } else {
            "★ БОНУС: CASH HUNT — ВЫБЕРИ 1 ИЗ 9 ЦЕЛЕЙ ★".into()
        };
        canvas.draw_panel(
            x0,
            stage_top,
            box_w,
            stage_h,
            lerp_rgb(th.panel, rgb(34, 24, 52), 0.5),
            th.gold,
            Some((&title, th.gold)),
            true,
        );

        let icons = ["★", "♦", "●", "▲", "◆", "✦", "❖", "✪", "♛"];
        let cw = ((box_w - 10) / 3).clamp(12, 42);
        let ch = ((stage_h.saturating_sub(4)) / 3).clamp(3, 12);
        let grid_w = cw * 3 + 4;
        let grid_h = ch * 3 + 2;
        let gx0 = x0 + box_w.saturating_sub(grid_w) / 2;
        let gy0 = stage_top + 1 + stage_h.saturating_sub(grid_h + 2) / 2;

        for i in 0..9 {
            let r = i / 3;
            let c = i % 3;
            let cx = gx0 + c * (cw + 2);
            let cy = gy0 + r * (ch + 1);
            let is_cur = cursor == i;
            let is_pick = picked == Some(i);
            let revealed = picked.is_some();
            let bg = if is_pick {
                lerp_rgb(th.good, th.gold, 0.4)
            } else if is_cur {
                lerp_rgb(th.panel, th.gold, 0.24)
            } else {
                lerp_rgb(th.bg2, th.panel, 0.7)
            };
            let bdr = if is_pick { th.gold } else if is_cur { th.accent } else { th.border };
            if is_cur || is_pick {
                canvas.draw_focus_panel(cx, cy, cw, ch, bg, bdr);
            } else {
                canvas.draw_panel(cx, cy, cw, ch, bg, bdr, None, false);
            }

            if revealed {
                let txt = format!("×{}", cells[i]);
                let fg = if is_pick { th.bg } else { th.gold };
                canvas.put_text_centered(cx + 1, cw - 2, cy + ch / 2, &txt, fg, Some(bg), true);
                if is_pick && ch >= 5 {
                    let win_s = fmt_rub(stake * (cells[i] + 1));
                    canvas.put_text_centered(cx + 1, cw - 2, cy + ch - 2, &win_s, th.bg, Some(bg), true);
                }
            } else {
                let txt = format!("[{}]  {}  ЦЕЛЬ", i + 1, icons[i]);
                canvas.put_text_centered(
                    cx + 1,
                    cw - 2,
                    cy + ch / 2,
                    &txt,
                    if is_cur { th.gold } else { th.text },
                    Some(bg),
                    is_cur,
                );
            }
        }
    }
}

impl Game for CrazyWheelGame {
    fn title(&self) -> &str {
        "Crazy Wheel Show"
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
        if key == Key::Restart {
            self.refill_or_reset(sfx);
            return;
        }

        // Handle interactive bonus phases first!
        let mut exit_bonus: Option<&'static str> = None;
        let mut handled = true;
        match &mut self.phase {
            Phase::BonusCoinFlip {
                pick_red,
                flipping,
                done,
                ..
            } => {
                if *done {
                    if matches!(key, Key::Space | Key::Enter) {
                        exit_bonus = Some("Возвращаемся к большому колесу шоу! Выбери сектор!");
                    }
                } else if !*flipping {
                    match key {
                        Key::Left | Key::Right => {
                            *pick_red = !*pick_red;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Space | Key::Enter => {
                            *flipping = true;
                            sfx.play(SfxKind::Confirm);
                        }
                        _ => {}
                    }
                }
            }
            Phase::BonusCashHunt {
                stake,
                cells,
                cursor,
                picked,
                ..
            } => {
                if picked.is_some() {
                    if matches!(key, Key::Space | Key::Enter) {
                        exit_bonus = Some("Возвращаемся к колесу шоу! Сделай следующую ставку!");
                    }
                } else {
                    match key {
                        Key::Left => {
                            *cursor = (*cursor / 3) * 3 + (*cursor % 3 + 2) % 3;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Right => {
                            *cursor = (*cursor / 3) * 3 + (*cursor % 3 + 1) % 3;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Up => {
                            *cursor = (*cursor + 6) % 9;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Down => {
                            *cursor = (*cursor + 3) % 9;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Digit(d) if (1..=9).contains(&d) => {
                            *cursor = (d - 1) as usize;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Space | Key::Enter => {
                            let idx = *cursor;
                            *picked = Some(idx);
                            let m = cells[idx];
                            let win = *stake * (m + 1);
                            self.bankroll += win;
                            if self.bankroll > self.best {
                                self.best = self.bankroll;
                            }
                            self.banner = format!(
                                "CASH HUNT: ТЫ ПОЙМАЛ ×{}!! Выигрыш {} · [Space] к колесу",
                                m,
                                fmt_rub(win)
                            );
                            self.banner_col = self.theme.gold;
                            self.particles.burst(
                                &mut self.rng,
                                (self.w / 2) as f32,
                                self.h as f32,
                                55,
                                48.0,
                                self.theme.gold,
                                self.theme.good,
                                24.0,
                            );
                            sfx.play(SfxKind::Win);
                        }
                        _ => {}
                    }
                }
            }
            Phase::Spinning => {
                if key == Key::Space && self.spin_t < self.spin_dur * 0.85 {
                    self.spin_t = self.spin_dur * 0.85;
                }
            }
            Phase::Betting => {
                handled = false;
            }
        }
        if let Some(msg) = exit_bonus {
            self.phase = Phase::Betting;
            self.banner = msg.into();
            self.banner_col = self.theme.gold;
            sfx.play(SfxKind::Select);
            return;
        }
        if handled {
            return;
        }

        match key {
            Key::Left => {
                self.cursor = (self.cursor + 4) % 5;
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.cursor = (self.cursor + 1) % 5;
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                self.chip_idx = (self.chip_idx + 1).min(CHIP_STEPS.len() - 1);
                sfx.play(SfxKind::Select);
            }
            Key::Down => {
                self.chip_idx = self.chip_idx.saturating_sub(1);
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=5).contains(&d) => {
                self.cursor = (d - 1) as usize;
                sfx.play(SfxKind::Select);
            }
            Key::Enter => {
                self.place_chip(sfx);
            }
            Key::Alt => self.clear_bets(sfx),
            Key::Space => self.start_spin(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if let Phase::BonusCoinFlip {
            stake,
            red_mult,
            blue_mult,
            pick_red,
            flipping,
            flip_t,
            landed_red,
            done,
            ..
        } = &mut self.phase
        {
            if *flipping && !*done {
                *flip_t += dt;
                if *flip_t >= 1.25 {
                    *flipping = false;
                    *done = true;
                    // In Crazy Time Coin Flip, you ALWAYS win the landed multiplier (picking grants extra hype + small +20% intuition bonus!)
                    let base_m = if *landed_red { *red_mult } else { *blue_mult };
                    let guessed = *pick_red == *landed_red;
                    let final_m = if guessed { base_m + (base_m / 4).max(2) } else { base_m };
                    let win = *stake * (final_m + 1);
                    self.bankroll += win;
                    if self.bankroll > self.best {
                        self.best = self.bankroll;
                    }
                    let side_ru = if *landed_red { "КРАСНАЯ" } else { "СИНЯЯ" };
                    self.banner = if guessed {
                        format!(
                            "ВЫПАЛА {} (УГАДАЛ +25%!) ×{} — КУШ {}! [Space] далее",
                            side_ru,
                            final_m,
                            fmt_rub(win)
                        )
                    } else {
                        format!(
                            "ВЫПАЛА {} сторона ×{} — ПРИЗ {}! [Space] далее",
                            side_ru,
                            final_m,
                            fmt_rub(win)
                        )
                    };
                    self.banner_col = self.theme.gold;
                    self.particles.burst(
                        &mut self.rng,
                        (self.w / 2) as f32,
                        self.h as f32,
                        55,
                        48.0,
                        self.theme.gold,
                        self.theme.good,
                        24.0,
                    );
                    sfx.play(SfxKind::Win);
                }
            }
            return;
        }

        if matches!(self.phase, Phase::Spinning) {
            self.spin_t += dt;
            let p = (self.spin_t / self.spin_dur).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - p).powi(3);
            self.wheel_angle =
                self.spin_start_angle + (self.spin_target_angle - self.spin_start_angle) * ease;

            // Animate Top Slot locking in around p = 0.42
            if !self.top_locked {
                if p >= 0.42 {
                    self.top_locked = true;
                    self.disp_top_sector = self.top_sector;
                    self.disp_top_mult = self.top_mult;
                    self.banner = format!(
                        "TOP SLOT: {} получает множитель ×{}! Колесо замедляется...",
                        self.top_sector.label(),
                        self.top_mult
                    );
                    self.banner_col = self.theme.gold;
                    sfx.play(SfxKind::Confirm);
                } else {
                    self.top_flicker += dt;
                    if self.top_flicker >= 0.06 {
                        self.top_flicker = 0.0;
                        self.disp_top_sector = Sector::ALL[self.rng.range_usize(0, 5)];
                        self.disp_top_mult =
                            TOP_SLOT_MULTS[self.rng.range_usize(0, TOP_SLOT_MULTS.len())];
                    }
                }
            }

            let cur_sec = self.sector_under_pointer();
            if cur_sec != self.last_tick_idx {
                self.last_tick_idx = cur_sec;
                if p > 0.30 && p < 0.96 {
                    sfx.play(SfxKind::Select);
                }
            }

            if p >= 1.0 {
                self.resolve_wheel(sfx);
            }
        } else if matches!(self.phase, Phase::Betting) {
            self.wheel_angle = (self.wheel_angle + 0.28 * dt).rem_euclid(TAU);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;

        draw_signature_table(
            canvas,
            th,
            rgb(30, 20, 44),
            rgb(14, 10, 22),
            GOLD_TRIM,
        );

        let top_str = format!("{} ×{}", self.disp_top_sector.label(), self.disp_top_mult);
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            ("НА КОНУ:", fmt_rub(self.total_bet()), th.accent2),
            ("ФИШКА:", fmt_rub(self.chip_val()), th.text),
            ("TOP SLOT:", top_str, th.gold),
        ];
        draw_top_stats(canvas, th, "CRAZY WHEEL SHOW", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 10);
        let stage_h = stage_bot - stage_top;

        match &self.phase {
            Phase::BonusCoinFlip {
                stake,
                top_mult,
                red_mult,
                blue_mult,
                pick_red,
                flipping,
                flip_t,
                landed_red,
                done,
            } => {
                self.render_bonus_coin_flip(
                    canvas, stage_top, stage_bot, *stake, *top_mult, *red_mult, *blue_mult,
                    *pick_red, *flipping, *flip_t, *landed_red, *done,
                );
            }
            Phase::BonusCashHunt {
                stake,
                top_mult,
                cells,
                cursor,
                picked,
            } => {
                self.render_bonus_cash_hunt(
                    canvas, stage_top, stage_bot, *stake, *top_mult, cells, *cursor, *picked,
                );
            }
            Phase::Betting | Phase::Spinning => {
                // --- LEFT STAGE: TOP SLOT REEL + GIANT 54-SECTOR WHEEL ---
                let left_w = ((w * 46) / 100).clamp(30, 126);
                let top_slot_above = stage_h >= 24;
                let slot_h = if top_slot_above { 5 } else { 0 };

                if top_slot_above {
                    let sw = (left_w.saturating_sub(6)).clamp(26, 46);
                    let sx = (left_w.saturating_sub(sw)) / 2;
                    let slot_bg = lerp_rgb(th.panel, rgb(48, 30, 68), 0.5);
                    let slot_bdr = if self.top_locked { th.gold } else { th.accent2 };
                    canvas.draw_panel(
                        sx,
                        stage_top,
                        sw,
                        slot_h,
                        slot_bg,
                        slot_bdr,
                        Some(("TOP SLOT МНОЖИТЕЛЬ", th.gold)),
                        false,
                    );
                    let half = (sw - 4) / 2;
                    let s_lbl = format!("  {}  ", self.disp_top_sector.label());
                    let m_lbl = format!("  ×{}  ", self.disp_top_mult);
                    canvas.put_pill(
                        sx + 2 + half.saturating_sub(s_lbl.chars().count() + 2) / 2,
                        stage_top + 2,
                        &s_lbl,
                        th.bg,
                        self.disp_top_sector.color(),
                        true,
                    );
                    canvas.put_pill(
                        sx + 2 + half + half.saturating_sub(m_lbl.chars().count() + 2) / 2,
                        stage_top + 2,
                        &m_lbl,
                        th.bg,
                        th.gold,
                        true,
                    );
                }

                let wheel_top = stage_top + slot_h + usize::from(top_slot_above);
                let hist_row = stage_bot.saturating_sub(2);
                let wheel_rows = hist_row.saturating_sub(wheel_top).max(8);
                let wheel_ph = (wheel_rows * 2) as i32;
                let ry = ((wheel_ph as f32 * 0.43).round() as i32)
                    .min(((left_w as i32 - 6).max(16) as f32 / 2.2).floor() as i32)
                    .clamp(8, 46);
                let wheel_cx = (left_w / 2) as i32;
                let wheel_cy = (wheel_top * 2) as i32 + wheel_ph / 2;

                let live_sec = self.wheel[self.sector_under_pointer()];
                draw_wheel_px(
                    canvas,
                    wheel_cx,
                    wheel_cy,
                    ry,
                    &self.wheel_colors,
                    self.wheel_angle,
                    None,
                    live_sec.label(),
                    live_sec.color(),
                );

                // History strip under wheel
                if hist_row < stage_bot {
                    let mut hx = 3usize;
                    if left_w >= 26 {
                        canvas.put_text(hx, hist_row, "РАУНДЫ:", th.muted, None, false);
                        hx += 8;
                    }
                    for &sec in &self.history {
                        let s = sec.label();
                        let pw = s.chars().count() + 2;
                        if hx + pw + 1 >= left_w {
                            break;
                        }
                        canvas.put_pill(hx, hist_row, s, th.bg, sec.color(), true);
                        hx += pw + 1;
                    }
                }

                // --- RIGHT STAGE: 5 HUGE CLEAR SECTOR BET BUTTONS ---
                let rx = left_w + 1;
                let rw = w.saturating_sub(rx + 3);
                if rw >= 24 {
                    let mut cur_y = stage_top;

                    // On compact terminals (< 24 stage_h), show compact Top Slot bar right above cards
                    if !top_slot_above {
                        let txt = format!(
                            "TOP SLOT: {} → ×{}",
                            self.disp_top_sector.label(),
                            self.disp_top_mult
                        );
                        canvas.put_pill(rx, cur_y, &txt, th.bg, th.gold, true);
                        cur_y += 1;
                    }

                    let avail_h = stage_bot.saturating_sub(cur_y);
                    let gap_y = if avail_h >= 19 { 1 } else { 0 };
                    let card_h = ((avail_h.saturating_sub(gap_y * 4)) / 5).clamp(3, 10);

                    for (i, &sec) in Sector::ALL.iter().enumerate() {
                        let cy = cur_y + i * (card_h + gap_y);
                        if cy + card_h > stage_bot {
                            break;
                        }
                        let focused = self.cursor == i;
                        let boosted = self.top_locked && self.top_sector == sec;
                        let won = matches!(self.phase, Phase::Betting) && self.last_sector == Some(sec);
                        let staked = self.bets[i];
                        let base = sec.color();
                        let bg = if won {
                            lerp_rgb(base, th.gold, 0.34)
                        } else if focused {
                            lerp_rgb(base, th.panel, 0.56)
                        } else {
                            lerp_rgb(base, th.panel, 0.78)
                        };
                        let bdr = if focused {
                            th.gold
                        } else if boosted {
                            th.accent2
                        } else if won {
                            th.good
                        } else if staked > 0 {
                            base
                        } else {
                            th.border
                        };

                        if focused {
                            canvas.draw_focus_panel(rx, cy, rw, card_h, bg, bdr);
                        } else {
                            canvas.draw_panel(rx, cy, rw, card_h, bg, bdr, None, false);
                        }

                        // Color swatch pill on left
                        let badge = format!("[{}] {}", i + 1, sec.label());
                        let mid_r = cy + card_h / 2;
                        let used = canvas.put_pill(rx + 2, mid_r, &badge, th.bg, base, true);

                        let info_x = rx + 2 + used + 2;
                        let info_w = (rx + rw - 2).saturating_sub(info_x);
                        let desc = if boosted {
                            format!("TOP SLOT ×{}! · {}", self.top_mult, sec.count_str())
                        } else {
                            sec.count_str().into()
                        };
                        canvas.put_text_clipped(
                            info_x,
                            mid_r,
                            info_w,
                            &desc,
                            if boosted || won { th.gold } else { th.text },
                            Some(bg),
                            boosted || focused,
                        );

                        if staked > 0 {
                            let st = fmt_rub(staked);
                            let st_w = st.chars().count() + 2;
                            if rx + rw > st_w + 3 {
                                canvas.put_pill(
                                    rx + rw - st_w - 2,
                                    mid_r,
                                    &st,
                                    th.bg,
                                    th.gold,
                                    true,
                                );
                            }
                            if card_h >= 6 && rw >= 48 {
                                draw_chip_stack_px(
                                    canvas,
                                    (rx + rw - st_w - 14) as i32,
                                    ((cy + card_h - 2) * 2) as i32,
                                    staked,
                                    "",
                                );
                            }
                        }
                    }
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (context-aware for main wheel & bonus mini-games!)
        let compact = w < 100;
        match self.phase {
            Phase::BonusCoinFlip {
                flipping,
                done,
                ..
            } => {
                if done {
                    let btns = [ActionBtn::primary("Space", "Вернуться к колесу", th.good)];
                    draw_action_buttons(canvas, th, &btns);
                } else if flipping {
                    let btns = [ActionBtn::disabled("Space", "Монета в воздухе...", th.muted)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let btns = [
                        ActionBtn::normal("←/→", "Выбрать сторону", th.accent2),
                        ActionBtn::primary("Space", "Подбросить монету!", th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::BonusCashHunt { picked, .. } => {
                if picked.is_some() {
                    let btns = [ActionBtn::primary("Space", "Забрать куш и к колесу", th.good)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let btns = [
                        ActionBtn::normal("←→↑↓", "Навести прицел", th.accent2),
                        ActionBtn::primary("Space", "Выстрелить в цель!", th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::Spinning => {
                let btns = [ActionBtn::normal("Space", "Ускорить колесо", th.accent)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Betting => {
                if self.bankroll == 0 && self.total_bet() == 0 {
                    let btns = [ActionBtn::primary("R", "Новые 1 000 ₽", th.good)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
                    btns.push(ActionBtn::primary(
                        "Space",
                        if compact { "Крутить" } else { "Крутить колесо" },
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
                            if compact { "Ставка" } else { "Размер фишки" },
                            th.accent2,
                        ));
                    }
                    draw_action_buttons(canvas, th, &btns);
                }
            }
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "CRAZY WHEEL SHOW",
                "Гигантское 54-секторное колесо + Top Slot до ×25 и Бонус-финал!",
                &[
                    ("×1..×10", th.accent2, "54 ярких сектора с мгновенными выплатами"),
                    ("TOP ×25", th.gold, "Верхний барабан умножает один сектор каждый спин!"),
                    ("БОНУС", th.accent, "Монетка Удачи или Cash Hunt — призы до ×50+!"),
                ],
                &[
                    ("← / → / 1-5", "Выбор сектора (×1, ×2, ×5, ×10, БОНУС)"),
                    ("↑ / ↓", "Размер фишки (10–500 ₽)"),
                    ("Enter / Space", "Добавить фишку / Крутить колесо"),
                    ("X", "Очистить ставки"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: CRAZY WHEEL SHOW",
                &[
                    "Колесо состоит из 54 секторов: ×1 (21), ×2 (13), ×5 (7), ×10 (4), БОНУС (9).",
                    "Во время вращения Top Slot выбирает случайный сектор и множитель ×2..×25.",
                    "Если Top Slot совпал с выпавшим сектором — выплата умножается!",
                    "Выпал БОНУС (при твоей ставке на [5] БОНУС) — запускается мини-игра:",
                    "  • Монетка Удачи (выбор стороны, угадал — ещё +25% к множителю!)",
                    "  • Cash Hunt (выстрел по 1 из 9 скрытых целей с иксами до ×50+!).",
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
