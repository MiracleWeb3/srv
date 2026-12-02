//! Vegas Craps — Calm velvet table, two giant 3D tumbling pixel dice, glowing Point puck,
//! crystal-clear Russian stage rules, Pass Line / Don't Pass / Field + Free Odds.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::{draw_chip_stack_px, draw_die_px};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    draw_signature_table, fmt_rub, CASINO_GREEN, CASINO_RED, CHIP_STEPS, GOLD_TRIM, WOOD_RAIL,
};
use crate::term::Key;
use std::f32::consts::PI;

const POINT_NUMS: [u8; 6] = [4, 5, 6, 8, 9, 10];

#[derive(Clone, Copy, PartialEq, Eq)]
enum CrapsBet {
    Pass,
    DontPass,
    Field,
}

impl CrapsBet {
    fn index(self) -> usize {
        match self {
            CrapsBet::Pass => 0,
            CrapsBet::DontPass => 1,
            CrapsBet::Field => 2,
        }
    }
    fn from_index(i: usize) -> Self {
        match i % 3 {
            0 => CrapsBet::Pass,
            1 => CrapsBet::DontPass,
            _ => CrapsBet::Field,
        }
    }
}

pub fn create_craps(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CrapsGame::new(w, h))
}

struct CrapsGame {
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
    bet_idx: usize,
    bet_type: CrapsBet,
    active_stake: i64,
    odds_stake: i64,
    point: Option<u8>,

    // Two giant dice + tumble physics
    d1: u8,
    d2: u8,
    disp_d1: u8,
    disp_d2: u8,
    rolling: bool,
    roll_t: f32,
    roll_dur: f32,
    flicker_acc: f32,

    last_msg: String,
    last_col: Rgb,
    streak: i32,
    history: Vec<u8>,

    particles: ParticlePool,
    popups: PopupManager,
}

