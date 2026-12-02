//! European Roulette — Giant 37-pocket anti-aliased wheel + crisp Russian betting table + La Partage.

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
    draw_signature_table, fmt_rub, CASINO_BLACK, CASINO_GREEN, CASINO_RED, CHIP_STEPS, GOLD_TRIM,
    WOOD_RAIL,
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
    banner: String,
    banner_col: Rgb,
    history: Vec<u8>,

    particles: ParticlePool,
    popups: PopupManager,
}

impl RouletteGame {
    fn new(w: usize, h: usize) -> Self {
        let mut sector_colors = [CASINO_BLACK; 37];
        for (i, &num) in EU_WHEEL.iter().enumerate() {
            sector_colors[i] = num_color(num);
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
            banner: "Выбери сектор стрелками, поставь фишку [Enter] или крути сразу [Space]".into(),
            banner_col: th.gold,
            history: vec![17, 32, 0, 8, 23, 14],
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
            // Put whatever remains on the biggest previous spot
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
            // Fast-forward remaining spin gently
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
        self.history.insert(0, win_num);
        if self.history.len() > 16 {
            self.history.pop();
        }

        let staked = self.total_bet();
        let mut payout: i64 = 0;
        let mut la_partage_refund: i64 = 0;

        // Straight up 0..=36 (35:1 => 36x total return)
        payout += self.bets[win_num as usize] * 36;

        if win_num == 0 {
            // La Partage: 50% returned on even-money outside bets!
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

        let left_cx = ((self.w * 43 / 100).clamp(28, 118) / 2) as f32;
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
                34,
                38.0,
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
            Key::Digit(d) if (1..=5).contains(&d) => {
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

            // Realistic ball spiral drop + subtle fret bounce
            self.ball_radius = if p < 0.62 {
                0.89
            } else if p < 0.90 {
                let q = (p - 0.62) / 0.28;
                let bounce = (q * std::f32::consts::PI * 3.0).sin().abs() * 0.045 * (1.0 - q);
                0.89 - 0.21 * q + bounce
            } else {
                0.68
            };

            let cur_sec =
                ((self.ball_rel_angle.rem_euclid(TAU) / TAU) * 37.0) as usize % 37;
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

        draw_signature_table(
            canvas,
            th,
            rgb(15, 50, 36),
            rgb(9, 26, 20),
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

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 6);
        let stage_h = stage_bot - stage_top;

        // --- LEFT STAGE: GIANT 37-POCKET WHEEL + HISTORY DOTS ---
        let left_w = ((w * 43) / 100).clamp(28, 120);
        let hist_row = stage_bot.saturating_sub(2);
        let wheel_rows = hist_row.saturating_sub(stage_top).max(8);
        let wheel_ph = (wheel_rows * 2) as i32;
        let ry_by_h = ((wheel_ph as f32) * 0.42).round() as i32;
        let ry_by_w = (((left_w as i32 - 6).max(16) as f32) / 2.2).floor() as i32;
        let ry = ry_by_h.min(ry_by_w).clamp(9, 48);
        let wheel_cx = (left_w / 2) as i32;
        let wheel_cy = (stage_top * 2) as i32 + wheel_ph / 2;

        let ball_opt = if self.ball_settled {
            Some((self.wheel_angle + self.ball_rel_angle, self.ball_radius))
        } else {
            None
        };
        let (hub_lbl, hub_bg) = if self.spinning {
            let live_sec =
                ((self.ball_rel_angle.rem_euclid(TAU) / TAU) * 37.0) as usize % 37;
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

        // Big sculpted winning number readout below/beside hub when tall
        if !self.spinning && stage_h >= 34 {
            if let Some(n) = self.last_win_num {
                let top_c = if n == 0 {
                    th.good
                } else if is_red_num(n) {
                    rgb(244, 112, 122)
                } else {
                    th.text
                };
                let label = format!("{}", n);
                let by = (stage_top * 2 + 1) as i32;
                if wheel_cy - ry - 4 > by + 8 {
                    draw_big_centered(canvas, wheel_cx, by, &label, 1, 1, top_c, scale_rgb(top_c, 0.72), true);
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

        // --- RIGHT STAGE: CLEAN RUSSIAN BETTING TABLE ---
        let rx = left_w + 1;
        let rw = w.saturating_sub(rx + 2);
        if rw >= 26 {
            let gap = 1usize;
            let out_w = (rw.saturating_sub(gap * 3)) / 4;
            let out_h = if stage_h >= 46 {
                7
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
                    (SPOT_D1, "1-12", "2:1", rgb(48, 86, 68)),
                    (SPOT_D2, "13-24", "2:1", rgb(48, 86, 68)),
                    (SPOT_D3, "25-36", "2:1", rgb(48, 86, 68)),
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
                        lerp_rgb(base_col, th.gold, 0.32)
                    } else if focused {
                        lerp_rgb(base_col, th.accent, 0.24)
                    } else {
                        lerp_rgb(base_col, th.panel, 0.25)
                    };
                    let bdr = if focused {
                        th.gold
                    } else if winner {
                        th.good
                    } else if staked > 0 {
                        th.accent
                    } else {
                        th.border
                    };
                    if focused {
                        canvas.draw_focus_panel(cx, cy, out_w, out_h, bg, bdr);
                    } else {
                        canvas.draw_panel(cx, cy, out_w, out_h, bg, bdr, None, false);
                    }

                    if out_h >= 4 {
                        let mid = cy + out_h / 2;
                        canvas.put_text_centered(cx + 1, out_w.saturating_sub(2), mid.saturating_sub(1), name, th.text, Some(bg), true);
                        let sub = if staked > 0 {
                            format!("{} · {}", odds, fmt_rub(staked))
                        } else {
                            format!("({})", odds)
                        };
                        let sub_col = if staked > 0 { th.gold } else { th.muted };
                        canvas.put_text_centered(cx + 1, out_w.saturating_sub(2), mid, &sub, sub_col, Some(bg), staked > 0);
                    } else {
                        let line = if staked > 0 {
                            format!("{} {}", name, fmt_num(staked))
                        } else {
                            format!("{} {}", name, odds)
                        };
                        canvas.put_text_centered(cx + 1, out_w.saturating_sub(2), cy + 1, &line, if staked > 0 { th.gold } else { th.text }, Some(bg), true);
                    }
                }
            }

            // 3 × 12 Numbered Straight-Up Grid (1..36, 35:1)
            let grid_top = stage_top + 2 * (out_h + 1) + usize::from(stage_h >= 28);
            let rem_h = stage_bot.saturating_sub(grid_top + 3);
            let cell_w = (rw / 12).clamp(3, 12);
            let grid_w = cell_w * 12;
            let gx0 = rx + rw.saturating_sub(grid_w) / 2;
            let cell_h = if rem_h >= 24 {
                6
            } else if rem_h >= 18 {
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
                    "ЧИСЛА 1-36 (35:1) — наведи стрелками и жми [Enter]",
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
                        lerp_rgb(base, th.gold, 0.45)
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
                            th.good
                        } else if staked > 0 {
                            th.accent
                        } else {
                            scale_rgb(th.border, 0.7)
                        };
                        if focused {
                            canvas.draw_focus_panel(cx, row_y, cell_w, cell_h, bg, bdr);
                        } else {
                            canvas.draw_panel(cx, row_y, cell_w, cell_h, bg, bdr, None, false);
                        }
                        let lbl = if staked > 0 && cell_h == 3 {
                            format!("{}●", num)
                        } else {
                            format!("{}", num)
                        };
                        let num_r = if cell_h >= 5 { row_y + cell_h / 2 - 1 } else { row_y + 1 };
                        canvas.put_text_centered(cx + 1, cell_w.saturating_sub(2), num_r, &lbl, fg, Some(bg), true);
                        if cell_h >= 4 && staked > 0 {
                            let s = format!("{}", fmt_num(staked));
                            canvas.put_text_centered(cx + 1, cell_w.saturating_sub(2), num_r + 1, &s, th.gold, Some(bg), true);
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

            // Bottom Right: Chip nominal selector + 3D chip stack + La Partage note
            let chip_row = stage_bot.saturating_sub(2);
            if chip_row >= grid_top + 3 * cell_h {
                let mut cx = gx0;
                canvas.put_text(cx, chip_row, "Фишки:", th.muted, None, false);
                cx += 7;
                for (i, &val) in CHIP_STEPS.iter().take(5).enumerate() {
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

                // 3D stacked chips showing total stake right above the bottom rail when tall
                if stage_h >= 28 && self.total_bet() > 0 {
                    let stack_cx = (rx + rw).saturating_sub(22) as i32;
                    let stack_y = (chip_row * 2).saturating_sub(2) as i32;
                    if stack_cx > gx0 as i32 {
                        let lbl = fmt_rub(self.total_bet());
                        draw_chip_stack_px(canvas, stack_cx, stack_y, self.total_bet(), &lbl);
                    }
                }

                if chip_row > grid_top + 3 * cell_h + 1 && rw >= 44 {
                    canvas.put_text_clipped(
                        gx0,
                        chip_row - 1,
                        rw.saturating_sub(26),
                        "La Partage: при выпадении 0 возвращается 50% ставок на равные шансы",
                        GOLD_TRIM,
                        None,
                        false,
                    );
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action buttons (strictly valid actions for current state!)
        let compact = w < 100;
        let can_repeat = !self.spinning && self.total_bet() == 0 && self.last_bets.iter().sum::<i64>() > 0 && self.bankroll > 0;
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
                btns.push(ActionBtn::normal("1-5", "Номинал", th.accent));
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
                    ("Enter / 1-5", "Поставить фишку / выбрать номинал"),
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
                    "Управление: ←→↑↓ курсор · Enter добавить фишку · 1-5 размер фишки.",
                    "Space — запустить колесо · X — убрать фишки · Z — повторить ставку.",
                    "Если банк обнулился — нажми [R] для мгновенного пополнения 1 000 ₽.",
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
