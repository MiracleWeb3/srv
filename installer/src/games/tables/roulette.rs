//! European Roulette — 64-bit HD mahogany & brass 37-pocket wheel with studio spotlight,
//! crisp Russian European betting layout, 3D chip markers, pulsing golden winning glow,
//! Hot/Cold tracker, rich chip piles & La Partage!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::{draw_chip_stack_px, draw_wheel_px};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    draw_mini_chip_hd, draw_signature_table, fmt_rub, stage_bounds, CASINO_BLACK, CASINO_GREEN,
    CASINO_RED, CHIP_STEPS, GOLD_TRIM, WOOD_RAIL,
};
use crate::term::Key;
use std::f32::consts::TAU;

const EU_WHEEL: [u8; 37] = [
    0, 32, 15, 19, 4, 21, 2, 25, 17, 34, 6, 27, 13, 36, 11, 30, 8, 23, 10, 5, 24, 16, 33, 1, 20,
    14, 31, 9, 22, 18, 29, 7, 28, 12, 35, 3, 26,
];

const SPOT_RED: usize = 37;
const SPOT_BLACK: usize = 38;
const SPOT_EVEN: usize = 39;
const SPOT_ODD: usize = 40;
const SPOT_D1: usize = 41;
const SPOT_D2: usize = 42;
const SPOT_D3: usize = 43;

fn is_red_num(n: u8) -> bool {
    matches!(
        n,
        1 | 3 | 5 | 7 | 9 | 12 | 14 | 16 | 18 | 19 | 21 | 23 | 25 | 27 | 30 | 32 | 34 | 36
    )
}

fn num_color(n: u8) -> Rgb {
    if n == 0 {
        CASINO_GREEN
    } else if is_red_num(n) {
        CASINO_RED
    } else {
        CASINO_BLACK
    }
}

fn spot_label(spot: usize) -> String {
    match spot {
        0 => "ЗЕРО 0 (35:1)".into(),
        1..=36 => format!("Число {} (35:1)", spot),
        SPOT_RED => "КРАСНОЕ (1:1)".into(),
        SPOT_BLACK => "ЧЁРНОЕ (1:1)".into(),
        SPOT_EVEN => "ЧЁТ (1:1)".into(),
        SPOT_ODD => "НЕЧЁТ (1:1)".into(),
        SPOT_D1 => "1-12 (2:1)".into(),
        SPOT_D2 => "13-24 (2:1)".into(),
        SPOT_D3 => "25-36 (2:1)".into(),
        _ => "Ставка".into(),
    }
}

pub fn create_roulette(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(RouletteGame::new(w, h))
}

struct RouletteGame {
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
    bets: [i64; 44],
    last_bets: [i64; 44],

    // Cursor: row 0..1 = 4 outside bets each; row 2..4 = 3x12 number grid
    cur_row: usize,
    cur_col: usize,

    // Wheel & ball physics
    sector_colors: [Rgb; 37],
    wheel_angle: f32,
    wheel_vel: f32,
    spinning: bool,
    spin_t: f32,
    spin_dur: f32,
    target_idx: usize,
    ball_rel_start: f32,
    ball_rel_angle: f32,
    ball_radius: f32,
    ball_settled: bool,
    last_tick_sec: usize,

    last_win_num: Option<u8>,
    win_flash_t: f32,
    banner: String,
    banner_col: Rgb,
    history: Vec<u8>,
    spin_counts: [u16; 37],
    since_hit: [u16; 37],

    particles: ParticlePool,
    popups: PopupManager,
}

