//! Vegas Craps — 64-bit HD Monte Carlo felt table with PASS LINE / DON'T PASS / FIELD / PLACE / HARDWAYS,
//! 3D beveled tumbling HD dice with wall-bounce physics, gleaming golden ON/OFF puck marker,
//! and crystal-clear Russian phase banners ("ФАЗА 1: COME-OUT" / "ФАЗА 2: ПОЙНТ [N]")!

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
    draw_mini_chip_hd, draw_signature_table, fmt_rub, stage_bounds, CASINO_GREEN, CASINO_RED,
    CHIP_STEPS, GOLD_TRIM, WOOD_RAIL,
};
use crate::term::Key;
use std::f32::consts::PI;

const POINT_NUMS: [u8; 6] = [4, 5, 6, 8, 9, 10];
const HARD_NUMS: [u8; 4] = [4, 6, 8, 10];

#[derive(Clone, Copy, PartialEq, Eq)]
enum CrapsBet {
    Pass,
    DontPass,
    Field,
    Place,
    Hardways,
}

impl CrapsBet {
    fn index(self) -> usize {
        match self {
            CrapsBet::Pass => 0,
            CrapsBet::DontPass => 1,
            CrapsBet::Field => 2,
            CrapsBet::Place => 3,
            CrapsBet::Hardways => 4,
        }
    }
    fn from_index(i: usize) -> Self {
        match i % 5 {
            0 => CrapsBet::Pass,
            1 => CrapsBet::DontPass,
            2 => CrapsBet::Field,
            3 => CrapsBet::Place,
            _ => CrapsBet::Hardways,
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
    place_idx: usize, // index into POINT_NUMS (default 2 => 6)
    hard_idx: usize,  // index into HARD_NUMS (default 2 => 8)

    // Two giant 3D dice + realistic throw & wall-bounce physics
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
            place_idx: 2, // Place 6 (7:6)
            hard_idx: 2,  // Hard 8 (9:1)
            d1: 3,
            d2: 4,
            disp_d1: 3,
            disp_d2: 4,
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.72,
            flicker_acc: 0.0,
            last_msg: String::new(),
            last_col: th.gold,
            streak: 0,
            history: vec![7, 6, 11, 8, 4],
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn place_target(&self) -> u8 {
        POINT_NUMS[self.place_idx % POINT_NUMS.len()]
    }

    fn hard_target(&self) -> u8 {
        HARD_NUMS[self.hard_idx % HARD_NUMS.len()]
    }

    fn place_odds_label(n: u8) -> &'static str {
        match n {
            4 | 10 => "9:5",
            5 | 9 => "7:5",
            _ => "7:6",
        }
    }

    fn place_profit(n: u8, stake: i64) -> i64 {
        match n {
            4 | 10 => (stake * 9) / 5,
            5 | 9 => (stake * 7) / 5,
            _ => (stake * 7) / 6,
        }
        .max(stake)
    }

    fn hard_mult(n: u8) -> i64 {
        match n {
            6 | 8 => 9, // 9:1
            _ => 7,     // 7:1
        }
    }

    fn planned_stake(&self) -> i64 {
        if self.active_stake > 0 {
            self.active_stake
        } else {
            CHIP_STEPS[self.bet_idx].min(self.bankroll)
        }
    }

    fn round_locked(&self) -> bool {
        self.point.is_some() || self.active_stake > 0
    }

    fn stage_banner(&self) -> (String, Rgb) {
        if self.bankroll == 0 && self.active_stake == 0 && !self.rolling {
            return (
                "Банк пуст — нажми [R] для бесплатного пополнения 1 000 ₽!".into(),
                self.theme.bad,
            );
        }
        if self.rolling {
            return ("Кости летят по сукну и отскакивают от борта...".into(), self.theme.accent);
        }
        if !self.last_msg.is_empty() {
            return (self.last_msg.clone(), self.last_col);
        }
        match self.bet_type {
            CrapsBet::Field => (
                "FIELD (1 бросок): 2 и 12 платят ×2 · 3,4,9,10,11 (1:1) · 5-8 мимо".into(),
                self.theme.accent,
            ),
            CrapsBet::Place => {
                let t = self.place_target();
                (
                    format!(
                        "PLACE [{}] ({}) — выброси {} раньше 7! ([Z] сменить число)",
                        t,
                        Self::place_odds_label(t),
                        t
                    ),
                    self.theme.gold,
                )
            }
            CrapsBet::Hardways => {
                let t = self.hard_target();
                let h = t / 2;
                (
                    format!(
                        "HARDWAYS [{}] ({}:1) — нужен дубль {}+{} раньше 7 или лёгкой {}! ([Z] число)",
                        t,
                        Self::hard_mult(t),
                        h,
                        h,
                        t
                    ),
                    self.theme.warn,
                )
            }
            CrapsBet::Pass => match self.point {
                None => (
                    "ФАЗА 1: COME-OUT — 7/11 победа, 2/3/12 крэпс, иначе ПОЙНТ".into(),
                    self.theme.gold,
                ),
                Some(p) => (
                    format!("ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7 ([Z] Free Odds)", p, p),
                    self.theme.gold,
                ),
            },
            CrapsBet::DontPass => match self.point {
                None => (
                    "ФАЗА 1: COME-OUT (Против) — 2/3 победа, 7/11 проигрыш, 12 ничья".into(),
                    self.theme.accent2,
                ),
                Some(p) => (
                    format!("ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {} ([Z] Free Odds)", p, p),
                    self.theme.accent2,
                ),
            },
        }
    }

    fn handle_z_action(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.bet_type == CrapsBet::Place && !self.round_locked() {
            self.place_idx = (self.place_idx + 1) % POINT_NUMS.len();
            let t = self.place_target();
            self.last_msg = format!("Выбран PLACE [{}] (выплата {})", t, Self::place_odds_label(t));
            self.last_col = self.theme.gold;
            sfx.play(SfxKind::Select);
            return;
        }
        if self.bet_type == CrapsBet::Hardways && !self.round_locked() {
            self.hard_idx = (self.hard_idx + 1) % HARD_NUMS.len();
            let t = self.hard_target();
            let h = t / 2;
            self.last_msg = format!(
                "Выбран HARDWAYS [{}] (дубль {}+{}, выплата {}:1)",
                t,
                h,
                h,
                Self::hard_mult(t)
            );
            self.last_col = self.theme.gold;
            sfx.play(SfxKind::Select);
            return;
        }
        if self.point.is_none() || !matches!(self.bet_type, CrapsBet::Pass | CrapsBet::DontPass) {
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
        let is_double = self.d1 == self.d2;
        self.history.insert(0, sum);
        if self.history.len() > 14 {
            self.history.pop();
        }

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 2) as f32;

        match self.bet_type {
            CrapsBet::Field => {
                let stake = self.active_stake;
                self.active_stake = 0;
                match sum {
                    2 | 12 => {
                        self.bankroll += stake * 3;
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
            }
            CrapsBet::Place => {
                let target = self.place_target();
                if sum == target {
                    let stake = self.active_stake;
                    self.active_stake = 0;
                    let prof = Self::place_profit(target, stake);
                    self.bankroll += stake + prof;
                    self.streak += 1;
                    self.last_msg = format!(
                        "PLACE [{}] СЫГРАЛ ({})! Выигрыш +{}",
                        target,
                        Self::place_odds_label(target),
                        fmt_rub(prof)
                    );
                    self.last_col = self.theme.good;
                    self.celebrate(cx, cy, format!("+{}", fmt_rub(prof)), sfx);
                } else if sum == 7 {
                    self.active_stake = 0;
                    self.streak = 0;
                    self.last_msg = format!("СЕМЁРКА (7 OUT)! Ставка PLACE [{}] сгорела", target);
                    self.last_col = self.theme.bad;
                    sfx.play(SfxKind::Crash);
                } else {
                    self.last_msg = format!(
                        "Выпало {} — бросаем дальше! Цель: PLACE [{}] раньше 7",
                        sum, target
                    );
                    self.last_col = self.theme.accent2;
                    sfx.play(SfxKind::Select);
                }
            }
            CrapsBet::Hardways => {
                let target = self.hard_target();
                let h = target / 2;
                if sum == target && is_double {
                    let stake = self.active_stake;
                    self.active_stake = 0;
                    let m = Self::hard_mult(target);
                    let prof = stake * m;
                    self.bankroll += stake + prof;
                    self.streak += 1;
                    self.last_msg = format!(
                        "HARD {} ({}+{})!! МЕГА-КУШ {}:1 → +{}!",
                        target,
                        h,
                        h,
                        m,
                        fmt_rub(prof)
                    );
                    self.last_col = self.theme.gold;
                    self.celebrate(cx, cy, format!("HARD! +{}", fmt_rub(prof)), sfx);
                } else if sum == 7 || (sum == target && !is_double) {
                    self.active_stake = 0;
                    self.streak = 0;
                    self.last_msg = if sum == 7 {
                        format!("СЕМЁРКА (7)! Ставка HARD {} проиграла", target)
                    } else {
                        format!(
                            "Лёгкая {} ({}+{}) — ставка HARD {} сгорела!",
                            target, self.d1, self.d2, target
                        )
                    };
                    self.last_col = self.theme.bad;
                    sfx.play(SfxKind::Crash);
                } else {
                    self.last_msg = format!(
                        "Выпало {} ({}+{}) — продолжаем! Ловим дубль {}+{}",
                        sum, self.d1, self.d2, h, h
                    );
                    self.last_col = self.theme.accent2;
                    sfx.play(SfxKind::Select);
                }
            }
            CrapsBet::Pass | CrapsBet::DontPass => {
                let is_pass = self.bet_type == CrapsBet::Pass;
                match self.point {
                    None => match sum {
                        7 | 11 => {
                            let stake = self.active_stake;
                            self.active_stake = 0;
                            if is_pass {
                                self.bankroll += stake * 2;
                                self.streak += 1;
                                self.last_msg = format!(
                                    "НАТУРАЛ {}! Победа в фазе COME-OUT: +{}",
                                    sum,
                                    fmt_rub(stake)
                                );
                                self.last_col = self.theme.good;
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                            } else {
                                self.streak = 0;
                                self.last_msg =
                                    format!("Выпало {} — Don't Pass проиграл в COME-OUT", sum);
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
                                format!("ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7!", p, p)
                            } else {
                                format!("ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {}!", p, p)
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
                                    "ПОЙНТ [{}] ВЫБИТ! Победа: +{}",
                                    p,
                                    fmt_rub(total_profit)
                                );
                                self.last_col = self.theme.good;
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(total_profit)), sfx);
                            } else {
                                self.streak = 0;
                                self.last_msg = format!("Выпал ПОЙНТ [{}] — Don't Pass проиграл", p);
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
                                self.last_msg = format!("СЕМЁРКА (7 OUT)! Не успели выбить ПОЙНТ [{}]", p);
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
                                format!("Выпало {} · ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7", sum, p, p)
                            } else {
                                format!("Выпало {} · ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {}", sum, p, p)
                            };
                            self.last_col = self.theme.accent2;
                            sfx.play(SfxKind::Select);
                        }
                    }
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
            38,
            42.0,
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
        self.last_msg = "Банк пополнен: 1 000 ₽ · ФАЗА 1: COME-OUT!".into();
        self.last_col = self.theme.good;
        sfx.play(SfxKind::Coin);
    }

    /// 3D Phong-lit Vegas Craps ON/OFF puck marker rendered in native HD space!
    fn draw_hd_puck(canvas: &mut PixelCanvas, hcx: i32, hcy: i32, is_on: bool, pulse: f32) {
        if is_on {
            canvas.radial_glow_hd(hcx, hcy, 15, 7, rgb(252, 214, 98), 0.34 + 0.16 * pulse);
            canvas.fill_ellipse_hd(hcx + 2, hcy + 2, 7, 3, rgb(6, 9, 10));
            canvas.fill_sphere_hd(
                hcx,
                hcy,
                3.0,
                rgb(252, 246, 224),
                rgb(255, 255, 255),
                GOLD_TRIM,
                Some(HD_OUTLINE),
            );
            canvas.stroke_ellipse_hd(hcx, hcy, 5, 2, GOLD_TRIM);
        } else {
            canvas.fill_ellipse_hd(hcx + 2, hcy + 2, 7, 3, rgb(6, 9, 10));
            canvas.fill_sphere_hd(
                hcx,
                hcy,
                2.8,
                rgb(46, 52, 66),
                rgb(132, 146, 174),
                rgb(20, 24, 34),
                Some(HD_OUTLINE),
            );
            canvas.stroke_ellipse_hd(hcx, hcy, 5, 2, rgb(104, 114, 134));
        }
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
                if !self.rolling && !self.round_locked() {
                    self.bet_idx = self.bet_idx.saturating_sub(1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling && !self.round_locked() {
                    self.bet_idx = (self.bet_idx + 1).min(CHIP_STEPS.len() - 1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 4);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 1);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=5).contains(&d) => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index((d - 1) as usize);
                    self.last_msg.clear();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Action => self.handle_z_action(sfx),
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
        let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();

        draw_signature_table(
            canvas,
            th,
            rgb(15, 58, 42),
            rgb(8, 26, 20),
            WOOD_RAIL,
        );

        let pt_str = match self.point {
            Some(p) => format!("ON [{}]", p),
            None => "OFF (Come-Out)".into(),
        };
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            (
                "СТАВКА:",
                fmt_rub(self.planned_stake() + self.odds_stake),
                th.accent2,
            ),
            (
                "ПОЙНТ:",
                pt_str,
                if self.point.is_some() { th.gold } else { th.muted },
            ),
            ("СЕРИЯ:", format!("{}", self.streak), th.good),
        ];
        draw_top_stats(canvas, th, "VEGAS CRAPS", &stats, None);

        let (banner_txt, banner_col) = self.stage_banner();
        draw_turn_banner(canvas, th, 2, &banner_txt, banner_col);

        let (stage_top, stage_bot) = stage_bounds(h);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(56, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // --- 1. TOP POINT BOXES + 3D GOLDEN ON/OFF PUCK ---
        let box_h = if stage_h >= 46 {
            6
        } else if stage_h >= 34 {
            5
        } else if stage_h >= 22 {
            4
        } else {
            3
        };
        let puck_w = if table_w >= 86 { 15 } else { 10 };
        let gap = 1usize;
        let boxes_w = table_w.saturating_sub(puck_w + gap * 6);
        let bw = (boxes_w / 6).max(6);
        let total_track_w = puck_w + gap + 6 * bw + 5 * gap;
        let track_x0 = tx0 + table_w.saturating_sub(total_track_w) / 2;

        // OFF / ON master puck bay on left
        let off_bg = if self.point.is_none() {
            rgb(26, 36, 40)
        } else {
            lerp_rgb(th.panel, th.gold, 0.22)
        };
        let off_bdr = if self.point.is_none() { th.border } else { th.gold };
        canvas.draw_panel(track_x0, stage_top, puck_w, box_h, off_bg, off_bdr, None, false);
        if self.point.is_none() && box_h >= 4 {
            Self::draw_hd_puck(
                canvas,
                ((track_x0 + puck_w / 2) * 2) as i32,
                ((stage_top + 1) * 2 + 1) as i32,
                false,
                pulse,
            );
        }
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
            stage_top + box_h.saturating_sub(2).max(1),
            puck_lbl,
            if self.point.is_some() { th.gold } else { th.muted },
            Some(off_bg),
            true,
        );

        let focus_place = (self.bet_type == CrapsBet::Place).then_some(self.place_target());
        let focus_hard = (self.bet_type == CrapsBet::Hardways).then_some(self.hard_target());

        for (i, &num) in POINT_NUMS.iter().enumerate() {
            let bx = track_x0 + puck_w + gap + i * (bw + gap);
            let active_point = self.point == Some(num);
            let active_target = focus_place == Some(num) || focus_hard == Some(num);
            let bg = if active_point {
                lerp_rgb(th.panel, th.gold, 0.28 + 0.10 * pulse)
            } else if active_target {
                lerp_rgb(rgb(20, 62, 46), th.accent, 0.24)
            } else {
                lerp_rgb(rgb(18, 50, 38), th.panel, 0.36)
            };
            let bdr = if active_point {
                th.gold
            } else if active_target {
                th.accent2
            } else {
                th.border
            };
            if active_point || active_target {
                canvas.draw_focus_panel(bx, stage_top, bw, box_h, bg, bdr);
            } else {
                canvas.draw_panel(bx, stage_top, bw, box_h, bg, bdr, None, false);
            }

            // Golden 3D ON puck sitting directly on the active Point box!
            if active_point && bw >= 10 && box_h >= 4 {
                Self::draw_hd_puck(
                    canvas,
                    ((bx + bw - 4) * 2) as i32,
                    ((stage_top + 1) * 2 + 1) as i32,
                    true,
                    pulse,
                );
            }

            let num_s = format!("{}", num);
            canvas.put_text_centered(
                bx + 1,
                bw.saturating_sub(2),
                stage_top + 1,
                &num_s,
                if active_point { rgb(255, 250, 224) } else { th.text },
                Some(bg),
                true,
            );
            if box_h >= 4 {
                let sub = if active_point {
                    "● ON ●"
                } else if focus_place == Some(num) {
                    "★ PLACE"
                } else if focus_hard == Some(num) {
                    "★ HARD"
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
                    if active_point { th.gold } else if active_target { th.accent2 } else { th.muted },
                    Some(bg),
                    active_point || active_target,
                );
            }
        }

        // --- 2. CENTER VELVET DICE PIT (TUMBLING 3D HD DICE WITH BOUNCE PHYSICS!) ---
        let two_row_bets = table_w < 90;
        let bet_h = if two_row_bets {
            if stage_h >= 28 { 7 } else { 6 }
        } else if stage_h >= 44 {
            8
        } else if stage_h >= 32 {
            6
        } else if stage_h >= 22 {
            5
        } else {
            3
        };
        let pit_top = stage_top + box_h + 1;
        let pit_bot = stage_bot.saturating_sub(bet_h + 1).max(pit_top + 6);
        let pit_h = pit_bot - pit_top;
        let pit_bg = lerp_rgb(rgb(16, 66, 46), th.bg2, 0.18);
        let pit_title = match self.point {
            None => "ВЕЛЬВЕТОВЫЙ СТОЛ · ФАЗА 1: COME-OUT",
            Some(_) => "ВЕЛЬВЕТОВЫЙ СТОЛ · ФАЗА 2: РОЗЫГРЫШ ПОЙНТА",
        };
        canvas.draw_panel(
            tx0,
            pit_top,
            table_w,
            pit_h,
            pit_bg,
            GOLD_TRIM,
            Some((pit_title, th.gold)),
            false,
        );

        let pit_ph = (pit_h * 2) as i32;
        let pit_cx = (tx0 + table_w / 2) as i32;
        let pit_cy = (pit_top * 2) as i32 + pit_ph / 2 - if pit_h >= 12 { 1 } else { 0 };

        // Overhead velvet spotlight & mahogany cushioned pyramid bumper walls on left/right!
        canvas.radial_glow_hd(
            pit_cx * 2 + 1,
            pit_cy,
            (table_w as i32 * 55) / 100,
            (pit_ph * 45) / 100,
            rgb(64, 152, 102),
            0.20,
        );
        if pit_h >= 8 && table_w >= 48 {
            let wall_top = ((pit_top + 1) * 2) as i32;
            let wall_h = (pit_ph - 4).max(4);
            let lx = ((tx0 + 1) * 2) as i32;
            let rx_wall = ((tx0 + table_w - 2) * 2) as i32;
            canvas.fill_rect_grad_h_hd(lx, wall_top, 3, wall_h, rgb(124, 52, 42), rgb(64, 26, 22));
            canvas.fill_rect_grad_h_hd(rx_wall - 1, wall_top, 3, wall_h, rgb(64, 26, 22), rgb(124, 52, 42));
            // Subtle diamond rubber ridges on backwall
            let mut wy = wall_top + 2;
            while wy < wall_top + wall_h - 2 {
                canvas.set_hd(rx_wall - 1, wy, GOLD_TRIM);
                canvas.set_hd(lx + 2, wy, GOLD_TRIM);
                wy += 3;
            }
        }

        let die_size = ((pit_ph as f32 * 0.50).round() as i32)
            .min((table_w as i32 / 6).max(9))
            .clamp(9, 20);
        let spread = (die_size + (table_w as i32 / 14).clamp(6, 18)).min(table_w as i32 / 4);

        // Realistic throw across felt -> bounce off right rubber backwall -> settle!
        let (dx1, dy1, h1, dx2, dy2, h2) = if self.rolling {
            let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
            let throw_x = if p < 0.55 {
                let q = p / 0.55;
                -1.0 + q * 1.45 // sweeps left -> hits right bumper wall
            } else {
                let q = (p - 0.55) / 0.45;
                0.45 * (1.0 - q) * (1.0 - q) // recoils gently off bumper into center
            };
            let travel = (table_w as f32 * 0.20) * throw_x;
            let bounce1 = (p * PI * 3.0).sin().abs() * (pit_ph as f32 * 0.24) * (1.0 - p);
            let bounce2 = ((p + 0.18) * PI * 3.0).sin().abs() * (pit_ph as f32 * 0.24) * (1.0 - p);
            let b1 = bounce1.round() as i32;
            let b2 = bounce2.round() as i32;
            (
                pit_cx - spread + travel.round() as i32,
                pit_cy - b1,
                b1,
                pit_cx + spread + (travel * 0.85).round() as i32,
                pit_cy - b2,
                b2,
            )
        } else {
            (pit_cx - spread, pit_cy, 0, pit_cx + spread, pit_cy, 0)
        };

        // Ground shadow ellipses beneath tumbling dice on the felt
        if h1 > 1 {
            canvas.fill_ellipse_hd(dx1 * 2 + 1, pit_cy + die_size / 2 + 2, die_size, 2, rgb(7, 16, 12));
        }
        if h2 > 1 {
            canvas.fill_ellipse_hd(dx2 * 2 + 1, pit_cy + die_size / 2 + 2, die_size, 2, rgb(7, 16, 12));
        }

        draw_die_px(canvas, dx1, dy1, die_size, self.disp_d1, false, self.rolling);
        draw_die_px(canvas, dx2, dy2, die_size, self.disp_d2, false, self.rolling);

        // Big sculpted sum readout right between dice when roomy
        let cur_sum = self.disp_d1 + self.disp_d2;
        if !self.rolling {
            let sum_col = match (self.bet_type, self.point, cur_sum) {
                (CrapsBet::Place, _, s) if s == self.place_target() => th.good,
                (CrapsBet::Hardways, _, s) if s == self.hard_target() && self.disp_d1 == self.disp_d2 => th.gold,
                (_, None, 7 | 11) => th.good,
                (_, None, 2 | 3 | 12) => th.bad,
                (_, Some(p), s) if s == p => th.gold,
                (_, _, 7) => th.bad,
                _ => th.text,
            };
            if table_w >= 110 && pit_h >= 12 {
                let sum_txt = format!("{}", cur_sum);
                let sx = if table_w >= 160 && pit_h >= 18 { 2 } else { 1 };
                draw_big_centered(
                    canvas,
                    pit_cx,
                    pit_cy - (7 * sx) / 2,
                    &sum_txt,
                    sx,
                    sx,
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
                (_, CrapsBet::Field) => (
                    "ПОБЕДА: 2,12 (×2) · 3,4,9,10,11 (1:1)".into(),
                    "ПРОИГРЫШ: 5, 6, 7, 8".into(),
                ),
                (_, CrapsBet::Place) => (
                    format!(
                        "ПОБЕДА: {} ({})",
                        self.place_target(),
                        Self::place_odds_label(self.place_target())
                    ),
                    "ПРОИГРЫШ: 7".into(),
                ),
                (_, CrapsBet::Hardways) => {
                    let t = self.hard_target();
                    let half = t / 2;
                    (
                        format!("ПОБЕДА: {}+{} ({}:1)", half, half, Self::hard_mult(t)),
                        format!("ПРОИГРЫШ: 7 или лёгкая {}", t),
                    )
                }
                (None, CrapsBet::Pass) => ("ПОБЕДА: 7, 11".into(), "ПРОИГРЫШ: 2, 3, 12".into()),
                (None, CrapsBet::DontPass) => (
                    "ПОБЕДА: 2, 3 (12 ничья)".into(),
                    "ПРОИГРЫШ: 7, 11".into(),
                ),
                (Some(p), CrapsBet::Pass) => (format!("ПОБЕДА: ПОЙНТ {}", p), "ПРОИГРЫШ: 7".into()),
                (Some(p), CrapsBet::DontPass) => {
                    ("ПОБЕДА: ВЫБЕЙ 7".into(), format!("ПРОИГРЫШ: {}", p))
                }
            };
            let w_len = win_s.chars().count() + 2;
            let l_len = lose_s.chars().count() + 2;
            let tot_l = w_len + 3 + l_len;
            let sx = tx0 + table_w.saturating_sub(tot_l) / 2;
            let u = canvas.put_pill(sx, rule_row, &win_s, th.bg, CASINO_GREEN, true);
            canvas.put_pill(
                sx + u + 3,
                rule_row,
                &lose_s,
                rgb(250, 244, 240),
                CASINO_RED,
                true,
            );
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

        // --- 3. LOWER 5 BETTING ZONES (PASS / DON'T PASS / FIELD / PLACE / HARDWAYS) ---
        let bet_top = pit_bot + 1;
        let place_t = self.place_target();
        let hard_t = self.hard_target();
        let place_title = format!("[4] PLACE {} ({})", place_t, Self::place_odds_label(place_t));
        let hard_title = format!("[5] HARD {} ({}:1)", hard_t, Self::hard_mult(hard_t));
        let hard_sub = format!("Дубль {}+{} до 7 [Z]", hard_t / 2, hard_t / 2);

        let cards: [(CrapsBet, String, String); 5] = [
            (
                CrapsBet::Pass,
                "[1] PASS LINE".into(),
                "1:1 · 7/11 или Пойнт".into(),
            ),
            (
                CrapsBet::DontPass,
                "[2] DON'T PASS".into(),
                "1:1 · 2/3 или 7".into(),
            ),
            (
                CrapsBet::Field,
                "[3] FIELD".into(),
                "1 бросок · 2/12 ×2".into(),
            ),
            (
                CrapsBet::Place,
                place_title,
                format!("Число {} до 7 [Z]", place_t),
            ),
            (CrapsBet::Hardways, hard_title, hard_sub),
        ];

        let locked = self.round_locked();
        for (i, (bt, title, sub)) in cards.iter().enumerate() {
            let (cx, cy, cw, ch) = if two_row_bets {
                let r_h = (bet_h / 2).max(3);
                if i < 3 {
                    let cw = (table_w.saturating_sub(2)) / 3;
                    (tx0 + i * (cw + 1), bet_top, cw, r_h)
                } else {
                    let cw = (table_w.saturating_sub(1)) / 2;
                    (tx0 + (i - 3) * (cw + 1), bet_top + r_h, cw, bet_h.saturating_sub(r_h).max(3))
                }
            } else {
                let gap_c = 1usize;
                let cw = (table_w.saturating_sub(gap_c * 4)) / 5;
                (tx0 + i * (cw + gap_c), bet_top, cw, bet_h)
            };

            let selected = self.bet_type == *bt;
            let locked_out = locked && !selected;
            let bg = if selected {
                lerp_rgb(th.panel, th.gold, 0.18)
            } else if locked_out {
                scale_rgb(th.panel, 0.72)
            } else {
                lerp_rgb(rgb(18, 48, 36), th.panel, 0.45)
            };
            let bdr = if selected {
                th.gold
            } else if locked_out {
                scale_rgb(th.border, 0.5)
            } else {
                th.border
            };
            if selected {
                canvas.draw_focus_panel(cx, cy, cw, ch, bg, bdr);
            } else {
                canvas.draw_panel(cx, cy, cw, ch, bg, bdr, None, false);
            }

            canvas.put_text_centered(
                cx + 1,
                cw.saturating_sub(2),
                cy + 1,
                title,
                if selected { th.gold } else if locked_out { th.muted } else { th.text },
                Some(bg),
                selected,
            );

            if ch >= 5 {
                canvas.put_text_centered(
                    cx + 1,
                    cw.saturating_sub(2),
                    cy + 2,
                    sub,
                    th.muted,
                    Some(bg),
                    false,
                );
                let stake_line = if selected {
                    if self.odds_stake > 0 {
                        format!("{} + Odds {}", fmt_rub(self.planned_stake()), fmt_rub(self.odds_stake))
                    } else {
                        format!("Ставка: {}", fmt_rub(self.planned_stake()))
                    }
                } else if locked_out {
                    "Ждёт раунд".into()
                } else {
                    "Выбрать [1-5]".into()
                };
                canvas.put_text_centered(
                    cx + 1,
                    cw.saturating_sub(2),
                    cy + ch - 2,
                    &stake_line,
                    if selected { th.good } else { th.muted },
                    Some(bg),
                    selected,
                );
            }

            // 3D HD chip stack or marker on selected zone!
            if selected && self.planned_stake() > 0 {
                if ch >= 7 && cw >= 28 {
                    draw_chip_stack_px(
                        canvas,
                        (cx + 4) as i32,
                        ((cy + ch - 2) * 2) as i32,
                        self.planned_stake(),
                        "",
                    );
                } else if ch >= 4 && cw >= 16 {
                    draw_mini_chip_hd(
                        canvas,
                        ((cx + cw - 4) * 2) as i32,
                        ((cy + 1) * 2 + 1) as i32,
                        self.planned_stake(),
                    );
                }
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
            if !locked {
                btns.push(ActionBtn::normal(
                    "←/→",
                    if compact { "Ставка" } else { "Размер ставки" },
                    th.gold,
                ));
                btns.push(ActionBtn::normal(
                    "1-5/↑↓",
                    if compact { "Зона" } else { "Зона стола" },
                    th.accent2,
                ));
                if matches!(self.bet_type, CrapsBet::Place | CrapsBet::Hardways) {
                    btns.push(ActionBtn::normal("Z", "Сменить число", th.accent));
                }
            } else if self.point.is_some()
                && matches!(self.bet_type, CrapsBet::Pass | CrapsBet::DontPass)
                && (self.bankroll > 0 || self.odds_stake > 0)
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
                "Классический крэпс Лас-Вегаса: Pass Line, Field, Place и Hardways!",
                &[
                    ("PASS", th.good, "Фаза 1 (Come-Out): 7/11 победа, 2/3/12 крэпс, иначе ПОЙНТ"),
                    ("ПОЙНТ", th.gold, "Фаза 2: золотая шайба ON — выброси Пойнт раньше 7!"),
                    ("HARD", th.accent, "Place (до 9:5) и Hardways дубли (до 9:1) — нажми [Z]!"),
                ],
                &[
                    ("Space / Enter", "Бросить две 3D-кости"),
                    ("← / →", "Размер ставки (10–500 ₽)"),
                    ("1-5 / ↑↓", "Pass / Don't Pass / Field / Place / Hardways"),
                    ("Z", "Free Odds на Пойнт или число для Place/Hardways"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: VEGAS CRAPS",
                &[
                    "ФАЗА 1 (COME-OUT) — PASS LINE: 7/11 победа, 2/3/12 крэпс, 4..10 = ПОЙНТ.",
                    "ФАЗА 2 (ПОЙНТ [N]): золотая шайба ON на числе — выбей Пойнт раньше 7!",
                    "DON'T PASS (1:1): наоборот (2/3 победа, 12 ничья, на Пойнте ждём 7).",
                    "FIELD: один бросок — 2/12 платят ×2; 3,4,9,10,11 платят 1:1.",
                    "PLACE [4..10]: выброси выбранное число ([Z]) раньше 7 (7:6, 7:5, 9:5).",
                    "HARDWAYS [4,6,8,10]: поймай дубль (2+2..5+5) раньше 7 или лёгкой суммы (7:1 / 9:1)!",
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