impl CrapsGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[1];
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
            bet_idx: 2, // 50 ₽
            bet_type: CrapsBet::Pass,
            active_stake: 0,
            odds_stake: 0,
            point: None,
            d1: 3,
            d2: 4,
            disp_d1: 3,
            disp_d2: 4,
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.64,
            flicker_acc: 0.0,
            last_msg: String::new(),
            last_col: th.gold,
            streak: 0,
            history: vec![7, 6, 11, 8, 4],
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn planned_stake(&self) -> i64 {
        if self.active_stake > 0 {
            self.active_stake
        } else {
            CHIP_STEPS[self.bet_idx].min(self.bankroll)
        }
    }

    fn stage_banner(&self) -> (String, Rgb) {
        if self.bankroll == 0 && self.active_stake == 0 && !self.rolling {
            return (
                "Банк пуст — нажми [R] для бесплатного пополнения 1 000 ₽!".into(),
                self.theme.bad,
            );
        }
        if self.rolling {
            return ("Кости в полёте... Держим кулаки!".into(), self.theme.accent);
        }
        if !self.last_msg.is_empty() {
            return (self.last_msg.clone(), self.last_col);
        }
        match self.point {
            None => match self.bet_type {
                CrapsBet::Pass => (
                    "Первый бросок: 7/11 победа · 2/3/12 проигрыш · Остальные = ПОИНТ".into(),
                    self.theme.gold,
                ),
                CrapsBet::DontPass => (
                    "Первый бросок (Против): 2/3 победа · 7/11 проигрыш · 12 ничья".into(),
                    self.theme.accent2,
                ),
                CrapsBet::Field => (
                    "Ставка FIELD: 2 и 12 платят ×2 · 3,4,9,10,11 (1:1) · 5-8 мимо".into(),
                    self.theme.accent,
                ),
            },
            Some(p) => match self.bet_type {
                CrapsBet::Pass => (
                    format!("Выбей ПОИНТ {} раньше, чем выпадет 7! ([Z] Free Odds)", p),
                    self.theme.gold,
                ),
                CrapsBet::DontPass => (
                    format!("Жди СЕМЁРКУ (7) раньше, чем выпадет ПОИНТ {}!", p),
                    self.theme.accent2,
                ),
                CrapsBet::Field => (
                    "Ставка FIELD: 2 и 12 (×2) · 3,4,9,10,11 (1:1)".into(),
                    self.theme.accent,
                ),
            },
        }
    }

    fn toggle_free_odds(&mut self, sfx: &mut Sfx) {
        if self.rolling || self.point.is_none() || self.bet_type == CrapsBet::Field {
            return;
        }
        if self.odds_stake > 0 {
            self.bankroll += self.odds_stake;
            self.odds_stake = 0;
            self.last_msg = "Ставка Free Odds снята и возвращена в банк".into();
            self.last_col = self.theme.accent2;
            sfx.play(SfxKind::Select);
        } else {
            let add = self.active_stake.min(self.bankroll);
            if add > 0 {
                self.bankroll -= add;
                self.odds_stake = add;
                self.last_msg = format!(
                    "Добавлены Free Odds {} (честные шансы без комиссии казино!)",
                    fmt_rub(add)
                );
                self.last_col = self.theme.gold;
                sfx.play(SfxKind::Chip);
            }
        }
    }

    fn start_roll(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.active_stake == 0 {
            let stake = CHIP_STEPS[self.bet_idx].min(self.bankroll);
            if stake <= 0 {
                self.last_msg = "Банк пуст — нажми [R] для 1 000 ₽!".into();
                self.last_col = self.theme.bad;
                sfx.play(SfxKind::Hit);
                return;
            }
            self.bankroll -= stake;
            self.active_stake = stake;
        }
        self.d1 = self.rng.range_i32(1, 6) as u8;
        self.d2 = self.rng.range_i32(1, 6) as u8;
        self.rolling = true;
        self.roll_t = 0.0;
        self.flicker_acc = 0.0;
        self.last_msg.clear();
        sfx.play(SfxKind::Chip);
    }

    fn odds_profit(&self, p: u8, stake: i64, pass_side: bool) -> i64 {
        if pass_side {
            match p {
                4 | 10 => stake * 2,
                5 | 9 => (stake * 3) / 2,
                _ => (stake * 6) / 5,
            }
        } else {
            match p {
                4 | 10 => stake / 2,
                5 | 9 => (stake * 2) / 3,
                _ => (stake * 5) / 6,
            }
        }
    }

    fn resolve_roll(&mut self, sfx: &mut Sfx) {
        self.rolling = false;
        self.disp_d1 = self.d1;
        self.disp_d2 = self.d2;
        let sum = self.d1 + self.d2;
        self.history.insert(0, sum);
        if self.history.len() > 14 {
            self.history.pop();
        }

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 2) as f32;

        if self.bet_type == CrapsBet::Field {
            let stake = self.active_stake;
            self.active_stake = 0;
            match sum {
                2 | 12 => {
                    let win = stake * 3; // 2:1 profit + stake
                    self.bankroll += win;
                    self.streak += 1;
                    self.last_msg = format!(
                        "Выпало {}! ДВОЙНОЙ FIELD (×2): +{}",
                        sum,
                        fmt_rub(stake * 2)
                    );
                    self.last_col = self.theme.gold;
                    self.celebrate(cx, cy, format!("+{}", fmt_rub(stake * 2)), sfx);
                }
                3 | 4 | 9 | 10 | 11 => {
                    self.bankroll += stake * 2;
                    self.streak += 1;
                    self.last_msg = format!("Выпало {}! FIELD сыграл: +{}", sum, fmt_rub(stake));
                    self.last_col = self.theme.good;
                    self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                }
                _ => {
                    self.streak = 0;
                    self.last_msg = format!("Выпало {} · FIELD мимо (нужны 2,3,4,9,10,11,12)", sum);
                    self.last_col = self.theme.bad;
                    sfx.play(SfxKind::Hit);
                }
            }
            if self.bankroll > self.best {
                self.best = self.bankroll;
            }
            return;
        }

        let is_pass = self.bet_type == CrapsBet::Pass;
        match self.point {
            None => match sum {
                7 | 11 => {
                    let stake = self.active_stake;
                    self.active_stake = 0;
                    if is_pass {
                        self.bankroll += stake * 2;
                        self.streak += 1;
                        self.last_msg =
                            format!("НАТУРАЛ {}! Победа на первом броске: +{}", sum, fmt_rub(stake));
                        self.last_col = self.theme.good;
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                    } else {
                        self.streak = 0;
                        self.last_msg =
                            format!("Выпало {} — Don't Pass проиграл на первом броске", sum);
                        self.last_col = self.theme.bad;
                        sfx.play(SfxKind::Hit);
                    }
                }
                2 | 3 | 12 => {
                    let stake = self.active_stake;
                    self.active_stake = 0;
                    if is_pass {
                        self.streak = 0;
                        self.last_msg = format!("КРЭПС {}! Ставка Pass Line сгорела", sum);
                        self.last_col = self.theme.bad;
                        sfx.play(SfxKind::Hit);
                    } else if sum == 12 {
                        self.bankroll += stake;
                        self.last_msg = "Выпало 12 — Ничья (Push), ставка возвращена!".into();
                        self.last_col = self.theme.warn;
                        sfx.play(SfxKind::Coin);
                    } else {
                        self.bankroll += stake * 2;
                        self.streak += 1;
                        self.last_msg = format!(
                            "КРЭПС {}! Don't Pass побеждает: +{}",
                            sum,
                            fmt_rub(stake)
                        );
                        self.last_col = self.theme.good;
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                    }
                }
                p => {
                    self.point = Some(p);
                    self.last_msg = if is_pass {
                        format!(
                            "Установлен ПОИНТ {}! Выбей {} раньше, чем выпадет 7!",
                            p, p
                        )
                    } else {
                        format!("Установлен ПОИНТ {}! Теперь жди 7 раньше, чем {}!", p, p)
                    };
                    self.last_col = self.theme.gold;
                    sfx.play(SfxKind::Confirm);
                }
            },
            Some(p) => {
                if sum == p {
                    let stake = self.active_stake;
                    let odds = self.odds_stake;
                    self.active_stake = 0;
                    self.odds_stake = 0;
                    self.point = None;
                    if is_pass {
                        let o_prof = if odds > 0 { self.odds_profit(p, odds, true) } else { 0 };
                        let total_profit = stake + o_prof;
                        self.bankroll += stake * 2 + odds + o_prof;
                        self.streak += 1;
                        self.last_msg = format!(
                            "ПОИНТ {} ВЫБИТ! Победа: +{}",
                            p,
                            fmt_rub(total_profit)
                        );
                        self.last_col = self.theme.good;
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(total_profit)), sfx);
                    } else {
                        self.streak = 0;
                        self.last_msg = format!("Выпал ПОИНТ {} — Don't Pass проиграл", p);
                        self.last_col = self.theme.bad;
                        sfx.play(SfxKind::Hit);
                    }
                } else if sum == 7 {
                    let stake = self.active_stake;
                    let odds = self.odds_stake;
                    self.active_stake = 0;
                    self.odds_stake = 0;
                    self.point = None;
                    if is_pass {
                        self.streak = 0;
                        self.last_msg = format!("СЕМЁРКА (7 OUT)! Не успели выбить ПОИНТ {}", p);
                        self.last_col = self.theme.bad;
                        sfx.play(SfxKind::Crash);
                    } else {
                        let o_prof = if odds > 0 { self.odds_profit(p, odds, false) } else { 0 };
                        let total_profit = stake + o_prof;
                        self.bankroll += stake * 2 + odds + o_prof;
                        self.streak += 1;
                        self.last_msg = format!(
                            "СЕМЁРКА (7)! Don't Pass выигрывает: +{}",
                            fmt_rub(total_profit)
                        );
                        self.last_col = self.theme.good;
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(total_profit)), sfx);
                    }
                } else {
                    self.last_msg = if is_pass {
                        format!(
                            "Выпало {} — бросаем дальше! Цель: ПОИНТ {} раньше 7",
                            sum, p
                        )
                    } else {
                        format!(
                            "Выпало {} — бросаем дальше! Цель: 7 раньше ПОИНТА {}",
                            sum, p
                        )
                    };
                    self.last_col = self.theme.accent2;
                    sfx.play(SfxKind::Select);
                }
            }
        }

        if self.bankroll > self.best {
            self.best = self.bankroll;
        }
    }

    fn celebrate(&mut self, cx: f32, cy: f32, pop: String, sfx: &mut Sfx) {
        self.particles.burst(
            &mut self.rng,
            cx,
            cy * 2.0,
            34,
            40.0,
            self.theme.gold,
            self.theme.good,
            24.0,
        );
        self.popups.push(cx, cy, pop, self.theme.bg, self.theme.good);
        sfx.play(SfxKind::Win);
    }

    fn refill_or_reset(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        self.bankroll = 1_000;
        self.active_stake = 0;
        self.odds_stake = 0;
        self.point = None;
        self.streak = 0;
        self.last_msg = "Банк пополнен: 1 000 ₽ · Первый бросок (Come-Out)!".into();
        self.last_col = self.theme.good;
        sfx.play(SfxKind::Coin);
    }
}