impl RouletteGame {
    fn new(w: usize, h: usize) -> Self {
        let mut sector_colors = [CASINO_BLACK; 37];
        for (i, &num) in EU_WHEEL.iter().enumerate() {
            sector_colors[i] = num_color(num);
        }
        let seed_hist: &[u8] = &[17, 32, 0, 17, 23, 14, 32, 8, 23, 17, 5, 29];
        let mut spin_counts = [0u16; 37];
        let mut since_hit = [14u16; 37];
        for (age, &num) in seed_hist.iter().enumerate() {
            let n = (num as usize).min(36);
            spin_counts[n] += 1;
            if (age as u16) < since_hit[n] {
                since_hit[n] = age as u16;
            }
        }
        // Subtle deterministic variance for untouched cold numbers
        for n in 0..37 {
            if spin_counts[n] == 0 {
                since_hit[n] = 18 + ((n * 7 + 3) % 19) as u16;
            }
        }

        let th = THEMES[1]; // Monte Carlo default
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
            bets: [0; 44],
            last_bets: [0; 44],
            cur_row: 0,
            cur_col: 0,
            sector_colors,
            wheel_angle: 0.0,
            wheel_vel: 0.36,
            spinning: false,
            spin_t: 0.0,
            spin_dur: 2.5,
            target_idx: 0,
            ball_rel_start: 0.0,
            ball_rel_angle: 0.5 * TAU / 37.0,
            ball_radius: 0.68,
            ball_settled: true,
            last_tick_sec: 0,
            last_win_num: None,
            win_flash_t: 0.0,
            banner: "Выбери сектор стрелками, поставь фишку [Enter] или крути сразу [Space]".into(),
            banner_col: th.gold,
            history: seed_hist.iter().copied().take(8).collect(),
            spin_counts,
            since_hit,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn total_bet(&self) -> i64 {
        self.bets.iter().sum()
    }

    fn current_spot(&self) -> usize {
        match self.cur_row {
            0 => match self.cur_col.min(3) {
                0 => SPOT_RED,
                1 => SPOT_BLACK,
                2 => SPOT_EVEN,
                _ => SPOT_ODD,
            },
            1 => match self.cur_col.min(3) {
                0 => SPOT_D1,
                1 => SPOT_D2,
                2 => SPOT_D3,
                _ => 0, // ЗЕРО 0
            },
            2 => (self.cur_col.min(11) + 1) * 3,
            3 => (self.cur_col.min(11) + 1) * 3 - 1,
            _ => (self.cur_col.min(11) + 1) * 3 - 2,
        }
    }

    fn chip_val(&self) -> i64 {
        CHIP_STEPS[self.chip_idx]
    }

    fn hot_cold_numbers(&self) -> ([u8; 3], [u8; 3]) {
        let mut nums: [u8; 37] = core::array::from_fn(|i| i as u8);
        nums.sort_by(|&a, &b| {
            self.spin_counts[b as usize]
                .cmp(&self.spin_counts[a as usize])
                .then_with(|| self.since_hit[a as usize].cmp(&self.since_hit[b as usize]))
        });
        let hot = [nums[0], nums[1], nums[2]];

        nums.sort_by(|&a, &b| {
            self.spin_counts[a as usize]
                .cmp(&self.spin_counts[b as usize])
                .then_with(|| self.since_hit[b as usize].cmp(&self.since_hit[a as usize]))
        });
        let cold = [nums[0], nums[1], nums[2]];
        (hot, cold)
    }

    fn place_chip_on_cursor(&mut self, sfx: &mut Sfx) -> bool {
        if self.spinning || self.bankroll <= 0 {
            return false;
        }
        let stake = self.chip_val().min(self.bankroll);
        if stake <= 0 {
            return false;
        }
        let spot = self.current_spot();
        self.bankroll -= stake;
        self.bets[spot] += stake;
        self.banner = format!(
            "Фишка {} на {} · Всего на столе: {}",
            fmt_rub(stake),
            spot_label(spot),
            fmt_rub(self.total_bet())
        );
        self.banner_col = self.theme.gold;
        sfx.play(SfxKind::Chip);
        true
    }

    fn clear_bets(&mut self, sfx: &mut Sfx) {
        if self.spinning {
            return;
        }
        let tot = self.total_bet();
        if tot > 0 {
            self.bankroll += tot;
            self.bets = [0; 44];
            self.banner = "Все фишки возвращены в банк · Выбери новую ставку".into();
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Select);
        }
    }

    fn repeat_last_bets(&mut self, sfx: &mut Sfx) {
        if self.spinning || self.total_bet() > 0 {
            return;
        }
        let need: i64 = self.last_bets.iter().sum();
        if need <= 0 {
            return;
        }
        if self.bankroll >= need {
            self.bankroll -= need;
            self.bets = self.last_bets;
            self.banner = format!("Повторены прошлые ставки: {}", fmt_rub(need));
            self.banner_col = self.theme.gold;
            sfx.play(SfxKind::Chip);
        } else if self.bankroll > 0 {
            if let Some((idx, _)) = self
                .last_bets
                .iter()
                .enumerate()
                .max_by_key(|&(_, v)| *v)
            {
                let stake = self.bankroll;
                self.bankroll = 0;
                self.bets[idx] = stake;
                self.banner = format!("Ва-банк {} на {}", fmt_rub(stake), spot_label(idx));
                self.banner_col = self.theme.warn;
                sfx.play(SfxKind::Chip);
            }
        }
    }

    fn start_spin(&mut self, sfx: &mut Sfx) {
        if self.spinning {
            if self.spin_t < self.spin_dur * 0.85 {
                self.spin_t = self.spin_dur * 0.85;
            }
            return;
        }
        if self.total_bet() == 0 {
            if !self.place_chip_on_cursor(sfx) {
                self.banner = "Банк пуст — нажми [R] для пополнения 1 000 ₽!".into();
                self.banner_col = self.theme.bad;
                sfx.play(SfxKind::Hit);
                return;
            }
        }
        self.last_bets = self.bets;
        self.target_idx = self.rng.range_usize(0, 37);
        let target_local = (self.target_idx as f32 + 0.5) * TAU / 37.0;
        let extra_turns = self.rng.range_i32(4, 6) as f32;
        self.ball_rel_start = target_local - extra_turns * TAU;
        self.ball_rel_angle = self.ball_rel_start;
        self.ball_radius = 0.90;
        self.ball_settled = true;
        self.spinning = true;
        self.spin_t = 0.0;
        self.spin_dur = 2.45;
        self.wheel_vel = 3.1;
        self.win_flash_t = 0.0;
        self.banner = format!(
            "Шарик запущен! На кону {} · Ставки сделаны!",
            fmt_rub(self.total_bet())
        );
        self.banner_col = self.theme.accent;
        sfx.play(SfxKind::Confirm);
    }

