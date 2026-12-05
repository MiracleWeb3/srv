//! Vegas Craps — 64-bit HD Monte Carlo felt table with PASS LINE / DON'T PASS / FIELD / PLACE / HARDWAYS,
//! 3D beveled tumbling HD dice with wall-bounce physics, gleaming golden ON/OFF puck marker,
//! and crystal-clear Russian phase banners ("ФАЗА 1: COME-OUT" / "ФАЗА 2: ПОЙНТ [N]")!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::kits::{draw_chip_stack_px, draw_die_px};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_chip_stack, mesh_die, mesh_sphere};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    chip_color, die_glyph, draw_mini_chip_hd, draw_signature_table, fmt_cur, fmt_rub, hud_banner,
    hud_help_overlay, hud_start_overlay, stage_bounds, ZoomCtrl, CASINO_GREEN, CASINO_RED,
    CHIP_STEPS, GOLD_TRIM, WOOD_RAIL,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
    lang: Lang,
    zoom: ZoomCtrl,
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
    last_msg_en: String,
    last_col: Rgb,
    streak: i32,
    history: Vec<u8>,

    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl CrapsGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[1];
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
            last_msg_en: String::new(),
            last_col: th.gold,
            streak: 0,
            history: vec![7, 6, 11, 8, 4],
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        }
    }

    fn set_msg(&mut self, ru: impl Into<String>, en: impl Into<String>, col: Rgb) {
        self.last_msg = ru.into();
        self.last_msg_en = en.into();
        self.last_col = col;
    }

    fn clear_msg(&mut self) {
        self.last_msg.clear();
        self.last_msg_en.clear();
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

    fn stage_banner_lang(&self, lang: Lang) -> (String, Rgb) {
        if self.bankroll == 0 && self.active_stake == 0 && !self.rolling {
            return (
                tr(
                    lang,
                    "Банк пуст — нажми [R] для бесплатного пополнения 1 000 ₽!",
                    "Out of chips — press [R] for a free $1 000 refill!",
                )
                .into(),
                self.theme.bad,
            );
        }
        if self.rolling {
            return (
                tr(
                    lang,
                    "Кости летят по сукну и отскакивают от борта...",
                    "Dice tumbling across the velvet felt...",
                )
                .into(),
                self.theme.accent,
            );
        }
        if !self.last_msg.is_empty() {
            let txt = match lang {
                Lang::Ru => self.last_msg.clone(),
                Lang::En => {
                    if self.last_msg_en.is_empty() {
                        self.last_msg.clone()
                    } else {
                        self.last_msg_en.clone()
                    }
                }
            };
            return (txt, self.last_col);
        }
        match self.bet_type {
            CrapsBet::Field => (
                tr(
                    lang,
                    "FIELD (1 бросок): 2 и 12 платят ×2 · 3,4,9,10,11 (1:1) · 5-8 мимо",
                    "FIELD (1 roll): 2 & 12 pay 2× · 3,4,9,10,11 pay 1:1 · 5-8 lose",
                )
                .into(),
                self.theme.accent,
            ),
            CrapsBet::Place => {
                let t = self.place_target();
                let odds = Self::place_odds_label(t);
                (
                    match lang {
                        Lang::Ru => format!("PLACE [{}] ({}) — выброси {} раньше 7! ([Z] сменить число)", t, odds, t),
                        Lang::En => format!("PLACE [{}] ({}) — roll {} before 7! ([Z] change number)", t, odds, t),
                    },
                    self.theme.gold,
                )
            }
            CrapsBet::Hardways => {
                let t = self.hard_target();
                let h = t / 2;
                let m = Self::hard_mult(t);
                (
                    match lang {
                        Lang::Ru => format!("HARDWAYS [{}] ({}:1) — нужен дубль {}+{} раньше 7 или лёгкой {}! ([Z] число)", t, m, h, h, t),
                        Lang::En => format!("HARDWAYS [{}] ({}:1) — roll double {}+{} before 7 or easy {}! ([Z] target)", t, m, h, h, t),
                    },
                    self.theme.warn,
                )
            }
            CrapsBet::Pass => match self.point {
                None => (
                    tr(
                        lang,
                        "ФАЗА 1: COME-OUT — 7/11 победа, 2/3/12 крэпс, иначе ПОЙНТ",
                        "PHASE 1: COME-OUT — 7/11 wins, 2/3/12 craps, else sets POINT",
                    )
                    .into(),
                    self.theme.gold,
                ),
                Some(p) => (
                    match lang {
                        Lang::Ru => format!("ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7 ([Z] Free Odds)", p, p),
                        Lang::En => format!("PHASE 2: POINT [{}] — hit {} before 7 ([Z] Free Odds)", p, p),
                    },
                    self.theme.gold,
                ),
            },
            CrapsBet::DontPass => match self.point {
                None => (
                    tr(
                        lang,
                        "ФАЗА 1: COME-OUT (Против) — 2/3 победа, 7/11 проигрыш, 12 ничья",
                        "PHASE 1: COME-OUT (Don't Pass) — 2/3 wins, 7/11 loses, 12 push",
                    )
                    .into(),
                    self.theme.accent2,
                ),
                Some(p) => (
                    match lang {
                        Lang::Ru => format!("ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {} ([Z] Free Odds)", p, p),
                        Lang::En => format!("PHASE 2: POINT [{}] — roll 7 before {} ([Z] Free Odds)", p, p),
                    },
                    self.theme.accent2,
                ),
            },
        }
    }

    fn stage_banner(&self) -> (String, Rgb) {
        self.stage_banner_lang(Lang::Ru)
    }

    fn handle_z_action(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.bet_type == CrapsBet::Place && !self.round_locked() {
            self.place_idx = (self.place_idx + 1) % POINT_NUMS.len();
            let t = self.place_target();
            let odds = Self::place_odds_label(t);
            self.set_msg(
                format!("Выбран PLACE [{}] (выплата {})", t, odds),
                format!("Selected PLACE [{}] (pays {})", t, odds),
                self.theme.gold,
            );
            sfx.play(SfxKind::Select);
            return;
        }
        if self.bet_type == CrapsBet::Hardways && !self.round_locked() {
            self.hard_idx = (self.hard_idx + 1) % HARD_NUMS.len();
            let t = self.hard_target();
            let h = t / 2;
            let m = Self::hard_mult(t);
            self.set_msg(
                format!("Выбран HARDWAYS [{}] (дубль {}+{}, выплата {}:1)", t, h, h, m),
                format!("Selected HARDWAYS [{}] (double {}+{}, pays {}:1)", t, h, h, m),
                self.theme.gold,
            );
            sfx.play(SfxKind::Select);
            return;
        }
        if self.point.is_none() || !matches!(self.bet_type, CrapsBet::Pass | CrapsBet::DontPass) {
            return;
        }
        if self.odds_stake > 0 {
            self.bankroll += self.odds_stake;
            self.odds_stake = 0;
            self.set_msg(
                "Ставка Free Odds снята и возвращена в банк",
                "Free Odds bet removed and returned to bankroll",
                self.theme.accent2,
            );
            sfx.play(SfxKind::Select);
        } else {
            let add = self.active_stake.min(self.bankroll);
            if add > 0 {
                self.bankroll -= add;
                self.odds_stake = add;
                self.set_msg(
                    format!("Добавлены Free Odds {} (честные шансы без комиссии казино!)", fmt_rub(add)),
                    format!("Added Free Odds {} (true odds, zero house edge!)", fmt_cur(Lang::En, add)),
                    self.theme.gold,
                );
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
                self.set_msg(
                    "Банк пуст — нажми [R] для 1 000 ₽!",
                    "Bankroll empty — press [R] for $1 000!",
                    self.theme.bad,
                );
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
        self.clear_msg();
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
                        self.set_msg(
                            format!("Выпало {}! ДВОЙНОЙ FIELD (×2): +{}", sum, fmt_rub(stake * 2)),
                            format!("Rolled {}! DOUBLE FIELD (2×): +{}", sum, fmt_cur(Lang::En, stake * 2)),
                            self.theme.gold,
                        );
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(stake * 2)), sfx);
                    }
                    3 | 4 | 9 | 10 | 11 => {
                        self.bankroll += stake * 2;
                        self.streak += 1;
                        self.set_msg(
                            format!("Выпало {}! FIELD сыграл: +{}", sum, fmt_rub(stake)),
                            format!("Rolled {}! FIELD wins: +{}", sum, fmt_cur(Lang::En, stake)),
                            self.theme.good,
                        );
                        self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                    }
                    _ => {
                        self.streak = 0;
                        self.set_msg(
                            format!("Выпало {} · FIELD мимо (нужны 2,3,4,9,10,11,12)", sum),
                            format!("Rolled {} · FIELD missed (need 2,3,4,9,10,11,12)", sum),
                            self.theme.bad,
                        );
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
                    self.set_msg(
                        format!("PLACE [{}] СЫГРАЛ ({})! Выигрыш +{}", target, Self::place_odds_label(target), fmt_rub(prof)),
                        format!("PLACE [{}] HIT ({})! Won +{}", target, Self::place_odds_label(target), fmt_cur(Lang::En, prof)),
                        self.theme.good,
                    );
                    self.celebrate(cx, cy, format!("+{}", fmt_rub(prof)), sfx);
                } else if sum == 7 {
                    self.active_stake = 0;
                    self.streak = 0;
                    self.set_msg(
                        format!("СЕМЁРКА (7 OUT)! Ставка PLACE [{}] сгорела", target),
                        format!("SEVEN OUT! PLACE [{}] bet lost", target),
                        self.theme.bad,
                    );
                    self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.7, 0.3), 24, self.theme.bad);
                    sfx.play(SfxKind::Crash);
                } else {
                    self.set_msg(
                        format!("Выпало {} — бросаем дальше! Цель: PLACE [{}] раньше 7", sum, target),
                        format!("Rolled {} — keep rolling! Target: PLACE [{}] before 7", sum, target),
                        self.theme.accent2,
                    );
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
                    self.set_msg(
                        format!("HARD {} ({}+{})!! МЕГА-КУШ {}:1 → +{}!", target, h, h, m, fmt_rub(prof)),
                        format!("HARD {} ({}+{})!! JACKPOT {}:1 → +{}!", target, h, h, m, fmt_cur(Lang::En, prof)),
                        self.theme.gold,
                    );
                    self.celebrate(cx, cy, format!("HARD! +{}", fmt_rub(prof)), sfx);
                } else if sum == 7 || (sum == target && !is_double) {
                    self.active_stake = 0;
                    self.streak = 0;
                    if sum == 7 {
                        self.set_msg(
                            format!("СЕМЁРКА (7)! Ставка HARD {} проиграла", target),
                            format!("SEVEN (7)! HARD {} bet lost", target),
                            self.theme.bad,
                        );
                    } else {
                        self.set_msg(
                            format!("Лёгкая {} ({}+{}) — ставка HARD {} сгорела!", target, self.d1, self.d2, target),
                            format!("Easy {} ({}+{}) — HARD {} bet lost!", target, self.d1, self.d2, target),
                            self.theme.bad,
                        );
                    }
                    self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.7, 0.3), 24, self.theme.bad);
                    sfx.play(SfxKind::Crash);
                } else {
                    self.set_msg(
                        format!("Выпало {} ({}+{}) — продолжаем! Ловим дубль {}+{}", sum, self.d1, self.d2, h, h),
                        format!("Rolled {} ({}+{}) — roll again for double {}+{}", sum, self.d1, self.d2, h, h),
                        self.theme.accent2,
                    );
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
                                self.set_msg(
                                    format!("НАТУРАЛ {}! Победа в фазе COME-OUT: +{}", sum, fmt_rub(stake)),
                                    format!("NATURAL {}! Come-Out winner: +{}", sum, fmt_cur(Lang::En, stake)),
                                    self.theme.good,
                                );
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                            } else {
                                self.streak = 0;
                                self.set_msg(
                                    format!("Выпало {} — Don't Pass проиграл в COME-OUT", sum),
                                    format!("Rolled {} — Don't Pass lost on Come-Out", sum),
                                    self.theme.bad,
                                );
                                sfx.play(SfxKind::Hit);
                            }
                        }
                        2 | 3 | 12 => {
                            let stake = self.active_stake;
                            self.active_stake = 0;
                            if is_pass {
                                self.streak = 0;
                                self.set_msg(
                                    format!("КРЭПС {}! Ставка Pass Line сгорела", sum),
                                    format!("CRAPS {}! Pass Line bet lost", sum),
                                    self.theme.bad,
                                );
                                sfx.play(SfxKind::Hit);
                            } else if sum == 12 {
                                self.bankroll += stake;
                                self.set_msg(
                                    "Выпало 12 — Ничья (Push), ставка возвращена!",
                                    "Rolled 12 — Push! Stake returned to bankroll",
                                    self.theme.warn,
                                );
                                sfx.play(SfxKind::Coin);
                            } else {
                                self.bankroll += stake * 2;
                                self.streak += 1;
                                self.set_msg(
                                    format!("КРЭПС {}! Don't Pass побеждает: +{}", sum, fmt_rub(stake)),
                                    format!("CRAPS {}! Don't Pass wins: +{}", sum, fmt_cur(Lang::En, stake)),
                                    self.theme.good,
                                );
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(stake)), sfx);
                            }
                        }
                        p => {
                            self.point = Some(p);
                            if is_pass {
                                self.set_msg(
                                    format!("ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7!", p, p),
                                    format!("PHASE 2: POINT [{}] — hit {} before 7!", p, p),
                                    self.theme.gold,
                                );
                            } else {
                                self.set_msg(
                                    format!("ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {}!", p, p),
                                    format!("PHASE 2: POINT [{}] — roll 7 before {}!", p, p),
                                    self.theme.gold,
                                );
                            }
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
                                self.set_msg(
                                    format!("ПОЙНТ [{}] ВЫБИТ! Победа: +{}", p, fmt_rub(total_profit)),
                                    format!("POINT [{}] MADE! Winner: +{}", p, fmt_cur(Lang::En, total_profit)),
                                    self.theme.good,
                                );
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(total_profit)), sfx);
                            } else {
                                self.streak = 0;
                                self.set_msg(
                                    format!("Выпал ПОЙНТ [{}] — Don't Pass проиграл", p),
                                    format!("POINT [{}] hit — Don't Pass lost", p),
                                    self.theme.bad,
                                );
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
                                self.set_msg(
                                    format!("СЕМЁРКА (7 OUT)! Не успели выбить ПОЙНТ [{}]", p),
                                    format!("SEVEN OUT! Missed POINT [{}]", p),
                                    self.theme.bad,
                                );
                                self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.7, 0.3), 24, self.theme.bad);
                                sfx.play(SfxKind::Crash);
                            } else {
                                let o_prof = if odds > 0 { self.odds_profit(p, odds, false) } else { 0 };
                                let total_profit = stake + o_prof;
                                self.bankroll += stake * 2 + odds + o_prof;
                                self.streak += 1;
                                self.set_msg(
                                    format!("СЕМЁРКА (7)! Don't Pass выигрывает: +{}", fmt_rub(total_profit)),
                                    format!("SEVEN (7)! Don't Pass wins: +{}", fmt_cur(Lang::En, total_profit)),
                                    self.theme.good,
                                );
                                self.celebrate(cx, cy, format!("+{}", fmt_rub(total_profit)), sfx);
                            }
                        } else {
                            if is_pass {
                                self.set_msg(
                                    format!("Выпало {} · ФАЗА 2: ПОЙНТ [{}] — выброси {} раньше 7", sum, p, p),
                                    format!("Rolled {} · POINT [{}] — hit {} before 7", sum, p, p),
                                    self.theme.accent2,
                                );
                            } else {
                                self.set_msg(
                                    format!("Выпало {} · ФАЗА 2: ПОЙНТ [{}] — жди 7 раньше {}", sum, p, p),
                                    format!("Rolled {} · POINT [{}] — roll 7 before {}", sum, p, p),
                                    self.theme.accent2,
                                );
                            }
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
        self.particles3d.spawn_sparks(
            &mut self.rng,
            Vec3::new(0.0, 0.9, 0.35),
            30,
            self.theme.gold,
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
        self.set_msg(
            "Банк пополнен: 1 000 ₽ · ФАЗА 1: COME-OUT!",
            "Bankroll refilled: $1 000 · PHASE 1: COME-OUT!",
            self.theme.good,
        );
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
                    10..=14 => {
                        if !self.rolling && !self.round_locked() {
                            self.bet_type = CrapsBet::from_index((id - 10) as usize);
                            self.clear_msg();
                            sfx.play(SfxKind::Select);
                        }
                    }
                    20 => self.on_key(Key::Left, sfx),
                    21 => self.on_key(Key::Right, sfx),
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
                if !self.rolling && !self.round_locked() {
                    self.bet_idx = self.bet_idx.saturating_sub(1);
                    self.clear_msg();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling && !self.round_locked() {
                    self.bet_idx = (self.bet_idx + 1).min(CHIP_STEPS.len() - 1);
                    self.clear_msg();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 4);
                    self.clear_msg();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index(self.bet_type.index() + 1);
                    self.clear_msg();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=5).contains(&d) => {
                if !self.rolling && !self.round_locked() {
                    self.bet_type = CrapsBet::from_index((d - 1) as usize);
                    self.clear_msg();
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
        self.zoom.step(dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let pulse = 0.5 + 0.5 * (self.t * 4.8).sin();

        // Velvet green Vegas Craps 3D table with mahogany bumper rail & warm lamp
        Table3D::setup(
            scene,
            th,
            rgb(24, 96, 64),
            rgb(126, 72, 42),
            rgb(252, 214, 128),
            11,
            6,
        );
        scene.camera.zoom = self.zoom.current;
        scene.camera.target = Vec3::new(0.0, 0.20, 0.35);

        // 6 Point Box pedestals along the back felt rail (4, 5, 6, 8, 9, 10)
        let mut active_puck_x = -4.9f32;
        for (i, &pnum) in POINT_NUMS.iter().enumerate() {
            let bx = -3.4 + i as f32 * 1.48;
            let is_pt = self.point == Some(pnum);
            let is_place = self.bet_type == CrapsBet::Place && self.place_target() == pnum;
            if is_pt {
                active_puck_x = bx;
            }
            let box_col = if is_pt {
                lerp_rgb(GOLD_TRIM, rgb(255, 246, 200), 0.35 * pulse)
            } else if is_place {
                rgb(64, 158, 126)
            } else {
                rgb(36, 118, 82)
            };
            let tile = mesh_box(1.16, 0.14, 0.90, 2, box_col, MaterialRamp::Felt, if is_pt { 0.42 } else { 0.12 });
            scene.emit_mesh(&tile, Vec3::new(bx, 0.08, -2.15), 0.0, 1.0, 0.72, None);
        }

        // Glowing 3D ON/OFF Point Puck (`mesh_sphere` + collar disc)
        let puck_on = self.point.is_some();
        let puck_pos = Vec3::new(active_puck_x, if puck_on { 0.34 } else { 0.20 }, -2.15);
        let puck_col = if puck_on { rgb(252, 242, 210) } else { rgb(68, 76, 98) };
        let puck_disc = mesh_box(
            0.84,
            0.14,
            0.84,
            2,
            if puck_on { GOLD_TRIM } else { rgb(52, 58, 74) },
            MaterialRamp::Metal,
            if puck_on { 0.55 } else { 0.08 },
        );
        let puck_dome = mesh_sphere(
            0.40,
            48,
            puck_col,
            MaterialRamp::Metal,
            if puck_on { 0.65 } else { 0.12 },
        );
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(puck_pos.x, 0.0, puck_pos.z),
            radius: 0.52,
            height: 0.85,
        });
        scene.emit_mesh(&puck_disc, Vec3::new(puck_pos.x, 0.16, puck_pos.z), 0.0, 1.0, 0.70, None);
        scene.emit_mesh(&puck_dome, puck_pos, 0.0, 1.0, 0.72, None);
        if puck_on {
            scene.add_light(PointLight {
                pos: Vec3::new(puck_pos.x, 1.35, puck_pos.z),
                color: rgb(255, 218, 114),
                radius: 4.5,
                intensity: 1.45 + 0.35 * pulse,
            });
            scene.emit_world_glow(puck_pos, 1.45, GOLD_TRIM, 0.30 + 0.10 * pulse);
        }

        // Twin tumbling 3D shaded ASCII dice with realistic throw, wall-bounce & cast shadows!
        let p = if self.rolling {
            (self.roll_t / self.roll_dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let bounce_env = if self.rolling { 1.0 - p } else { 0.0 };
        let throw_x = if self.rolling {
            if p < 0.55 {
                let q = p / 0.55;
                -3.6 + q * 6.4
            } else {
                let q = (p - 0.55) / 0.45;
                2.8 - q * 2.8
            }
        } else {
            0.0
        };

        let dice_specs = [
            (self.disp_d1, -1.15f32, 0.30f32, 0.0f32, rgb(248, 240, 224), CASINO_RED),
            (self.disp_d2, 1.15f32, 0.52f32, 1.35f32, rgb(246, 236, 220), rgb(218, 56, 72)),
        ];
        let is_double = !self.rolling && self.disp_d1 == self.disp_d2;
        for &(face, rest_x, rest_z, phase_off, body_col, pip_col) in &dice_specs {
            let hop = if self.rolling {
                (p * PI * 3.0 + phase_off).sin().abs() * 2.15 * bounce_env
            } else {
                0.0
            };
            let dx = rest_x + throw_x * 0.85 + if self.rolling { (p * 11.0 + phase_off).cos() * 0.35 * bounce_env } else { 0.0 };
            let dz = rest_z + if self.rolling { (p * 9.0 + phase_off).sin() * 0.55 * bounce_env } else { 0.0 };
            let dy = 0.52 + hop;
            let (rx, ry, rz) = if self.rolling {
                let spin = (1.0 - p) * 14.0;
                (spin + phase_off, spin * 1.25 + phase_off, spin * 0.85)
            } else {
                (0.0, (phase_off * 0.22 - 0.14) + (self.t * 0.6).sin() * 0.02, 0.0)
            };

            let die_pos = Vec3::new(dx, dy, dz);
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(dx, 0.0, dz),
                radius: (0.72 - hop * 0.12).clamp(0.35, 0.78),
                height: 1.05 + hop * 0.45,
            });
            let glow_col = if is_double { th.gold } else { rgb(252, 218, 138) };
            scene.emit_world_glow(die_pos, 1.25, glow_col, if is_double { 0.28 } else { 0.14 });
            let die_mesh = mesh_die(face, rx, ry, rz, body_col, pip_col);
            scene.emit_mesh(&die_mesh, die_pos, 0.0, 1.22, 0.78, None);
        }

        // 3D Chip Stacks: active bet stack, Free Odds stack, and player bankroll towers
        let stake = self.planned_stake();
        if stake > 0 {
            let layers = ((stake / 25).max(1) as usize).min(9);
            let stack = mesh_chip_stack(layers, chip_color(stake));
            let sp = Vec3::new(-4.1, 0.05, 1.35);
            scene.add_shadow(ShadowCaster { pos: sp, radius: 0.48, height: 0.3 + layers as f32 * 0.12 });
            scene.emit_mesh(&stack, sp, 0.0, 1.05, 0.76, None);
            scene.emit_world_glow(sp, 1.05, chip_color(stake), 0.18);
        }
        if self.odds_stake > 0 {
            let layers = ((self.odds_stake / 25).max(1) as usize).min(8);
            let stack = mesh_chip_stack(layers, GOLD_TRIM);
            let sp = Vec3::new(-3.2, 0.05, 1.45);
            scene.add_shadow(ShadowCaster { pos: sp, radius: 0.45, height: 0.3 + layers as f32 * 0.12 });
            scene.emit_mesh(&stack, sp, 0.0, 1.0, 0.75, None);
        }
        if self.bankroll > 0 {
            for (idx, &(bx, div, col)) in [
                (4.15f32, 200i64, rgb(168, 98, 224)),
                (5.05f32, 100i64, rgb(72, 148, 228)),
            ]
            .iter()
            .enumerate()
            {
                let cnt = ((self.bankroll / div).clamp(1, 8)) as usize;
                let sp = Vec3::new(bx, 0.04, 1.35 - idx as f32 * 0.15);
                scene.add_shadow(ShadowCaster { pos: sp, radius: 0.44, height: 0.25 + cnt as f32 * 0.11 });
                let stack = mesh_chip_stack(cnt, col);
                scene.emit_mesh(&stack, sp, 0.0, 1.0, 0.75, None);
            }
        }

        self.particles3d.render(scene);

        // --- CRISP BILINGUAL HUD & CLICKABLE CONTROLS ---
        let pt_lbl = match self.point {
            Some(pt) => format!("{} [{}]", tr(lang, "ПОЙНТ ON", "POINT ON"), pt),
            None => tr(lang, "OFF (Come-Out)", "OFF (Come-Out)").into(),
        };
        let sum_now = self.disp_d1 + self.disp_d2;
        CardHud::top_bar(
            scene,
            th,
            "VEGAS CRAPS",
            format!(
                "{}: {}  ·  {}: {}  ·  {}",
                tr(lang, "БАНК", "BANK"),
                fmt_cur(lang, self.bankroll),
                tr(lang, "СТАВКА", "BET"),
                fmt_cur(lang, stake + self.odds_stake),
                pt_lbl
            ),
            format!(
                "{}+{} = {}  ·  {}: {}",
                die_glyph(self.disp_d1),
                die_glyph(self.disp_d2),
                sum_now,
                tr(lang, "СЕРИЯ", "STREAK"),
                self.streak
            ),
        );
        let (banner_txt, banner_col) = self.stage_banner_lang(lang);
        hud_banner(scene, th, &banner_txt, banner_col);

        // Point bar readout + Roll History strip at upper edges
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.138,
            w: 0.30,
            h: 0.052,
            bg: th.panel,
            border: Some(th.border),
            alpha: 0.84,
            radius: 5.0,
        });
        let hist: String = self.history.iter().take(7).map(|n| format!("{}", n)).collect::<Vec<_>>().join(" · ");
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.164,
            text: format!("{}: {}", tr(lang, "БРОСКИ", "ROLLS"), hist),
            color: th.text,
            size: 12.0,
            bold: false,
            align: HudAlign::Left,
        });

        // Point Numbers indicator strip (top-right)
        let pts_txt: String = POINT_NUMS
            .iter()
            .map(|&n| if self.point == Some(n) { format!("[{}]", n) } else { format!(" {} ", n) })
            .collect::<Vec<_>>()
            .join(" ");
        scene.hud_box(HudBox {
            x: 0.65,
            y: 0.138,
            w: 0.335,
            h: 0.052,
            bg: th.panel,
            border: Some(if puck_on { th.gold } else { th.border }),
            alpha: 0.86,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.817,
            y: 0.164,
            text: format!("{}: {}", tr(lang, "ПОЙНТЫ", "POINTS"), pts_txt),
            color: if puck_on { th.gold } else { th.muted },
            size: 12.5,
            bold: puck_on,
            align: HudAlign::Center,
        });

        // Row 1 (y = 0.735): 5 Bet Type buttons (Pass / Don't Pass / Field / Place / Hardways)
        let bet_btns: [(CrapsBet, String, Rgb); 5] = [
            (CrapsBet::Pass, tr(lang, "[1] PASS LINE", "[1] PASS LINE").into(), CASINO_GREEN),
            (CrapsBet::DontPass, tr(lang, "[2] DON'T PASS", "[2] DON'T PASS").into(), rgb(88, 126, 178)),
            (CrapsBet::Field, tr(lang, "[3] FIELD 1×/2×", "[3] FIELD 1×/2×").into(), th.accent),
            (
                CrapsBet::Place,
                format!("[4] PLACE {} ({})", self.place_target(), Self::place_odds_label(self.place_target())),
                th.gold,
            ),
            (
                CrapsBet::Hardways,
                format!("[5] HARD {} ({}:1)", self.hard_target(), Self::hard_mult(self.hard_target())),
                CASINO_RED,
            ),
        ];
        let bw = 0.187;
        for (i, (bt, label, accent)) in bet_btns.into_iter().enumerate() {
            scene.hud_button(
                0.016 + i as f32 * (bw + 0.008),
                0.735,
                bw,
                0.062,
                label,
                HitAction::Custom(10 + i as u32),
                accent,
                self.bet_type == bt,
            );
        }

        // Row 2 (y = 0.815): Bet size stepper + context Free Odds / Target button
        scene.hud_button(0.016, 0.815, 0.075, 0.058, "−", HitAction::Custom(20), th.accent2, false);
        scene.hud_box(HudBox {
            x: 0.098,
            y: 0.815,
            w: 0.22,
            h: 0.058,
            bg: th.panel,
            border: Some(th.gold),
            alpha: 0.90,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.208,
            y: 0.844,
            text: format!("{}: {}", tr(lang, "СТАВКА", "BET"), fmt_cur(lang, stake)),
            color: th.gold,
            size: 13.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_button(0.325, 0.815, 0.075, 0.058, "+", HitAction::Custom(21), th.accent2, false);

        if matches!(self.bet_type, CrapsBet::Place | CrapsBet::Hardways) && !self.round_locked() {
            scene.hud_button(
                0.425,
                0.815,
                0.28,
                0.058,
                tr(lang, "[Z] СМЕНИТЬ ЧИСЛО", "[Z] CYCLE NUMBER"),
                HitAction::Key(Key::Action),
                th.gold,
                false,
            );
        } else if self.point.is_some() && matches!(self.bet_type, CrapsBet::Pass | CrapsBet::DontPass) {
            let lbl = if self.odds_stake > 0 {
                tr(lang, "[Z] СНЯТЬ FREE ODDS", "[Z] REMOVE ODDS")
            } else {
                tr(lang, "[Z] +FREE ODDS", "[Z] +FREE ODDS")
            };
            scene.hud_button(0.425, 0.815, 0.28, 0.058, lbl, HitAction::Key(Key::Action), th.gold, self.odds_stake > 0);
        }

        // Row 3 (y = 0.892): Big Roll button (or Refill if broke)
        if self.bankroll == 0 && self.active_stake == 0 && !self.rolling {
            scene.hud_button(
                0.34,
                0.892,
                0.32,
                0.068,
                tr(lang, "[R] ПОПОЛНИТЬ 1 000 ₽", "[R] REFILL $1 000"),
                HitAction::Key(Key::Restart),
                th.good,
                true,
            );
        } else {
            let roll_lbl = if self.rolling {
                tr(lang, "КОСТИ КАТЯТСЯ...", "DICE ROLLING...")
            } else {
                tr(lang, "[Space] БРОСИТЬ КОСТИ", "[Space] ROLL DICE")
            };
            scene.hud_button(0.28, 0.892, 0.44, 0.068, roll_lbl, HitAction::Key(Key::Space), th.good, !self.rolling);
        }

        if !self.started {
            hud_start_overlay(
                scene,
                th,
                lang,
                "VEGAS CRAPS",
                tr(
                    lang,
                    "Две 3D-кости с физикой отскока, золотая шайба ON/OFF, Pass/Field/Place/Hardways!",
                    "Twin tumbling 3D dice, glowing ON/OFF Point puck, Pass, Don't Pass, Field & Hardways!",
                ),
                &[
                    tr(lang, "PASS LINE: 7/11 победа на Come-Out, затем выбей Пойнт раньше 7", "PASS LINE: 7/11 wins Come-Out, then hit Point before 7"),
                    tr(lang, "FIELD: быстрый бросок — 2 и 12 платят ×2!", "FIELD: one-roll bet — 2 & 12 pay double!"),
                    tr(lang, "PLACE & HARDWAYS: выплаты до 9:1 · Free Odds [Z]", "PLACE & HARDWAYS: payouts up to 9:1 · Free Odds [Z]"),
                ],
            );
        } else if self.show_help {
            hud_help_overlay(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: VEGAS CRAPS", "RULES: VEGAS CRAPS"),
                &[
                    tr(lang, "Come-Out (Pass): 7/11 победа, 2/3/12 крэпс, 4..10 = Пойнт.", "Come-Out (Pass): 7/11 wins, 2/3/12 craps, 4..10 sets Point."),
                    tr(lang, "Пойнт ON: выброси Пойнт раньше 7; [Z] добавляет честные Free Odds.", "Point ON: roll Point before 7; [Z] adds zero-edge Free Odds."),
                    tr(lang, "Don't Pass: 2/3 победа, 12 ничья, 7 раньше Пойнта.", "Don't Pass: 2/3 wins, 12 pushes, 7 before Point wins."),
                    tr(lang, "Field (1 бросок) · Place (до 9:5) · Hardways дубли (до 9:1).", "Field (1 roll) · Place (up to 9:5) · Hardways doubles (up to 9:1)."),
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