impl Game for CrapsGame {
    fn title(&self) -> &str {
        "Vegas Craps"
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
                if !self.rolling && self.point.is_none() {
                    self.bet_idx = self.bet_idx.saturating_sub(1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling && self.point.is_none() {
                    self.bet_idx = (self.bet_idx + 1).min(CHIP_STEPS.len() - 1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.rolling && self.point.is_none() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 2);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.rolling && self.point.is_none() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=3).contains(&d) => {
                if !self.rolling && self.point.is_none() {
                    self.bet_type = CrapsBet::from_index((d - 1) as usize);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Action => self.toggle_free_odds(sfx),
            Key::Space | Key::Enter => self.start_roll(sfx),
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
            if self.flicker_acc >= 0.055 {
                self.flicker_acc = 0.0;
                self.disp_d1 = self.rng.range_i32(1, 6) as u8;
                self.disp_d2 = self.rng.range_i32(1, 6) as u8;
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

        draw_signature_table(
            canvas,
            th,
            rgb(14, 52, 38),
            rgb(8, 26, 20),
            WOOD_RAIL,
        );

        let pt_str = match self.point {
            Some(p) => format!("ПОИНТ {}", p),
            None => "ВЫКЛ (1-й бросок)".into(),
        };
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            (
                "СТАВКА:",
                fmt_rub(self.planned_stake() + self.odds_stake),
                th.accent2,
            ),
            (
                "ПОИНТ:",
                pt_str,
                if self.point.is_some() { th.gold } else { th.muted },
            ),
            ("СЕРИЯ:", format!("{}", self.streak), th.good),
        ];
        draw_top_stats(canvas, th, "VEGAS CRAPS", &stats, None);

        let (banner_txt, banner_col) = self.stage_banner();
        draw_turn_banner(canvas, th, 2, &banner_txt, banner_col);

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 10);
        let stage_h = stage_bot - stage_top;

        let table_w = (w.saturating_sub(8)).clamp(56, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // --- 1. TOP POINT BOXES + GLOWING PUCK ---
        let box_h = if stage_h >= 46 {
            6
        } else if stage_h >= 34 {
            5
        } else if stage_h >= 22 {
            4
        } else {
            3
        };
        let puck_w = if table_w >= 86 { 14 } else { 9 };
        let gap = 1usize;
        let boxes_w = table_w.saturating_sub(puck_w + gap * 6);
        let bw = (boxes_w / 6).max(6);
        let total_track_w = puck_w + gap + 6 * bw + 5 * gap;
        let track_x0 = tx0 + table_w.saturating_sub(total_track_w) / 2;

        // OFF / ON master puck bay on left
        let off_bg = if self.point.is_none() {
            rgb(34, 40, 50)
        } else {
            lerp_rgb(th.panel, th.gold, 0.22)
        };
        let off_bdr = if self.point.is_none() { th.border } else { th.gold };
        canvas.draw_panel(track_x0, stage_top, puck_w, box_h, off_bg, off_bdr, None, false);
        let puck_lbl = match self.point {
            None => "OFF",
            Some(p) => match p {
                4 => "ON: 4",
                5 => "ON: 5",
                6 => "ON: 6",
                8 => "ON: 8",
                9 => "ON: 9",
                _ => "ON: 10",
            },
        };
        canvas.put_text_centered(
            track_x0 + 1,
            puck_w.saturating_sub(2),
            stage_top + box_h / 2,
            puck_lbl,
            if self.point.is_some() { th.gold } else { th.muted },
            Some(off_bg),
            true,
        );

        for (i, &num) in POINT_NUMS.iter().enumerate() {
            let bx = track_x0 + puck_w + gap + i * (bw + gap);
            let active = self.point == Some(num);
            let bg = if active {
                lerp_rgb(th.panel, th.gold, 0.28)
            } else {
                lerp_rgb(rgb(18, 48, 36), th.panel, 0.4)
            };
            let bdr = if active { th.gold } else { th.border };
            if active {
                canvas.draw_focus_panel(bx, stage_top, bw, box_h, bg, bdr);
            } else {
                canvas.draw_panel(bx, stage_top, bw, box_h, bg, bdr, None, false);
            }
            let num_s = format!("{}", num);
            canvas.put_text_centered(
                bx + 1,
                bw.saturating_sub(2),
                stage_top + 1,
                &num_s,
                if active { rgb(252, 248, 232) } else { th.text },
                Some(bg),
                true,
            );
            if box_h >= 4 {
                let sub = if active {
                    "● ПОИНТ ●"
                } else {
                    match num {
                        4 | 10 => "Odds 2:1",
                        5 | 9 => "Odds 3:2",
                        _ => "Odds 6:5",
                    }
                };
                canvas.put_text_centered(
                    bx + 1,
                    bw.saturating_sub(2),
                    stage_top + box_h - 2,
                    sub,
                    if active { th.gold } else { th.muted },
                    Some(bg),
                    active,
                );
            }
        }

        // --- 2. CENTER VELVET DICE PIT (TWO GIANT 3D TUMBLING PIXEL DICE) ---
        let bet_h = if stage_h >= 46 {
            9
        } else if stage_h >= 34 {
            7
        } else if stage_h >= 24 {
            5
        } else {
            3
        };
        let pit_top = stage_top + box_h + 1;
        let pit_bot = stage_bot.saturating_sub(bet_h + 1).max(pit_top + 6);
        let pit_h = pit_bot - pit_top;
        let pit_bg = lerp_rgb(rgb(17, 62, 44), th.bg2, 0.22);
        canvas.draw_panel(
            tx0,
            pit_top,
            table_w,
            pit_h,
            pit_bg,
            GOLD_TRIM,
            Some(("ВЕЛЬВЕТОВЫЙ СТОЛ · БРОСОК КОСТЕЙ", th.gold)),
            false,
        );

        let pit_ph = (pit_h * 2) as i32;
        let die_size = ((pit_ph as f32 * 0.52).round() as i32)
            .min((table_w as i32 / 6).max(9))
            .clamp(9, 22);
        let pit_cx = (tx0 + table_w / 2) as i32;
        let pit_cy = (pit_top * 2) as i32 + pit_ph / 2 - if pit_h >= 12 { 1 } else { 0 };

        let spread = (die_size + (table_w as i32 / 14).clamp(6, 18)).min(table_w as i32 / 4);
        let (dx1, dy1, dx2, dy2) = if self.rolling {
            let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
            let bounce1 = (p * PI * 2.5).sin().abs() * (pit_ph as f32 * 0.22) * (1.0 - p);
            let bounce2 = ((p + 0.15) * PI * 2.5).sin().abs() * (pit_ph as f32 * 0.22) * (1.0 - p);
            let slide = ((1.0 - p) * (table_w as f32 * 0.18)).round() as i32;
            (
                pit_cx - spread - slide,
                pit_cy - bounce1.round() as i32,
                pit_cx + spread - slide / 2,
                pit_cy - bounce2.round() as i32,
            )
        } else {
            (pit_cx - spread, pit_cy, pit_cx + spread, pit_cy)
        };

        draw_die_px(canvas, dx1, dy1, die_size, self.disp_d1, false, self.rolling);
        draw_die_px(canvas, dx2, dy2, die_size, self.disp_d2, false, self.rolling);

        // Big sculpted sum readout right between/beside dice when roomy, else crisp pill
        let cur_sum = self.disp_d1 + self.disp_d2;
        if !self.rolling {
            let sum_col = match (self.point, cur_sum) {
                (None, 7 | 11) => th.good,
                (None, 2 | 3 | 12) => th.bad,
                (Some(p), s) if s == p => th.gold,
                (Some(_), 7) => th.bad,
                _ => th.text,
            };
            if table_w >= 110 && pit_h >= 12 {
                let sum_txt = format!("{}", cur_sum);
                let sx = if table_w >= 160 && pit_h >= 18 { 2 } else { 1 };
                let sy = sx;
                draw_big_centered(
                    canvas,
                    pit_cx,
                    pit_cy - (7 * sy) / 2,
                    &sum_txt,
                    sx,
                    sy,
                    sum_col,
                    scale_rgb(sum_col, 0.72),
                    true,
                );
            } else {
                let lbl = format!("СУММА: {}", cur_sum);
                canvas.put_pill(
                    (pit_cx as usize).saturating_sub(lbl.chars().count() / 2 + 1),
                    pit_top + 1,
                    &lbl,
                    th.bg,
                    sum_col,
                    true,
                );
            }
        }

        // Live exact WIN / LOSE numbers legend at bottom of dice pit
        let rule_row = pit_bot.saturating_sub(2);
        if rule_row > pit_top + 1 {
            let (win_s, lose_s) = match (self.point, self.bet_type) {
                (_, CrapsBet::Field) => ("ПОБЕДА: 2,12 (×2) · 3,4,9,10,11 (1:1)".into(), "ПРОИГРЫШ: 5, 6, 7, 8".into()),
                (None, CrapsBet::Pass) => ("ПОБЕДА: 7, 11".into(), "ПРОИГРЫШ: 2, 3, 12".into()),
                (None, CrapsBet::DontPass) => ("ПОБЕДА: 2, 3 (12 ничья)".into(), "ПРОИГРЫШ: 7, 11".into()),
                (Some(p), CrapsBet::Pass) => (format!("ПОБЕДА: ВЫБЕЙ {}", p), "ПРОИГРЫШ: 7".into()),
                (Some(p), CrapsBet::DontPass) => ("ПОБЕДА: ВЫБЕЙ 7".into(), format!("ПРОИГРЫШ: {}", p)),
            };
            let w_len = win_s.chars().count() + 2;
            let l_len = lose_s.chars().count() + 2;
            let tot_l = w_len + 3 + l_len;
            let sx = tx0 + table_w.saturating_sub(tot_l) / 2;
            let u = canvas.put_pill(sx, rule_row, &win_s, th.bg, CASINO_GREEN, true);
            canvas.put_pill(sx + u + 3, rule_row, &lose_s, rgb(250, 244, 240), CASINO_RED, true);
        }

        // History pills in upper-right corner of pit when wide
        if table_w >= 86 {
            let mut hx = tx0 + table_w - 3;
            for &s in self.history.iter().take(8).rev() {
                let txt = format!("{}", s);
                let pw = txt.chars().count() + 2;
                if hx <= tx0 + table_w / 2 + 12 + pw {
                    break;
                }
                hx -= pw + 1;
                let col = match s {
                    7 | 11 => CASINO_GREEN,
                    2 | 3 | 12 => CASINO_RED,
                    _ => th.panel,
                };
                canvas.put_pill(hx, pit_top + 1, &txt, th.text, col, s == 7);
            }
        }

        // --- 3. LOWER BETTING ZONES (PASS LINE / DON'T PASS / FIELD) ---
        let bet_top = pit_bot + 1;
        let card_w = (table_w.saturating_sub(4)) / 3;
        let cards = [
            (
                CrapsBet::Pass,
                "[1] PASS LINE (1:1)",
                "7/11 сразу · затем Поинт до 7",
            ),
            (
                CrapsBet::DontPass,
                "[2] DON'T PASS (1:1)",
                "2/3 сразу · затем 7 до Поинта",
            ),
            (
                CrapsBet::Field,
                "[3] FIELD (1:1 / ×2)",
                "Один бросок: 2,3,4,9,10,11,12",
            ),
        ];

        for (i, &(bt, title, sub)) in cards.iter().enumerate() {
            let cx = tx0 + i * (card_w + 2);
            let selected = self.bet_type == bt;
            let locked_out = self.point.is_some() && !selected;
            let bg = if selected {
                lerp_rgb(th.panel, th.gold, 0.16)
            } else if locked_out {
                scale_rgb(th.panel, 0.72)
            } else {
                th.panel
            };
            let bdr = if selected {
                th.gold
            } else if locked_out {
                scale_rgb(th.border, 0.5)
            } else {
                th.border
            };
            if selected {
                canvas.draw_focus_panel(cx, bet_top, card_w, bet_h, bg, bdr);
            } else {
                canvas.draw_panel(cx, bet_top, card_w, bet_h, bg, bdr, None, false);
            }

            canvas.put_text_centered(
                cx + 1,
                card_w.saturating_sub(2),
                bet_top + 1,
                title,
                if selected { th.gold } else if locked_out { th.muted } else { th.text },
                Some(bg),
                selected,
            );

            if bet_h >= 5 {
                canvas.put_text_centered(
                    cx + 1,
                    card_w.saturating_sub(2),
                    bet_top + 2,
                    sub,
                    th.muted,
                    Some(bg),
                    false,
                );
                let stake_line = if selected {
                    if self.odds_stake > 0 {
                        format!(
                            "Ставка: {} + Odds {}",
                            fmt_rub(self.planned_stake()),
                            fmt_rub(self.odds_stake)
                        )
                    } else {
                        format!("Ставка: {}", fmt_rub(self.planned_stake()))
                    }
                } else if locked_out {
                    "Ждёт завершения Поинта".into()
                } else {
                    "Выбрать [↑/↓]".into()
                };
                canvas.put_text_centered(
                    cx + 1,
                    card_w.saturating_sub(2),
                    bet_top + bet_h - 2,
                    &stake_line,
                    if selected { th.good } else { th.muted },
                    Some(bg),
                    selected,
                );
            }

            if selected && bet_h >= 7 && card_w >= 26 && self.planned_stake() > 0 {
                draw_chip_stack_px(
                    canvas,
                    (cx + 5) as i32,
                    ((bet_top + bet_h - 2) * 2) as i32,
                    self.planned_stake(),
                    "",
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons
        let compact = w < 100;
        if self.bankroll == 0 && self.active_stake == 0 && !self.rolling {
            let btns = [ActionBtn::primary("R", "Новые 1 000 ₽", th.good)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.rolling {
            let btns = [ActionBtn::disabled("Space", "Кости катятся...", th.muted)];
            draw_action_buttons(canvas, th, &btns);
        } else {
            let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
            btns.push(ActionBtn::primary(
                "Space",
                if compact { "Бросить" } else { "Бросить кости" },
                th.good,
            ));
            if self.point.is_none() {
                btns.push(ActionBtn::normal(
                    "←/→",
                    if compact { "Ставка" } else { "Размер ставки" },
                    th.gold,
                ));
                btns.push(ActionBtn::normal(
                    "↑/↓",
                    if compact { "Тип" } else { "Тип ставки" },
                    th.accent2,
                ));
            } else if self.bet_type != CrapsBet::Field && (self.bankroll > 0 || self.odds_stake > 0)
            {
                btns.push(ActionBtn::normal(
                    "Z",
                    if self.odds_stake > 0 { "Снять Odds" } else { "+Free Odds" },
                    th.gold,
                ));
            }
            draw_action_buttons(canvas, th, &btns);
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "VEGAS CRAPS",
                "Классический крэпс Лас-Вегаса: бросай две кости и лови Поинт!",
                &[
                    ("PASS", th.good, "1-й бросок: 7/11 победа, 2/3/12 проигрыш, иначе ПОИНТ"),
                    ("ПОИНТ", th.gold, "Когда Поинт горит — выбей его раньше семёрки!"),
                    ("FIELD", th.accent2, "Быстрая ставка на 1 бросок: 2 и 12 платят ×2"),
                ],
                &[
                    ("Space / Enter", "Бросить две кости"),
                    ("← / →", "Размер ставки (10–500 ₽)"),
                    ("↑ / ↓ / 1-3", "Pass Line / Don't Pass / Field"),
                    ("Z", "Добавить честные Free Odds на Поинт"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: VEGAS CRAPS",
                &[
                    "PASS LINE (1:1): Первый бросок 7 или 11 — победа; 2, 3, 12 — проигрыш.",
                    "Любое другое число (4,5,6,8,9,10) становится твоим ПОИНТОМ.",
                    "На фазе ПОИНТА бросай снова: выбил Поинт — победа; выпала 7 — проигрыш!",
                    "DON'T PASS (1:1): Всё наоборот (2/3 победа, 12 ничья, на Поинте ждём 7).",
                    "FIELD: Ставка на один бросок — 2 и 12 платят 2:1; 3,4,9,10,11 платят 1:1.",
                    "Free Odds [Z]: Доп. ставка без комиссии казино (2:1, 3:2 или 6:5)!",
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