    fn resolve_spin(&mut self, sfx: &mut Sfx) {
        self.spinning = false;
        let win_num = EU_WHEEL[self.target_idx];
        self.last_win_num = Some(win_num);
        self.win_flash_t = 3.2;

        self.history.insert(0, win_num);
        if self.history.len() > 16 {
            self.history.pop();
        }
        for v in &mut self.since_hit {
            *v = v.saturating_add(1);
        }
        let wn = (win_num as usize).min(36);
        self.spin_counts[wn] = self.spin_counts[wn].saturating_add(1);
        self.since_hit[wn] = 0;

        let staked = self.total_bet();
        let mut payout: i64 = 0;
        let mut la_partage_refund: i64 = 0;

        payout += self.bets[win_num as usize] * 36;

        if win_num == 0 {
            for &sp in &[SPOT_RED, SPOT_BLACK, SPOT_EVEN, SPOT_ODD] {
                if self.bets[sp] > 0 {
                    la_partage_refund += (self.bets[sp] + 1) / 2;
                }
            }
            payout += la_partage_refund;
        } else {
            if is_red_num(win_num) {
                payout += self.bets[SPOT_RED] * 2;
            } else {
                payout += self.bets[SPOT_BLACK] * 2;
            }
            if win_num % 2 == 0 {
                payout += self.bets[SPOT_EVEN] * 2;
            } else {
                payout += self.bets[SPOT_ODD] * 2;
            }
            if win_num <= 12 {
                payout += self.bets[SPOT_D1] * 3;
            } else if win_num <= 24 {
                payout += self.bets[SPOT_D2] * 3;
            } else {
                payout += self.bets[SPOT_D3] * 3;
            }
        }

        self.bankroll += payout;
        if self.bankroll > self.best {
            self.best = self.bankroll;
        }
        self.bets = [0; 44];

        let col_ru = if win_num == 0 {
            "ЗЕРО"
        } else if is_red_num(win_num) {
            "КРАСНОЕ"
        } else {
            "ЧЁРНОЕ"
        };

        let left_cx = ((self.w * 42 / 100).clamp(28, 114) / 2) as f32;
        let mid_py = self.h as f32;
        if payout > staked {
            let profit = payout - staked;
            self.banner = format!(
                "Выпало {} ({})! Победа: +{} (возврат {})",
                win_num,
                col_ru,
                fmt_rub(profit),
                fmt_rub(payout)
            );
            self.banner_col = self.theme.good;
            self.particles.burst(
                &mut self.rng,
                left_cx,
                mid_py,
                38,
                40.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.popups.push(
                left_cx,
                (self.h / 2) as f32,
                format!("+{}", fmt_rub(profit)),
                self.theme.bg,
                self.theme.good,
            );
            sfx.play(SfxKind::Win);
        } else if la_partage_refund > 0 {
            self.banner = format!(
                "Выпало 0 (ЗЕРО)! La Partage вернул {} (50% равных ставок)",
                fmt_rub(la_partage_refund)
            );
            self.banner_col = self.theme.warn;
            self.popups.push(
                left_cx,
                (self.h / 2) as f32,
                format!("La Partage +{}", fmt_rub(la_partage_refund)),
                self.theme.bg,
                self.theme.warn,
            );
            sfx.play(SfxKind::Coin);
        } else if payout > 0 {
            self.banner = format!(
                "Выпало {} ({}) · Возврат {} (итог {})",
                win_num,
                col_ru,
                fmt_rub(payout),
                fmt_rub(payout - staked)
            );
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Coin);
        } else if self.bankroll == 0 {
            self.banner = format!(
                "Выпало {} ({}) · Банк пуст — жми [R] для 1 000 ₽!",
                win_num, col_ru
            );
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else {
            self.banner = format!(
                "Выпало {} ({}) · Мимо — [Z] Повтор или новая ставка!",
                win_num, col_ru
            );
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill_or_reset(&mut self, sfx: &mut Sfx) {
        if self.spinning {
            return;
        }
        self.bets = [0; 44];
        self.bankroll = 1_000;
        self.banner = "Банк пополнен: 1 000 ₽ · Удачной игры!".into();
        self.banner_col = self.theme.good;
        self.particles.burst(
            &mut self.rng,
            (self.w / 2) as f32,
            (self.h / 2) as f32,
            24,
            30.0,
            self.theme.gold,
            self.theme.accent,
            18.0,
        );
        sfx.play(SfxKind::Coin);
    }

    fn is_spot_winner(&self, spot: usize) -> bool {
        let Some(n) = self.last_win_num else {
            return false;
        };
        if self.spinning {
            return false;
        }
        match spot {
            0..=36 => n as usize == spot,
            SPOT_RED => n != 0 && is_red_num(n),
            SPOT_BLACK => n != 0 && !is_red_num(n),
            SPOT_EVEN => n != 0 && n % 2 == 0,
            SPOT_ODD => n != 0 && n % 2 == 1,
            SPOT_D1 => (1..=12).contains(&n),
            SPOT_D2 => (13..=24).contains(&n),
            SPOT_D3 => (25..=36).contains(&n),
            _ => false,
        }
    }
}

impl Game for RouletteGame {
    fn title(&self) -> &str {
        "European Roulette"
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
                if !self.spinning {
                    let cols = if self.cur_row < 2 { 4 } else { 12 };
                    self.cur_col = (self.cur_col + cols - 1) % cols;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.spinning {
                    let cols = if self.cur_row < 2 { 4 } else { 12 };
                    self.cur_col = (self.cur_col + 1) % cols;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.spinning {
                    let prev_row = self.cur_row;
                    self.cur_row = (self.cur_row + 4) % 5;
                    if prev_row == 2 && self.cur_row == 1 {
                        self.cur_col = (self.cur_col / 3).min(3);
                    } else if prev_row == 0 && self.cur_row == 4 {
                        self.cur_col = (self.cur_col * 3 + 1).min(11);
                    }
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.spinning {
                    let prev_row = self.cur_row;
                    self.cur_row = (self.cur_row + 1) % 5;
                    if prev_row == 1 && self.cur_row == 2 {
                        self.cur_col = (self.cur_col * 3 + 1).min(11);
                    } else if prev_row == 4 && self.cur_row == 0 {
                        self.cur_col = (self.cur_col / 3).min(3);
                    }
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=6).contains(&d) => {
                self.chip_idx = (d - 1) as usize;
                sfx.play(SfxKind::Select);
            }
            Key::Enter => {
                self.place_chip_on_cursor(sfx);
            }
            Key::Action => {
                if self.total_bet() == 0 && self.last_bets.iter().sum::<i64>() > 0 {
                    self.repeat_last_bets(sfx);
                } else {
                    self.place_chip_on_cursor(sfx);
                }
            }
            Key::Alt => self.clear_bets(sfx),
            Key::Space => self.start_spin(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        if self.win_flash_t > 0.0 {
            self.win_flash_t = (self.win_flash_t - dt).max(0.0);
        }
        self.particles.step(dt);
        self.popups.step(dt);

        if self.spinning {
            self.spin_t += dt;
            let p = (self.spin_t / self.spin_dur).clamp(0.0, 1.0);
            self.wheel_vel = 3.1 * (1.0 - p * 0.84);
            self.wheel_angle = (self.wheel_angle + self.wheel_vel * dt).rem_euclid(TAU);

            let ease = 1.0 - (1.0 - p).powi(3);
            let target_local = (self.target_idx as f32 + 0.5) * TAU / 37.0;
            self.ball_rel_angle =
                self.ball_rel_start + (target_local - self.ball_rel_start) * ease;

            // Realistic ball spiral drop + fret bounce
            self.ball_radius = if p < 0.62 {
                0.89
            } else if p < 0.90 {
                let q = (p - 0.62) / 0.28;
                let bounce = (q * std::f32::consts::PI * 3.0).sin().abs() * 0.045 * (1.0 - q);
                0.89 - 0.21 * q + bounce
            } else {
                0.68
            };

            let cur_sec = ((self.ball_rel_angle.rem_euclid(TAU) / TAU) * 37.0) as usize % 37;
            if cur_sec != self.last_tick_sec {
                self.last_tick_sec = cur_sec;
                if p > 0.35 && p < 0.94 {
                    sfx.play(SfxKind::Select);
                }
            }

            if p >= 1.0 {
                self.ball_rel_angle = target_local;
                self.ball_radius = 0.68;
                self.resolve_spin(sfx);
            }
        } else {
            self.wheel_vel = 0.34;
            self.wheel_angle = (self.wheel_angle + self.wheel_vel * dt).rem_euclid(TAU);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;
        let win_pulse = 0.5 + 0.5 * (self.t * 5.2).sin();

        draw_signature_table(
            canvas,
            th,
            rgb(16, 56, 40),
            rgb(8, 25, 19),
            WOOD_RAIL,
        );

        let last_str = match self.last_win_num {
            Some(n) => format!("{}", n),
            None => "—".into(),
        };
        let last_col = self
            .last_win_num
            .map(num_color)
            .map(|c| if c == CASINO_BLACK { th.text } else { c })
            .unwrap_or(th.muted);
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            ("НА КОНУ:", fmt_rub(self.total_bet()), th.accent2),
            ("ФИШКА:", fmt_rub(self.chip_val()), th.text),
            ("ВЫПАЛО:", last_str, last_col),
        ];
        draw_top_stats(canvas, th, "EUROPEAN ROULETTE", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let (stage_top, stage_bot) = stage_bounds(h);
        let stage_h = stage_bot - stage_top;

        // --- LEFT STAGE: 64-BIT HD WHEEL WITH OVERHEAD STUDIO SPOTLIGHT + HOT/COLD + HISTORY ---
        let left_w = ((w * 42) / 100).clamp(28, 114);
        let show_hot_cold = stage_h >= 18 && left_w >= 34;
        let hist_row = stage_bot.saturating_sub(2);
        let hot_row = hist_row.saturating_sub(usize::from(show_hot_cold) * 2);
        let wheel_bot_row = if show_hot_cold { hot_row } else { hist_row };
        let wheel_rows = wheel_bot_row.saturating_sub(stage_top).max(8);
        let wheel_ph = (wheel_rows * 2) as i32;

        // Zoomed-out balanced wheel radius with breathing room for overhead spotlight & pointer
        let ry_by_h = ((wheel_ph as f32) * 0.40).round() as i32;
        let ry_by_w = (((left_w as i32 - 8).max(16) as f32) / 2.25).floor() as i32;
        let ry = ry_by_h.min(ry_by_w).clamp(9, 44);
        let wheel_cx = (left_w / 2) as i32;
        let wheel_cy = (stage_top * 2) as i32 + wheel_ph / 2 + 1;
        let wheel_hcx = wheel_cx * 2 + 1;

        // Overhead studio spotlight beam illuminating the mahogany & brass wheel
        let spot_col = if !self.spinning && self.win_flash_t > 0.0 {
            rgb(252, 214, 104)
        } else {
            rgb(248, 220, 142)
        };
        let spot_str = if !self.spinning && self.win_flash_t > 0.0 {
            0.24 + 0.14 * win_pulse
        } else {
            0.20
        };
        canvas.radial_glow_hd(
            wheel_hcx,
            (wheel_cy - ry / 2).max((stage_top * 2) as i32 + 2),
            (ry * 22) / 10,
            (ry * 11) / 10,
            spot_col,
            spot_str,
        );

        let ball_opt = if self.ball_settled {
            Some((self.wheel_angle + self.ball_rel_angle, self.ball_radius))
        } else {
            None
        };
        let (hub_lbl, hub_bg) = if self.spinning {
            let live_sec = ((self.ball_rel_angle.rem_euclid(TAU) / TAU) * 37.0) as usize % 37;
            let num = EU_WHEEL[live_sec];
            (format!("{:2}", num), num_color(num))
        } else if let Some(n) = self.last_win_num {
            (format!("{:2}", n), num_color(n))
        } else {
            ("EU".into(), CASINO_GREEN)
        };

        draw_wheel_px(
            canvas,
            wheel_cx,
            wheel_cy,
            ry,
            &self.sector_colors,
            self.wheel_angle,
            ball_opt,
            &hub_lbl,
            hub_bg,
        );

        // Big sculpted winning number badge above wheel when tall
        if !self.spinning && stage_h >= 34 {
            if let Some(n) = self.last_win_num {
                let top_c = if n == 0 {
                    th.good
                } else if is_red_num(n) {
                    rgb(248, 122, 132)
                } else {
                    th.text
                };
                let label = format!("{}", n);
                let by = (stage_top * 2 + 1) as i32;
                if wheel_cy - ry - 4 > by + 8 {
                    draw_big_centered(
                        canvas,
                        wheel_cx,
                        by,
                        &label,
                        1,
                        1,
                        top_c,
                        scale_rgb(top_c, 0.72),
                        true,
                    );
                }
            }
        }

        // Hot / Cold number tracker right below wheel
        if show_hot_cold && hot_row < hist_row {
            let (hot, cold) = self.hot_cold_numbers();
            let mut tx = 3usize;
            canvas.put_text(tx, hot_row, "HOT:", rgb(248, 146, 92), None, true);
            tx += 5;
            for &num in &hot {
                let s = format!("{}", num);
                let pw = s.chars().count() + 2;
                if tx + pw + 1 >= left_w {
                    break;
                }
                canvas.put_pill(tx, hot_row, &s, rgb(250, 246, 238), num_color(num), true);
                tx += pw + 1;
            }
            if tx + 14 < left_w {
                tx += 2;
                canvas.put_text(tx, hot_row, "COLD:", rgb(124, 206, 246), None, true);
                tx += 6;
                for &num in &cold {
                    let s = format!("{}", num);
                    let pw = s.chars().count() + 2;
                    if tx + pw + 1 >= left_w {
                        break;
                    }
                    let bg = lerp_rgb(num_color(num), rgb(46, 78, 114), 0.35);
                    canvas.put_pill(tx, hot_row, &s, rgb(232, 244, 252), bg, false);
                    tx += pw + 1;
                }
            }
        }

        // Recent color history strip under wheel
        if hist_row < stage_bot {
            let label = "ИСТОРИЯ: ";
            let mut hx = 3usize;
            if left_w > 24 {
                canvas.put_text(hx, hist_row, label, th.muted, None, false);
                hx += label.chars().count();
            }
            for &num in &self.history {
                let s = format!("{}", num);
                let pill_w = s.chars().count() + 2;
                if hx + pill_w + 1 >= left_w {
                    break;
                }
                let bg = num_color(num);
                canvas.put_pill(hx, hist_row, &s, rgb(246, 244, 236), bg, true);
                hx += pill_w + 1;
            }
        }

        // --- RIGHT STAGE: INTERACTIVE EUROPEAN BETTING LAYOUT + 3D CHIP MARKERS + WIN GLOW ---
        let rx = left_w + 1;
        let rw = w.saturating_sub(rx + 2);
        if rw >= 26 {
            let gap = 1usize;
            let out_w = (rw.saturating_sub(gap * 3)) / 4;
            let out_h = if stage_h >= 46 {
                6
            } else if stage_h >= 34 {
                5
            } else if stage_h >= 22 {
                4
            } else {
                3
            };

            let outside_rows: [[(usize, &str, &str, Rgb); 4]; 2] = [
                [
                    (SPOT_RED, "КРАСНОЕ", "1:1", CASINO_RED),
                    (SPOT_BLACK, "ЧЁРНОЕ", "1:1", CASINO_BLACK),
                    (SPOT_EVEN, "ЧЁТ", "1:1", rgb(46, 74, 96)),
                    (SPOT_ODD, "НЕЧЁТ", "1:1", rgb(68, 56, 94)),
                ],
                [
                    (SPOT_D1, "1-12", "2:1", rgb(44, 88, 66)),
                    (SPOT_D2, "13-24", "2:1", rgb(44, 88, 66)),
                    (SPOT_D3, "25-36", "2:1", rgb(44, 88, 66)),
                    (0, "ЗЕРО 0", "35:1", CASINO_GREEN),
                ],
            ];

            for (r_idx, row_items) in outside_rows.iter().enumerate() {
                let cy = stage_top + r_idx * (out_h + 1);
                for (c_idx, &(spot, name, odds, base_col)) in row_items.iter().enumerate() {
                    let cx = rx + c_idx * (out_w + gap);
                    let focused = self.cur_row == r_idx && self.cur_col == c_idx;
                    let winner = self.is_spot_winner(spot);
                    let staked = self.bets[spot];
                    let bg = if winner {
                        lerp_rgb(base_col, th.gold, 0.28 + 0.16 * win_pulse)
                    } else if focused {
                        lerp_rgb(base_col, th.accent, 0.24)
                    } else {
                        lerp_rgb(base_col, th.panel, 0.22)
                    };
                    let bdr = if focused {
                        th.gold
                    } else if winner {
                        lerp_rgb(th.gold, rgb(255, 250, 214), win_pulse)
                    } else if staked > 0 {
                        th.accent
                    } else {
                        th.border
                    };
                    if focused || winner {
                        canvas.draw_focus_panel(cx, cy, out_w, out_h, bg, bdr);
                    } else {
                        canvas.draw_panel(cx, cy, out_w, out_h, bg, bdr, None, false);
                    }

                    // Pulsing golden glow on winning outside bet cell
                    if winner {
                        canvas.radial_glow_hd(
                            ((cx + out_w / 2) * 2) as i32,
                            ((cy + out_h / 2) * 2) as i32,
                            (out_w as i32).max(8),
                            (out_h as i32).max(4),
                            rgb(252, 214, 102),
                            0.18 + 0.14 * win_pulse,
                        );
                    }

                    if out_h >= 4 {
                        let mid = cy + out_h / 2;
                        canvas.put_text_centered(
                            cx + 1,
                            out_w.saturating_sub(2),
                            mid.saturating_sub(1),
                            name,
                            th.text,
                            Some(bg),
                            true,
                        );
                        let sub = if staked > 0 {
                            format!("{} · {}", odds, fmt_rub(staked))
                        } else {
                            format!("({})", odds)
                        };
                        let sub_col = if staked > 0 { th.gold } else { th.muted };
                        canvas.put_text_centered(
                            cx + 1,
                            out_w.saturating_sub(2),
                            mid,
                            &sub,
                            sub_col,
                            Some(bg),
                            staked > 0,
                        );
                    } else {
                        let line = if staked > 0 {
                            format!("{} {}", name, fmt_num(staked))
                        } else {
                            format!("{} {}", name, odds)
                        };
                        canvas.put_text_centered(
                            cx + 1,
                            out_w.saturating_sub(2),
                            cy + 1,
                            &line,
                            if staked > 0 { th.gold } else { th.text },
                            Some(bg),
                            true,
                        );
                    }

                    // 3D HD chip marker placed right onto bet cell!
                    if staked > 0 && out_w >= 11 && out_h >= 4 {
                        draw_mini_chip_hd(
                            canvas,
                            ((cx + out_w - 4) * 2) as i32,
                            ((cy + 1) * 2 + 1) as i32,
                            staked,
                        );
                    }
                }
            }

            // 3 × 12 Numbered Straight-Up Grid (1..36, 35:1)
            let grid_top = stage_top + 2 * (out_h + 1) + usize::from(stage_h >= 28);
            let bottom_reserve = if stage_h >= 28 { 5 } else { 3 };
            let rem_h = stage_bot.saturating_sub(grid_top + bottom_reserve);
            let cell_w = (rw / 12).clamp(3, 12);
            let grid_w = cell_w * 12;
            let gx0 = rx + rw.saturating_sub(grid_w) / 2;
            let cell_h = if rem_h >= 21 {
                6
            } else if rem_h >= 16 {
                5
            } else if rem_h >= 12 {
                4
            } else if rem_h >= 9 {
                3
            } else if rem_h >= 6 {
                2
            } else {
                1
            };

            if stage_h >= 24 && grid_top > 0 {
                canvas.put_text(
                    gx0,
                    grid_top - 1,
                    "ЧИСЛА 1-36 (35:1) — наведи стрелками и поставь фишку [Enter]",
                    th.muted,
                    None,
                    false,
                );
            }

            for gr in 0..3usize {
                let row_y = grid_top + gr * cell_h;
                if row_y + cell_h > stage_bot.saturating_sub(2) {
                    break;
                }
                for gc in 0..12usize {
                    let num = ((gc + 1) * 3 - gr) as u8;
                    let spot = num as usize;
                    let cx = gx0 + gc * cell_w;
                    let focused = self.cur_row == 2 + gr && self.cur_col == gc;
                    let winner = self.is_spot_winner(spot);
                    let staked = self.bets[spot];
                    let base = num_color(num);
                    let bg = if winner {
                        lerp_rgb(base, th.gold, 0.36 + 0.22 * win_pulse)
                    } else if focused {
                        lerp_rgb(base, th.accent, 0.35)
                    } else {
                        base
                    };
                    let fg = if winner || focused { rgb(252, 248, 236) } else { th.text };

                    if cell_h >= 3 && cell_w >= 5 {
                        let bdr = if focused {
                            th.gold
                        } else if winner {
                            lerp_rgb(th.gold, rgb(255, 252, 224), win_pulse)
                        } else if staked > 0 {
                            th.accent
                        } else {
                            scale_rgb(th.border, 0.72)
                        };
                        if focused || winner {
                            canvas.draw_focus_panel(cx, row_y, cell_w, cell_h, bg, bdr);
                        } else {
                            canvas.draw_panel(cx, row_y, cell_w, cell_h, bg, bdr, None, false);
                        }

                        // Pulsing golden beacon glow on exact winning number cell!
                        if winner {
                            canvas.radial_glow_hd(
                                ((cx + cell_w / 2) * 2) as i32,
                                ((row_y + cell_h / 2) * 2) as i32,
                                (cell_w as i32 * 2).max(10),
                                (cell_h as i32 * 2).max(6),
                                rgb(255, 218, 104),
                                0.30 + 0.22 * win_pulse,
                            );
                        }

                        let lbl = if staked > 0 && cell_h == 3 {
                            format!("{}●", num)
                        } else {
                            format!("{}", num)
                        };
                        let num_r = if cell_h >= 5 {
                            row_y + cell_h / 2 - 1
                        } else {
                            row_y + 1
                        };
                        canvas.put_text_centered(
                            cx + 1,
                            cell_w.saturating_sub(2),
                            num_r,
                            &lbl,
                            fg,
                            Some(bg),
                            true,
                        );
                        if cell_h >= 4 && staked > 0 {
                            let s = fmt_num(staked);
                            canvas.put_text_centered(
                                cx + 1,
                                cell_w.saturating_sub(2),
                                num_r + 1,
                                &s,
                                th.gold,
                                Some(bg),
                                true,
                            );
                        }
                        if staked > 0 && cell_w >= 7 && cell_h >= 5 {
                            draw_mini_chip_hd(
                                canvas,
                                ((cx + cell_w - 3) * 2) as i32,
                                ((row_y + 1) * 2 + 1) as i32,
                                staked,
                            );
                        }
                    } else {
                        canvas.fill_cell_rect(cx, row_y, cell_w, cell_h, bg);
                        let lbl = if staked > 0 {
                            format!("{}*", num)
                        } else if focused {
                            format!("[{}]", num)
                        } else {
                            format!("{}", num)
                        };
                        canvas.put_text_centered(
                            cx,
                            cell_w,
                            row_y,
                            &lbl,
                            if focused || staked > 0 { th.gold } else { fg },
                            Some(bg),
                            focused || winner || staked > 0,
                        );
                    }
                }
            }

            // Bottom Right: Chip nominal selector [1-6] + rich 3D chip stack pile + La Partage note
            let chip_row = stage_bot.saturating_sub(2);
            if chip_row >= grid_top + 3 * cell_h {
                let mut cx = gx0;
                canvas.put_text(cx, chip_row, "Фишки:", th.muted, None, false);
                cx += 7;
                for (i, &val) in CHIP_STEPS.iter().enumerate() {
                    let s = format!("[{}]{}", i + 1, val);
                    if cx + s.chars().count() + 3 > rx + rw {
                        break;
                    }
                    let sel = i == self.chip_idx;
                    let used = canvas.put_pill(
                        cx,
                        chip_row,
                        &s,
                        if sel { th.bg } else { th.text },
                        if sel { th.gold } else { th.panel },
                        sel,
                    );
                    cx += used + 1;
                }

                // Rich 3D stacked casino chip pile showing active stake or bankroll tray
                if stage_h >= 24 && rw >= 48 {
                    let pile_amt = if self.total_bet() > 0 {
                        self.total_bet()
                    } else {
                        self.bankroll
                    };
                    if pile_amt > 0 {
                        let stack_cx = (rx + rw).saturating_sub(24) as i32;
                        let stack_y = (chip_row * 2).saturating_sub(2) as i32;
                        if stack_cx > (gx0 + 30) as i32 {
                            let lbl = if self.total_bet() > 0 {
                                format!("КОН {}", fmt_rub(self.total_bet()))
                            } else {
                                format!("БАНК {}", fmt_rub(self.bankroll))
                            };
                            draw_chip_stack_px(canvas, stack_cx, stack_y, pile_amt, &lbl);
                        }
                    }
                }

                if chip_row > grid_top + 3 * cell_h + 1 && rw >= 44 {
                    canvas.put_text_clipped(
                        gx0,
                        chip_row - 1,
                        rw.saturating_sub(30),
                        "La Partage: при выпадении 0 возвращается 50% равных ставок",
                        GOLD_TRIM,
                        None,
                        false,
                    );
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action buttons
        let compact = w < 100;
        let can_repeat = !self.spinning
            && self.total_bet() == 0
            && self.last_bets.iter().sum::<i64>() > 0
            && self.bankroll > 0;
        if self.bankroll == 0 && self.total_bet() == 0 && !self.spinning {
            let btns = [ActionBtn::primary("R", "Новые 1 000 ₽", th.good)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.spinning {
            let btns = [ActionBtn::normal("Space", "Ускорить шарик", th.accent)];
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
            } else if can_repeat {
                btns.push(ActionBtn::normal("Z", "Повтор", th.accent2));
            }
            if !compact {
                btns.push(ActionBtn::normal("1-6", "Номинал", th.accent));
            }
            draw_action_buttons(canvas, th, &btns);
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "EUROPEAN ROULETTE",
                "Угадай цвет, дюжину или точное число (35:1) на европейском колесе!",
                &[
                    ("1:1", CASINO_RED, "Красное, Чёрное, Чёт, Нечёт — возврат 50% на Зеро"),
                    ("2:1", CASINO_GREEN, "Дюжины 1-12, 13-24, 25-36 — тройная выплата"),
                    ("35:1", th.gold, "Точное число 0–36 — главный куш стола!"),
                ],
                &[
                    ("←→↑↓", "Выбор ячейки на столе"),
                    ("Enter / 1-6", "Поставить фишку / выбрать номинал (10–500 ₽)"),
                    ("Space", "Запустить шарик (ставит и крутит сразу)"),
                    ("X / Z", "Очистить ставки / повторить прошлые"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: EUROPEAN ROULETTE",
                &[
                    "Европейское колесо: 37 секторов (0 зелёный, 18 красных, 18 чёрных).",
                    "Выплаты: Красное/Чёрное/Чёт/Нечёт = 1:1, Дюжины = 2:1, Число/Зеро = 35:1.",
                    "Правило La Partage: если выпал 0, половина равных ставок возвращается!",
                    "Под колесом — статистика HOT (частые) и COLD (давно не выпадали).",
                    "Управление: ←→↑↓ курсор · Enter фишка · 1-6 номинал · Space крутить.",
                    "X — убрать фишки · Z — повторить ставку · R — пополнить банк 1 000 ₽.",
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
