//! Crazy Wheel Show — Giant 64-bit HD 54-sector studio prize wheel with overhead spotlights,
//! animated deflecting clapper, Top Slot multiplier reel (×2..×25), AND all 4 vivid HD bonus rounds:
//! Coin Flip (3D rotating coin), Pachinko (glowing 3D pegs & orb), Cash Hunt (HD icon targets),
//! and Crazy Time Mega-Flapper Wheel (3 flappers + DOUBLE/TRIPLE respins)!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::kits::{draw_chip_stack_px, draw_wheel_px};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_chip_stack, mesh_roulette_wheel, mesh_sphere};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText, MeshPoint};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    chip_color, draw_mini_chip_hd, draw_signature_table, fmt_cur, fmt_rub, hud_banner,
    hud_help_overlay, hud_start_overlay, stage_bounds, ZoomCtrl, CHIP_STEPS, GOLD_TRIM,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
        self.label_lang(Lang::Ru)
    }

    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            Sector::X1 => "×1",
            Sector::X2 => "×2",
            Sector::X5 => "×5",
            Sector::X10 => "×10",
            Sector::Bonus => tr(lang, "БОНУС", "BONUS"),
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
            Sector::Bonus => "9 секторов · 4 бонус-шоу!",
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

/// 24-segment Crazy Time Mega-Flapper Wheel slice values (`0` = DOUBLE, `-1` = TRIPLE).
const MEGA_WHEEL_BASE: [i64; 24] = [
    15, 20, 0, 25, 15, 50, 20, 10, 25, 15, 0, 30,
    20, 15, 100, 10, 25, 20, -1, 15, 50, 10, 20, 25,
];

const FLAPPER_ANGLES: [f32; 3] = [-FRAC_PI_2 - 0.50, -FRAC_PI_2, -FRAC_PI_2 + 0.50];
const FLAPPER_NAMES: [&str; 3] = ["ЗЕЛЁНЫЙ", "СИНИЙ", "ЖЁЛТЫЙ"];
const FLAPPER_NAMES_EN: [&str; 3] = ["GREEN", "BLUE", "YELLOW"];
const FLAPPER_COLS: [Rgb; 3] = [
    rgb(86, 218, 142),
    rgb(86, 178, 248),
    rgb(252, 214, 86),
];

const CASH_HUNT_ICONS: [&str; 9] = [
    "diamond", "crown", "chest", "cat", "bee", "flower", "joker", "key", "emerald",
];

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
    BonusPachinko {
        stake: i64,
        top_mult: i64,
        drop_lane: usize, // 0..5
        dropping: bool,
        orb_x: f32,       // normalized 0.0..1.0 across board
        orb_y: f32,       // normalized 0.0..1.0 top..bottom
        orb_vx: f32,
        orb_vy: f32,
        last_row: i32,
        hit_peg: Option<(usize, usize, f32)>,
        pockets: [i64; 7], // 0 = DOUBLE!
        landed_slot: Option<usize>,
        doubles: usize,
        done: bool,
    },
    BonusCashHunt {
        stake: i64,
        top_mult: i64,
        cells: [i64; 9],
        cursor: usize,
        picked: Option<usize>,
    },
    BonusCrazyTime {
        stake: i64,
        flapper: usize, // 0=Green, 1=Blue, 2=Yellow
        scale_mult: i64,
        spinning: bool,
        wheel_angle: f32,
        start_angle: f32,
        target_angle: f32,
        spin_t: f32,
        spin_dur: f32,
        last_sec: usize,
        clapper_kick: f32,
        done: bool,
        won_mult: i64,
    },
}

pub fn create_crazy_tty(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CrazyWheelGame::new(w, h))
}

struct CrazyWheelGame {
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
    cursor: usize,
    bets: [i64; 5],
    bonus_cycle: usize,

    wheel: [Sector; 54],
    wheel_colors: [Rgb; 54],
    wheel_angle: f32,
    spin_start_angle: f32,
    spin_target_angle: f32,
    spin_t: f32,
    spin_dur: f32,
    target_idx: usize,
    last_tick_idx: usize,
    clapper_kick: f32,

    // Top Slot reel
    top_sector: Sector,
    top_mult: i64,
    disp_top_sector: Sector,
    disp_top_mult: i64,
    top_locked: bool,
    top_flicker: f32,
    top_lock_flash: f32,

    phase: Phase,
    last_sector: Option<Sector>,
    history: Vec<Sector>,
    banner: String,
    banner_en: String,
    banner_col: Rgb,

    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl CrazyWheelGame {
    fn new(w: usize, h: usize) -> Self {
        let wheel = build_54_wheel();
        let mut wheel_colors = [rgb(0, 0, 0); 54];
        for i in 0..54 {
            wheel_colors[i] = wheel[i].color();
        }
        let th = THEMES[5]; // Noir Rose studio default
        let mut rng = Rng::from_time();
        let bonus_cycle = rng.range_usize(0, 4);
        Self {
            w,
            h,
            theme: th,
            lang: Lang::Ru,
            zoom: ZoomCtrl::new(1.0),
            rng,
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            bankroll: 1_000,
            best: 1_000,
            chip_idx: 2, // 50 ₽
            cursor: 0,
            bets: [0; 5],
            bonus_cycle,
            wheel,
            wheel_colors,
            wheel_angle: 0.0,
            spin_start_angle: 0.0,
            spin_target_angle: 0.0,
            spin_t: 0.0,
            spin_dur: 2.75,
            target_idx: 0,
            last_tick_idx: 0,
            clapper_kick: 0.0,
            top_sector: Sector::X5,
            top_mult: 5,
            disp_top_sector: Sector::X5,
            disp_top_mult: 5,
            top_locked: false,
            top_flicker: 0.0,
            top_lock_flash: 0.0,
            phase: Phase::Betting,
            last_sector: None,
            history: vec![Sector::X2, Sector::Bonus, Sector::X1, Sector::X5, Sector::X1],
            banner: "Выбери сектор [←/→ / 1-5], размер фишки [↑/↓] и крути шоу-колесо [Space]!".into(),
            banner_en: "Click or select sectors [1-5], adjust chip size, and spin the prize wheel [Space]!".into(),
            banner_col: th.gold,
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

    fn sector_under_pointer(&self) -> usize {
        let a = (-FRAC_PI_2 - self.wheel_angle).rem_euclid(TAU);
        ((a / TAU) * 54.0) as usize % 54
    }

    fn mega_sector_at(wheel_angle: f32, flapper_idx: usize) -> usize {
        let ang = FLAPPER_ANGLES[flapper_idx % 3];
        let a = (ang - wheel_angle).rem_euclid(TAU);
        ((a / TAU) * 24.0) as usize % 24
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
        let sec = Sector::ALL[self.cursor];
        let tot = self.total_bet();
        self.set_banner(
            format!("Фишка {} на {} · Всего на кону: {}", fmt_rub(stake), sec.label_lang(Lang::Ru), fmt_rub(tot)),
            format!("Chip {} on {} · Total stake: {}", fmt_cur(Lang::En, stake), sec.label_lang(Lang::En), fmt_cur(Lang::En, tot)),
            self.theme.gold,
        );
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
            self.set_banner(
                "Ставки сняты и возвращены в банк",
                "All bets cleared and returned to bankroll",
                self.theme.accent2,
            );
            sfx.play(SfxKind::Select);
        }
    }

    fn start_spin(&mut self, sfx: &mut Sfx) {
        if self.total_bet() == 0 {
            if !self.place_chip(sfx) {
                self.set_banner(
                    "Банк пуст — нажми [R] для 1 000 ₽!",
                    "Bankroll empty — press [R] for $1 000!",
                    self.theme.bad,
                );
                sfx.play(SfxKind::Hit);
                return;
            }
        }
        self.target_idx = self.rng.range_usize(0, 54);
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
        self.top_lock_flash = 0.0;
        self.phase = Phase::Spinning;
        self.set_banner(
            "Колесо шоу и Top Slot запущены! Ждём множитель...",
            "Show wheel & Top Slot spinning! Waiting for multiplier...",
            self.theme.accent,
        );
        sfx.play(SfxKind::Confirm);
    }

    fn launch_bonus_round(&mut self, bonus_stake: i64, top_boost: i64, sfx: &mut Sfx) {
        let kind = self.bonus_cycle % 4;
        self.bonus_cycle = self.bonus_cycle.wrapping_add(1);
        match kind {
            0 => {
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
                self.set_banner(
                    format!("БОНУС: COIN FLIP! Выбери сторону [←/→] и подбрось 3D-монету [Space] (ставка {})", fmt_rub(bonus_stake)),
                    format!("BONUS: COIN FLIP! Pick RED or BLUE and flip the 3D coin [Space] (stake {})", fmt_cur(Lang::En, bonus_stake)),
                    self.theme.gold,
                );
            }
            1 => {
                let mut pockets = [5i64, 10, 20, 0, 50, 15, 8];
                for p in &mut pockets {
                    if *p > 0 {
                        *p *= top_boost;
                    }
                }
                self.phase = Phase::BonusPachinko {
                    stake: bonus_stake,
                    top_mult: top_boost,
                    drop_lane: 2,
                    dropping: false,
                    orb_x: 0.5,
                    orb_y: 0.0,
                    orb_vx: 0.0,
                    orb_vy: 0.0,
                    last_row: -1,
                    hit_peg: None,
                    pockets,
                    landed_slot: None,
                    doubles: 0,
                    done: false,
                };
                self.set_banner(
                    "БОНУС: PACHINKO! Выбери канал сброса [←/→] и брось шар [Space]! (центр = DOUBLE!)",
                    "BONUS: PACHINKO! Pick drop lane [1-5] and drop the glowing orb [Space]! (center = DOUBLE!)",
                    self.theme.gold,
                );
            }
            2 => {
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
                self.set_banner(
                    "БОНУС: CASH HUNT! Наведи прицел [←→↑↓ / 1-9] на 1 из 9 иконок и стреляй [Space]!",
                    "BONUS: CASH HUNT! Aim or click any of the 9 targets and fire [Space]!",
                    self.theme.gold,
                );
            }
            _ => {
                self.phase = Phase::BonusCrazyTime {
                    stake: bonus_stake,
                    flapper: 1,
                    scale_mult: top_boost,
                    spinning: false,
                    wheel_angle: 0.0,
                    start_angle: 0.0,
                    target_angle: 0.0,
                    spin_t: 0.0,
                    spin_dur: 2.8,
                    last_sec: 0,
                    clapper_kick: 0.0,
                    done: false,
                    won_mult: 0,
                };
                self.set_banner(
                    "БОНУС: CRAZY TIME МЕГА-КОЛЕСО! Выбери хлопушку [←/→ / 1-3] и крути [Space]!",
                    "BONUS: CRAZY TIME MEGA-WHEEL! Choose your flapper [1-3] and spin [Space]!",
                    self.theme.gold,
                );
            }
        }
        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 2.2, -0.4), 38, self.theme.gold);
        sfx.play(SfxKind::Win);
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

        if win_sec == Sector::Bonus {
            let bonus_stake = self.bets[Sector::Bonus.index()];
            self.bets = [0; 5];
            if bonus_stake > 0 {
                self.launch_bonus_round(bonus_stake, top_boost, sfx);
                return;
            } else {
                self.phase = Phase::Betting;
                if self.bankroll == 0 {
                    self.set_banner(
                        "Выпал БОНУС! Банк пуст — жми [R] для 1 000 ₽!",
                        "Landed BONUS! Bankroll empty — press [R] for $1 000!",
                        self.theme.warn,
                    );
                } else {
                    self.set_banner(
                        "Выпал БОНУС! Поставь на [5] БОНУС чтобы попасть в призовой финал!",
                        "Landed BONUS! Bet on [5] BONUS to enter the bonus show!",
                        self.theme.warn,
                    );
                }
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
            if top_boost > 1 {
                self.set_banner(
                    format!("TOP SLOT ×{} + {} = ×{}!! Выигрыш {}!", top_boost, win_sec.label_lang(Lang::Ru), eff_mult, fmt_rub(payout)),
                    format!("TOP SLOT ×{} + {} = ×{}!! Payout {}!", top_boost, win_sec.label_lang(Lang::En), eff_mult, fmt_cur(Lang::En, payout)),
                    self.theme.gold,
                );
            } else {
                self.set_banner(
                    format!("Выпал сектор {}! Выплата {} (итог {:+} ₽)", win_sec.label_lang(Lang::Ru), fmt_rub(payout), prof),
                    format!("Landed {}! Payout {} (net {:+})", win_sec.label_lang(Lang::En), fmt_cur(Lang::En, payout), prof),
                    self.theme.good,
                );
            }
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
            self.particles3d.spawn_sparks(
                &mut self.rng,
                Vec3::new(0.0, 2.2, -0.5),
                if top_boost > 1 { 42 } else { 28 },
                self.theme.gold,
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
            self.set_banner(
                format!("Выпал сектор {} · Банк пуст — жми [R] для 1 000 ₽!", win_sec.label_lang(Lang::Ru)),
                format!("Landed {} · Out of chips — press [R] for $1 000!", win_sec.label_lang(Lang::En)),
                self.theme.bad,
            );
            sfx.play(SfxKind::Hit);
        } else {
            self.set_banner(
                format!("Выпал сектор {} · Мимо — выбери сектор и крути снова!", win_sec.label_lang(Lang::Ru)),
                format!("Landed {} · Missed — pick a sector and spin again!", win_sec.label_lang(Lang::En)),
                self.theme.bad,
            );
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
        self.set_banner(
            "Банк пополнен: 1 000 ₽ · Шоу продолжается!",
            "Bankroll refilled: $1 000 · The show goes on!",
            self.theme.good,
        );
        sfx.play(SfxKind::Coin);
    }

    /// Dramatic twin studio spotlight cones + stage lighting behind the wheel or bonus stage.
    fn draw_studio_spotlights(&self, canvas: &mut PixelCanvas, hcx: i32, top_hy: i32, bot_hy: i32, span_x: i32) {
        let span_y = (bot_hy - top_hy).max(16);
        let sway = (self.t * 1.4).sin() * (span_x as f32 * 0.07);
        // Twin crisp volumetric studio beams (cool violet left + warm gold right) converging onto center
        for step in 0..3 {
            let f = (step as f32 + 0.45) / 3.0;
            let ly = top_hy + (span_y as f32 * f * 0.80) as i32;
            let lx = (hcx as f32 - span_x as f32 * (0.48 * (1.0 - f)) + sway * f) as i32;
            let rx = (hcx as f32 + span_x as f32 * (0.48 * (1.0 - f)) - sway * f) as i32;
            let rad_x = (12.0 + f * (span_x as f32 * 0.16)) as i32;
            let rad_y = (5.0 + f * (span_y as f32 * 0.13)) as i32;
            canvas.radial_glow_hd(lx, ly, rad_x, rad_y, rgb(156, 122, 248), 0.13 * (1.1 - f * 0.35));
            canvas.radial_glow_hd(rx, ly, rad_x, rad_y, rgb(252, 208, 102), 0.14 * (1.1 - f * 0.35));
        }
    }

    /// Physical 32-bit HD leather & brass clapper mounted on the rim of a wheel (`deflect` = kick radians).
    fn draw_hd_clapper(canvas: &mut PixelCanvas, hcx: f32, hy: f32, col: Rgb, deflect: f32) {
        let tip_x = hcx + deflect * 9.0;
        let tip_y = hy + 6.5;
        let pts = [
            (hcx - 4.5, hy - 1.5),
            (hcx + 4.5, hy - 1.5),
            (hcx + 2.5, hy + 2.0),
            (tip_x, tip_y),
            (hcx - 2.5, hy + 2.0),
        ];
        canvas.radial_glow_hd(hcx as i32, (hy + 2.0) as i32, 10, 6, col, 0.34);
        canvas.fill_poly_grad_hd(&pts, lerp_rgb(col, rgb(255, 250, 224), 0.25), scale_rgb(col, 0.58), Some(HD_OUTLINE));
        // Brass mounting bolt
        canvas.fill_sphere_hd(hcx as i32, (hy - 1.0) as i32, 1.5, GOLD_TRIM, rgb(255, 252, 220), rgb(146, 102, 34), Some(HD_OUTLINE));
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
        let box_w = w.saturating_sub(8).clamp(54, 184);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if top_mult > 1 {
            format!("★ БОНУС: COIN FLIP 3D (TOP SLOT ×{}) ★", top_mult)
        } else {
            "★ БОНУС: COIN FLIP — 3D МОНЕТА УДАЧИ ★".into()
        };
        canvas.draw_panel(
            x0,
            stage_top,
            box_w,
            stage_h,
            lerp_rgb(th.panel, rgb(34, 18, 48), 0.55),
            th.gold,
            Some((&title, th.gold)),
            true,
        );

        let hcx = ((x0 + box_w / 2) * 2) as i32;
        let base_hcy = ((stage_top + stage_h / 2) * 2) as i32;
        self.draw_studio_spotlights(
            canvas,
            hcx,
            (stage_top * 2 + 2) as i32,
            (stage_bot * 2 - 2) as i32,
            (box_w as i32) * 2 / 3,
        );

        // 3D arc toss bounce while flipping!
        let p = (flip_t / 1.35).clamp(0.0, 1.0);
        let toss_arc = if flipping {
            (p * std::f32::consts::PI).sin() * ((stage_h as f32) * 0.42).min(16.0)
        } else {
            0.0
        };
        let hcy = base_hcy - toss_arc.round() as i32;
        let coin_ry = ((stage_h as i32) * 2 / 5).clamp(8, 22);
        let phase_a = if flipping { flip_t * 17.0 } else { (self.t * 1.6).sin() * 0.25 };
        let cos_a = phase_a.cos();
        let show_red = if done {
            landed_red
        } else if flipping {
            cos_a >= 0.0
        } else {
            pick_red
        };
        let rx = ((coin_ry as f32 * 2.0) * cos_a.abs().max(0.10)).round() as i32;
        let edge_thick = ((1.0 - cos_a.abs()) * 7.0 + 3.0).round() as i32;

        // Ground shadow directly below coin
        canvas.fill_ellipse_hd(
            hcx,
            base_hcy + coin_ry + 3,
            (rx + 6).max(10),
            3,
            rgb(10, 7, 16),
        );

        let face_hi = if show_red { rgb(236, 86, 102) } else { rgb(86, 162, 246) };
        let face_lo = if show_red { rgb(148, 32, 48) } else { rgb(36, 78, 152) };
        let rim_glow = if show_red { rgb(246, 98, 114) } else { rgb(98, 182, 252) };

        // Volumetric aura behind coin
        canvas.radial_glow_hd(hcx, hcy, coin_ry * 3, (coin_ry * 15) / 10, rim_glow, 0.30);

        // 3D milled golden coin edge cylinder
        let edge_dir = if cos_a >= 0.0 { 1 } else { -1 };
        for step in (1..=edge_thick).rev() {
            let ex = hcx + edge_dir * step;
            let col = lerp_rgb(rgb(252, 224, 126), rgb(142, 98, 32), step as f32 / (edge_thick + 1) as f32);
            canvas.fill_ellipse_hd(ex, hcy, rx + 2, coin_ry + 1, col);
        }
        // Main gold rim + vertically shaded enamel coin face
        canvas.fill_ellipse_hd(hcx, hcy, rx + 2, coin_ry + 1, GOLD_TRIM);
        canvas.fill_ellipse_hd(hcx, hcy, rx.max(1), coin_ry.saturating_sub(1).max(1), face_lo);
        // Shaded inner glossy coin disc (top-left lit)
        if rx >= 4 && coin_ry >= 5 {
            let y0 = (hcy - coin_ry + 2).max(0);
            let y1 = (hcy + coin_ry - 2).min(canvas.hdh as i32 - 1);
            let rf = (rx - 1).max(1) as f32;
            let ryf = (coin_ry - 2).max(1) as f32;
            for y in y0..=y1 {
                let ny = (y - hcy) as f32 / ryf;
                let rem = 1.0 - ny * ny;
                if rem < 0.0 {
                    continue;
                }
                let dx = (rem.sqrt() * rf).round() as i32;
                let shade = (0.5 - ny * 0.45).clamp(0.0, 1.0);
                let col = lerp_rgb(face_lo, face_hi, shade);
                let off = y as usize * canvas.hdw;
                let lx = (hcx - dx).max(0) as usize;
                let ux = (hcx + dx + 1).min(canvas.hdw as i32).max(0) as usize;
                if lx < ux {
                    canvas.hd_pixels[off + lx..off + ux].fill(col);
                }
            }
            // Diagonal metallic specular gleam across coin
            canvas.aa_line_hd(
                (hcx - rx / 2) as f32,
                (hcy - coin_ry / 2) as f32,
                (hcx + rx / 3) as f32,
                (hcy - coin_ry + 3) as f32,
                rgb(255, 250, 232),
                0.55,
            );
            canvas.stroke_ellipse_hd(hcx, hcy, (rx * 8) / 10, (coin_ry * 8) / 10, rgb(252, 224, 134));
        }

        let mult_now = if show_red { red_mult } else { blue_mult };
        if !flipping || cos_a.abs() > 0.48 {
            let lbl = format!("×{}", mult_now);
            let sc = if coin_ry >= 15 { 2 } else { 1 };
            draw_big_centered(
                canvas,
                hcx / 2,
                hcy - (7 * sc) / 2,
                &lbl,
                sc,
                sc,
                rgb(255, 252, 238),
                GOLD_TRIM,
                true,
            );
        }

        // Left (Red) & Right (Blue) studio payout cards
        let side_w = ((box_w - 10) / 3).clamp(16, 40);
        let side_h = 6.min(stage_h.saturating_sub(4));
        let side_y = stage_top + stage_h.saturating_sub(side_h) / 2;
        let sides = [
            (true, x0 + 3, "КРАСНАЯ (+25% угад.)", red_mult, rgb(206, 68, 86)),
            (false, x0 + box_w - side_w - 3, "СИНЯЯ (+25% угад.)", blue_mult, rgb(66, 134, 214)),
        ];
        for &(is_r, sx, name, m, col) in &sides {
            let sel = pick_red == is_r;
            let won = done && landed_red == is_r;
            let bg = lerp_rgb(col, th.panel, if sel || won { 0.22 } else { 0.65 });
            let bdr = if won { th.good } else if sel { th.gold } else { th.border };
            if sel || won {
                canvas.draw_focus_panel(sx, side_y, side_w, side_h, bg, bdr);
            } else {
                canvas.draw_panel(sx, side_y, side_w, side_h, bg, bdr, None, false);
            }
            let short = if side_w < 24 {
                if is_r { "КРАСНАЯ" } else { "СИНЯЯ" }
            } else {
                name
            };
            canvas.put_text_centered(sx + 1, side_w - 2, side_y + 1, short, th.text, Some(bg), true);
            let sub = format!("×{} → {}", m, fmt_rub(stake * (m + 1)));
            canvas.put_text_centered(sx + 1, side_w - 2, side_y + side_h - 2, &sub, th.gold, Some(bg), true);
        }
    }

    fn render_bonus_pachinko(
        &self,
        canvas: &mut PixelCanvas,
        stage_top: usize,
        stage_bot: usize,
        stake: i64,
        top_mult: i64,
        drop_lane: usize,
        dropping: bool,
        orb_x: f32,
        orb_y: f32,
        hit_peg: Option<(usize, usize, f32)>,
        pockets: &[i64; 7],
        landed_slot: Option<usize>,
        doubles: usize,
        done: bool,
    ) {
        let th = &self.theme;
        let w = canvas.w;
        let stage_h = stage_bot - stage_top;
        let box_w = w.saturating_sub(8).clamp(58, 176);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if doubles > 0 {
            format!("★ БОНУС: PACHINKO 3D (DOUBLE ×{}!) ★", 1i64 << doubles)
        } else if top_mult > 1 {
            format!("★ БОНУС: PACHINKO 3D (TOP SLOT ×{}) ★", top_mult)
        } else {
            "★ БОНУС: PACHINKO — 3D СТЕНА ШТЫРЬКОВ ★".into()
        };
        let board_bg = lerp_rgb(th.panel, rgb(32, 16, 48), 0.62);
        canvas.draw_panel(x0, stage_top, box_w, stage_h, board_bg, th.gold, Some((&title, th.gold)), true);

        let bx0 = ((x0 + 3) * 2) as i32;
        let bx1 = ((x0 + box_w - 3) * 2) as i32;
        let bw = (bx1 - bx0).max(20);
        let top_hy = ((stage_top + 2) * 2) as i32;
        let pockets_h = if stage_h >= 18 { 4 } else { 3 };
        let bot_hy = ((stage_bot.saturating_sub(pockets_h + 1)) * 2) as i32;
        let bh = (bot_hy - top_hy).max(14);

        // Neon purple/gold studio glow behind Pachinko peg wall
        canvas.radial_glow_hd((bx0 + bx1) / 2, top_hy + bh / 2, bw / 2, bh / 2, rgb(176, 86, 224), 0.20);

        // 5 Drop gates along the top
        for lane in 0..5usize {
            let fx = (lane as f32 + 0.5) / 5.0;
            let gx = bx0 + (fx * bw as f32) as i32;
            let sel = !dropping && !done && lane == drop_lane;
            let gcol = if sel { th.gold } else { rgb(124, 134, 166) };
            if sel {
                canvas.radial_glow_hd(gx, top_hy, 14, 6, th.gold, 0.42);
            }
            let pts = [
                (gx as f32 - 5.0, (top_hy - 1) as f32),
                (gx as f32 + 5.0, (top_hy - 1) as f32),
                (gx as f32, (top_hy + 3) as f32),
            ];
            canvas.fill_poly_grad_hd(&pts, gcol, scale_rgb(gcol, 0.5), Some(HD_OUTLINE));
        }

        // 6 staggered rows of 3D glowing Phong-lit crystal/brass pegs!
        let peg_rows = 6usize;
        let peg_r = if bh >= 42 { 1.6 } else { 1.15 };
        for r in 0..peg_rows {
            let cols = if r % 2 == 0 { 7 } else { 8 };
            let py = top_hy + 4 + ((r as f32 + 0.5) / peg_rows as f32 * (bh - 8) as f32) as i32;
            for c in 0..cols {
                let fx = (c as f32 + 0.5) / cols as f32;
                let px = bx0 + (fx * bw as f32) as i32;
                let is_hit = matches!(hit_peg, Some((hr, hc, ht)) if hr == r && hc == c && ht > 0.0);
                if is_hit {
                    canvas.radial_glow_hd(px, py, 12, 6, rgb(255, 224, 112), 0.65);
                    canvas.fill_sphere_hd(px, py, peg_r + 0.4, rgb(255, 248, 198), rgb(255, 255, 255), GOLD_TRIM, Some(HD_OUTLINE));
                } else {
                    let shimmer = 0.78 + 0.22 * (self.t * 3.0 + r as f32 + c as f32 * 0.7).sin();
                    let col = scale_rgb(rgb(232, 188, 108), shimmer);
                    canvas.fill_sphere_hd(px, py, peg_r, col, rgb(255, 250, 224), rgb(146, 86, 212), Some(HD_OUTLINE));
                }
            }
        }

        // 3D glowing falling Pachinko orb!
        let ox = bx0 + (orb_x.clamp(0.03, 0.97) * bw as f32) as i32;
        let oy = top_hy + 2 + (orb_y.clamp(0.0, 1.0) * (bh - 3) as f32) as i32;
        let orb_r = if bh >= 36 { 2.6 } else { 1.8 };
        canvas.radial_glow_hd(ox, oy, (orb_r * 6.0) as i32, (orb_r * 3.2) as i32, rgb(104, 232, 255), 0.55);
        canvas.fill_sphere_hd(ox, oy, orb_r, rgb(246, 252, 255), rgb(255, 255, 255), rgb(96, 206, 252), Some(HD_OUTLINE));

        // 7 bottom prize pockets
        let p_row = stage_bot.saturating_sub(pockets_h + 1);
        let inner_w = box_w.saturating_sub(4);
        let pw = (inner_w / 7).max(6);
        let px0 = x0 + (box_w.saturating_sub(pw * 7)) / 2;
        for i in 0..7usize {
            let cx = px0 + i * pw;
            let m = pockets[i];
            let is_dbl = m == 0;
            let hit = landed_slot == Some(i);
            let bg = if hit {
                lerp_rgb(th.good, th.gold, 0.45)
            } else if is_dbl {
                rgb(126, 48, 152)
            } else if m >= 40 {
                rgb(146, 98, 28)
            } else {
                lerp_rgb(th.bg2, th.panel, 0.7)
            };
            let bdr = if hit { th.gold } else if is_dbl { th.accent } else { th.border };
            if hit {
                canvas.draw_focus_panel(cx, p_row, pw, pockets_h, bg, bdr);
                canvas.radial_glow_hd(
                    ((cx + pw / 2) * 2) as i32,
                    ((p_row + pockets_h / 2) * 2) as i32,
                    (pw as i32 * 2).max(10),
                    (pockets_h as i32 * 2).max(6),
                    th.gold,
                    0.35,
                );
            } else {
                canvas.draw_panel(cx, p_row, pw, pockets_h, bg, bdr, None, false);
            }
            let lbl = if is_dbl {
                if pw >= 9 { "DOUBLE!" } else { "2×!" }.into()
            } else {
                format!("×{}", m)
            };
            canvas.put_text_centered(
                cx + 1,
                pw.saturating_sub(2),
                p_row + 1,
                &lbl,
                if hit { th.bg } else if is_dbl { th.gold } else { th.text },
                Some(bg),
                true,
            );
            if pockets_h >= 4 && !is_dbl && pw >= 11 {
                let win_s = fmt_rub(stake * (m + 1));
                canvas.put_text_centered(
                    cx + 1,
                    pw.saturating_sub(2),
                    p_row + 2,
                    &win_s,
                    if hit { th.bg } else { th.muted },
                    Some(bg),
                    hit,
                );
            }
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
        let box_w = w.saturating_sub(8).clamp(54, 174);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if top_mult > 1 {
            format!("★ БОНУС: CASH HUNT HD (TOP SLOT ×{}) ★", top_mult)
        } else {
            "★ БОНУС: CASH HUNT — ПРИЦЕЛЬСЯ В 1 ИЗ 9 HD-СИМВОЛОВ ★".into()
        };
        canvas.draw_panel(
            x0,
            stage_top,
            box_w,
            stage_h,
            lerp_rgb(th.panel, rgb(28, 20, 46), 0.55),
            th.gold,
            Some((&title, th.gold)),
            true,
        );

        let cw = ((box_w - 10) / 3).clamp(14, 44);
        let ch = ((stage_h.saturating_sub(4)) / 3).clamp(4, 13);
        let grid_w = cw * 3 + 4;
        let grid_h = ch * 3 + 2;
        let gx0 = x0 + box_w.saturating_sub(grid_w) / 2;
        let gy0 = stage_top + 1 + stage_h.saturating_sub(grid_h + 2) / 2;
        let pulse = 0.5 + 0.5 * (self.t * 6.0).sin();

        for i in 0..9 {
            let r = i / 3;
            let c = i % 3;
            let cx = gx0 + c * (cw + 2);
            let cy = gy0 + r * (ch + 1);
            let is_cur = cursor == i;
            let is_pick = picked == Some(i);
            let revealed = picked.is_some();
            let bg = if is_pick {
                lerp_rgb(th.good, th.gold, 0.42)
            } else if is_cur {
                lerp_rgb(th.panel, th.gold, 0.20)
            } else {
                lerp_rgb(th.bg2, th.panel, 0.72)
            };
            let bdr = if is_pick { th.gold } else if is_cur { th.accent } else { th.border };
            if is_cur || is_pick {
                canvas.draw_focus_panel(cx, cy, cw, ch, bg, bdr);
            } else {
                canvas.draw_panel(cx, cy, cw, ch, bg, bdr, None, false);
            }

            let hcx = ((cx + cw / 2) * 2) as i32;
            let hcy = ((cy + ch / 2) * 2) as i32;

            if revealed {
                if is_pick {
                    canvas.radial_glow_hd(hcx, hcy, (cw as i32 * 9) / 10, (ch as i32 * 9) / 10, th.gold, 0.36);
                }
                let txt = format!("×{}", cells[i]);
                let fg = if is_pick { th.bg } else { th.gold };
                if ch >= 7 && cw >= 18 {
                    draw_big_centered(canvas, cx as i32 + cw as i32 / 2, hcy - 4, &txt, 1, 1, fg, scale_rgb(fg, 0.72), true);
                } else {
                    canvas.put_text_centered(cx + 1, cw - 2, cy + ch / 2, &txt, fg, Some(bg), true);
                }
                if is_pick && ch >= 5 {
                    let win_s = fmt_rub(stake * (cells[i] + 1));
                    canvas.put_text_centered(cx + 1, cw - 2, cy + ch - 2, &win_s, th.bg, Some(bg), true);
                }
            } else {
                // Vivid 32-bit/64-bit HD target icon rendered via draw_hd_icon!
                let icon_r = ((ch as f32 * 0.72).min(cw as f32 * 0.30)).clamp(3.2, 8.5);
                draw_hd_icon(canvas, hcx, hcy - if ch >= 6 { 1 } else { 0 }, icon_r, CASH_HUNT_ICONS[i], self.t);
                // Slot index tag in top-left corner
                let tag = format!("[{}]", i + 1);
                canvas.put_text(cx + 2, cy + 1, &tag, if is_cur { th.gold } else { th.muted }, Some(bg), is_cur);

                // Animated golden sniper crosshair reticle over the active target!
                if is_cur {
                    let rr = (icon_r + 1.5 + pulse * 1.2) as i32;
                    canvas.radial_glow_hd(hcx, hcy, rr * 3, (rr * 16) / 10, th.gold, 0.26);
                    canvas.stroke_ellipse_hd(hcx, hcy, rr * 2, rr, rgb(255, 224, 108));
                    canvas.aa_line_hd((hcx - rr * 2 - 4) as f32, hcy as f32, (hcx - rr - 2) as f32, hcy as f32, rgb(255, 102, 112), 0.95);
                    canvas.aa_line_hd((hcx + rr + 2) as f32, hcy as f32, (hcx + rr * 2 + 4) as f32, hcy as f32, rgb(255, 102, 112), 0.95);
                    canvas.aa_line_hd(hcx as f32, (hcy - rr - 3) as f32, hcx as f32, (hcy - rr / 2 - 1) as f32, rgb(255, 102, 112), 0.95);
                    canvas.aa_line_hd(hcx as f32, (hcy + rr / 2 + 1) as f32, hcx as f32, (hcy + rr + 3) as f32, rgb(255, 102, 112), 0.95);
                }
            }
        }
    }

    fn render_bonus_crazy_time(
        &self,
        canvas: &mut PixelCanvas,
        stage_top: usize,
        stage_bot: usize,
        stake: i64,
        scale_mult: i64,
        flapper: usize,
        spinning: bool,
        wheel_angle: f32,
        clapper_kick: f32,
        done: bool,
        won_mult: i64,
    ) {
        let th = &self.theme;
        let w = canvas.w;
        let stage_h = stage_bot - stage_top;
        let box_w = w.saturating_sub(6).clamp(58, 196);
        let x0 = (w.saturating_sub(box_w)) / 2;
        let title = if scale_mult > 1 {
            format!("★ БОНУС: CRAZY TIME МЕГА-КОЛЕСО (УСИЛЕНИЕ ×{}) ★", scale_mult)
        } else {
            "★ БОНУС: CRAZY TIME — МЕГА-КОЛЕСО С 3 ХЛОПУШКАМИ ★".into()
        };
        canvas.draw_panel(
            x0,
            stage_top,
            box_w,
            stage_h,
            lerp_rgb(th.panel, rgb(34, 16, 46), 0.58),
            th.gold,
            Some((&title, th.gold)),
            true,
        );

        let left_w = ((box_w * 58) / 100).clamp(32, 116);
        let w_cx = (x0 + left_w / 2) as i32;
        let w_cy = ((stage_top + stage_h / 2) * 2 + 1) as i32;
        let ry_h = ((stage_h.saturating_sub(4) * 2) as f32 * 0.42).round() as i32;
        let ry_w = (((left_w as i32 - 6).max(16) as f32) / 2.25).floor() as i32;
        let ry = ry_h.min(ry_w).clamp(9, 40);
        let rx_hd = ((ry as f32) * 2.08).round() as i32;

        self.draw_studio_spotlights(
            canvas,
            w_cx * 2 + 1,
            (stage_top * 2 + 2) as i32,
            (stage_bot * 2 - 2) as i32,
            rx_hd * 2,
        );

        // Build 24 vivid bonus colors
        let mut mega_cols = [rgb(0, 0, 0); 24];
        for (i, &val) in MEGA_WHEEL_BASE.iter().enumerate() {
            mega_cols[i] = match val {
                -1 => rgb(248, 86, 178), // TRIPLE
                0 => rgb(252, 206, 72),  // DOUBLE
                100 => rgb(236, 72, 92), // JACKPOT 100
                50 => rgb(176, 98, 242),
                30 | 25 => rgb(72, 168, 242),
                20 => rgb(76, 202, 138),
                _ => rgb(232, 148, 72),
            };
        }

        let live_idx = Self::mega_sector_at(wheel_angle, flapper);
        let live_raw = MEGA_WHEEL_BASE[live_idx];
        let (hub_lbl, hub_bg) = if done {
            (format!("×{}", won_mult), th.gold)
        } else if live_raw == 0 {
            ("DOUBLE".into(), rgb(246, 194, 62))
        } else if live_raw < 0 {
            ("TRIPLE".into(), rgb(242, 82, 168))
        } else {
            (format!("×{}", live_raw * scale_mult), mega_cols[live_idx])
        };

        draw_wheel_px(
            canvas,
            w_cx,
            w_cy,
            ry,
            &mega_cols,
            wheel_angle,
            None,
            &hub_lbl,
            hub_bg,
        );

        // Draw ALL THREE colored HD flappers mounted around the upper rim!
        for fi in 0..3usize {
            let ang = FLAPPER_ANGLES[fi];
            let fx = (w_cx * 2 + 1) as f32 + ang.cos() * (rx_hd as f32 * 1.03);
            let fy = w_cy as f32 + ang.sin() * (ry as f32 * 1.04) - 2.0;
            let kick = if spinning { clapper_kick * if fi == flapper { 1.25 } else { 0.85 } } else { 0.0 };
            let col = if fi == flapper {
                FLAPPER_COLS[fi]
            } else {
                scale_rgb(FLAPPER_COLS[fi], 0.52)
            };
            Self::draw_hd_clapper(canvas, fx, fy, col, kick);
        }

        // Right side: 3 Flapper selector cards showing live sector under each flapper!
        let rx = x0 + left_w + 1;
        let rw = (x0 + box_w - 2).saturating_sub(rx);
        if rw >= 20 {
            let card_h = ((stage_h.saturating_sub(5)) / 3).clamp(3, 9);
            let cy0 = stage_top + 2;
            for fi in 0..3usize {
                let cy = cy0 + fi * (card_h + 1);
                if cy + card_h >= stage_bot {
                    break;
                }
                let sel = fi == flapper;
                let col = FLAPPER_COLS[fi];
                let bg = lerp_rgb(col, th.panel, if sel { 0.35 } else { 0.78 });
                let bdr = if sel { th.gold } else { th.border };
                if sel {
                    canvas.draw_focus_panel(rx, cy, rw, card_h, bg, bdr);
                } else {
                    canvas.draw_panel(rx, cy, rw, card_h, bg, bdr, None, false);
                }
                let sidx = Self::mega_sector_at(wheel_angle, fi);
                let val = MEGA_WHEEL_BASE[sidx];
                let val_str = if val == 0 {
                    "DOUBLE (×2 + РЕСПИН!)".into()
                } else if val < 0 {
                    "TRIPLE (×3 + РЕСПИН!)".into()
                } else {
                    format!("×{} → {}", val * scale_mult, fmt_rub(stake * (val * scale_mult + 1)))
                };
                let head = format!("[{}] {} ХЛОПУШКА", fi + 1, FLAPPER_NAMES[fi]);
                canvas.put_text_centered(
                    rx + 1,
                    rw.saturating_sub(2),
                    cy + 1,
                    &head,
                    if sel { th.gold } else { th.text },
                    Some(bg),
                    sel,
                );
                if card_h >= 4 {
                    canvas.put_text_centered(
                        rx + 1,
                        rw.saturating_sub(2),
                        cy + card_h - 2,
                        &val_str,
                        if sel { rgb(255, 250, 224) } else { th.muted },
                        Some(bg),
                        sel,
                    );
                }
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
                        if matches!(self.phase, Phase::Betting) {
                            self.cursor = (id - 10) as usize;
                            self.place_chip(sfx);
                        }
                    }
                    20 => self.on_key(Key::Down, sfx),
                    21 => self.on_key(Key::Up, sfx),
                    100 | 101 => {
                        if let Phase::BonusCoinFlip { pick_red, flipping, done, .. } = &mut self.phase {
                            if !*flipping && !*done {
                                *pick_red = id == 100;
                                sfx.play(SfxKind::Select);
                            }
                        }
                    }
                    200..=204 => {
                        self.on_key(Key::Digit((id - 200 + 1) as u8), sfx);
                    }
                    300..=308 => {
                        if matches!(self.phase, Phase::BonusCashHunt { picked: None, .. }) {
                            self.on_key(Key::Digit((id - 300 + 1) as u8), sfx);
                            self.on_key(Key::Space, sfx);
                        }
                    }
                    400..=402 => {
                        self.on_key(Key::Digit((id - 400 + 1) as u8), sfx);
                    }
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
        if key == Key::Restart {
            self.refill_or_reset(sfx);
            return;
        }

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
            Phase::BonusPachinko {
                drop_lane,
                dropping,
                orb_x,
                orb_y,
                orb_vx,
                orb_vy,
                last_row,
                landed_slot,
                done,
                ..
            } => {
                if *done {
                    if matches!(key, Key::Space | Key::Enter) {
                        exit_bonus = Some("Возвращаемся к колесу шоу! Делай следующую ставку!");
                    }
                } else if !*dropping {
                    match key {
                        Key::Left => {
                            *drop_lane = (*drop_lane + 4) % 5;
                            *orb_x = (*drop_lane as f32 + 0.5) / 5.0;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Right => {
                            *drop_lane = (*drop_lane + 1) % 5;
                            *orb_x = (*drop_lane as f32 + 0.5) / 5.0;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Digit(d) if (1..=5).contains(&d) => {
                            *drop_lane = (d - 1) as usize;
                            *orb_x = (*drop_lane as f32 + 0.5) / 5.0;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Space | Key::Enter => {
                            *dropping = true;
                            *orb_x = (*drop_lane as f32 + 0.5) / 5.0;
                            *orb_y = 0.02;
                            *orb_vx = self.rng.range_f32(-0.18, 0.18);
                            *orb_vy = 0.25;
                            *last_row = -1;
                            *landed_slot = None;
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
                            self.banner_en = format!(
                                "CASH HUNT: YOU HIT ×{}!! Prize {} · [Space] back to wheel",
                                m,
                                fmt_cur(Lang::En, win)
                            );
                            self.banner_col = self.theme.gold;
                            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 2.0, -0.7), 36, self.theme.gold);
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
            Phase::BonusCrazyTime {
                flapper,
                spinning,
                wheel_angle,
                start_angle,
                target_angle,
                spin_t,
                spin_dur,
                done,
                ..
            } => {
                if *done {
                    if matches!(key, Key::Space | Key::Enter) {
                        exit_bonus = Some("Возвращаемся к главному колесу шоу!");
                    }
                } else if *spinning {
                    if key == Key::Space && *spin_t < *spin_dur * 0.85 {
                        *spin_t = *spin_dur * 0.85;
                    }
                } else {
                    match key {
                        Key::Left => {
                            *flapper = (*flapper + 2) % 3;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Right => {
                            *flapper = (*flapper + 1) % 3;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Digit(d) if (1..=3).contains(&d) => {
                            *flapper = (d - 1) as usize;
                            sfx.play(SfxKind::Select);
                        }
                        Key::Space | Key::Enter => {
                            let target_sec = self.rng.range_usize(0, 24);
                            let fl_ang = FLAPPER_ANGLES[*flapper];
                            let desired_mod = (fl_ang - (target_sec as f32 + 0.5) * TAU / 24.0).rem_euclid(TAU);
                            let cur_mod = wheel_angle.rem_euclid(TAU);
                            let delta = (desired_mod - cur_mod).rem_euclid(TAU);
                            let turns = self.rng.range_i32(4, 6) as f32;
                            *start_angle = *wheel_angle;
                            *target_angle = *wheel_angle + turns * TAU + delta;
                            *spin_t = 0.0;
                            *spin_dur = 2.6;
                            *spinning = true;
                            self.banner = format!(
                                "МЕГА-КОЛЕСО КРУТИТСЯ! Хлопушка: {} · Ловим DOUBLE / TRIPLE / ×100!",
                                FLAPPER_NAMES[*flapper]
                            );
                            self.banner_en = format!(
                                "MEGA-WHEEL SPINNING! Flapper: {} · Hunting DOUBLE / TRIPLE / ×100!",
                                FLAPPER_NAMES_EN[*flapper]
                            );
                            self.banner_col = self.theme.gold;
                            sfx.play(SfxKind::Confirm);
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
            self.set_banner(msg, "Back to the main show wheel! Place your next bet!", self.theme.gold);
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
        self.zoom.step(dt);
        self.clapper_kick *= (1.0 - dt * 14.0).clamp(0.0, 1.0);
        if self.top_lock_flash > 0.0 {
            self.top_lock_flash = (self.top_lock_flash - dt).max(0.0);
        }
        self.particles.step(dt);
        self.particles3d.step(dt);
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
                if *flip_t >= 1.35 {
                    *flipping = false;
                    *done = true;
                    let base_m = if *landed_red { *red_mult } else { *blue_mult };
                    let guessed = *pick_red == *landed_red;
                    let final_m = if guessed { base_m + (base_m / 4).max(2) } else { base_m };
                    let win = *stake * (final_m + 1);
                    self.bankroll += win;
                    if self.bankroll > self.best {
                        self.best = self.bankroll;
                    }
                    let side_ru = if *landed_red { "КРАСНАЯ" } else { "СИНЯЯ" };
                    let side_en = if *landed_red { "RED" } else { "BLUE" };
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
                    self.banner_en = if guessed {
                        format!(
                            "LANDED {} (GUESSED +25%!) ×{} — PRIZE {}! [Space] continue",
                            side_en,
                            final_m,
                            fmt_cur(Lang::En, win)
                        )
                    } else {
                        format!(
                            "LANDED {} side ×{} — PRIZE {}! [Space] continue",
                            side_en,
                            final_m,
                            fmt_cur(Lang::En, win)
                        )
                    };
                    self.banner_col = self.theme.gold;
                    self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 2.0, -0.4), 38, self.theme.gold);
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

        if let Phase::BonusPachinko {
            stake,
            drop_lane,
            dropping,
            orb_x,
            orb_y,
            orb_vx,
            orb_vy,
            last_row,
            hit_peg,
            pockets,
            landed_slot,
            doubles,
            done,
            ..
        } = &mut self.phase
        {
            if let Some((_, _, ref mut ht)) = hit_peg {
                *ht = (*ht - dt).max(0.0);
            }
            if *dropping && !*done {
                *orb_vy = (*orb_vy + 0.92 * dt).min(0.88);
                *orb_x += *orb_vx * dt;
                *orb_y += *orb_vy * dt;
                if *orb_x < 0.06 {
                    *orb_x = 0.06;
                    *orb_vx = orb_vx.abs() * 0.82;
                } else if *orb_x > 0.94 {
                    *orb_x = 0.94;
                    *orb_vx = -orb_vx.abs() * 0.82;
                }
                let cur_row = ((*orb_y * 6.0).floor() as i32).clamp(0, 5);
                if cur_row > *last_row && *orb_y < 0.92 {
                    *last_row = cur_row;
                    let cols = if cur_row % 2 == 0 { 7 } else { 8 };
                    let nearest_c = ((*orb_x * cols as f32).floor() as usize).min(cols - 1);
                    *hit_peg = Some((cur_row as usize, nearest_c, 0.28));
                    let kick = if self.rng.f32() < 0.5 { -1.0 } else { 1.0 };
                    *orb_vx = (*orb_vx * 0.45 + kick * self.rng.range_f32(0.18, 0.34)).clamp(-0.48, 0.48);
                    *orb_vy *= 0.68;
                    sfx.play(SfxKind::Select);
                }
                if *orb_y >= 1.0 {
                    *orb_y = 1.0;
                    *dropping = false;
                    let slot = ((*orb_x * 7.0).floor() as usize).min(6);
                    *landed_slot = Some(slot);
                    let m = pockets[slot];
                    if m == 0 && *doubles < 3 {
                        // DOUBLE! Double all prizes and re-drop!
                        *doubles += 1;
                        for p in pockets.iter_mut() {
                            if *p > 0 {
                                *p *= 2;
                            }
                        }
                        *orb_y = 0.0;
                        *orb_x = (*drop_lane as f32 + 0.5) / 5.0;
                        self.banner = format!(
                            "★ DOUBLE! Все призы PACHINKO удвоены (×{})! Выбери канал и бросай [Space]! ★",
                            1i64 << *doubles
                        );
                        self.banner_en = format!(
                            "★ DOUBLE! All PACHINKO prizes doubled (×{})! Pick a lane & drop [Space]! ★",
                            1i64 << *doubles
                        );
                        self.banner_col = self.theme.gold;
                        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.8, -0.6), 34, self.theme.gold);
                        self.particles.burst(
                            &mut self.rng,
                            (self.w / 2) as f32,
                            self.h as f32,
                            42,
                            44.0,
                            self.theme.gold,
                            self.theme.accent,
                            22.0,
                        );
                        sfx.play(SfxKind::Win);
                    } else {
                        let final_m = if m == 0 { 100 * (1i64 << *doubles) } else { m };
                        let win = *stake * (final_m + 1);
                        self.bankroll += win;
                        if self.bankroll > self.best {
                            self.best = self.bankroll;
                        }
                        *done = true;
                        self.banner = format!(
                            "PACHINKO: Шар упал в ×{}!! Куш {} · [Space] к колесу",
                            final_m,
                            fmt_rub(win)
                        );
                        self.banner_en = format!(
                            "PACHINKO: Orb landed in ×{}!! Prize {} · [Space] back to wheel",
                            final_m,
                            fmt_cur(Lang::En, win)
                        );
                        self.banner_col = self.theme.gold;
                        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.8, -0.6), 40, self.theme.gold);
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
            }
            return;
        }

        if let Phase::BonusCrazyTime {
            stake,
            flapper,
            scale_mult,
            spinning,
            wheel_angle,
            start_angle,
            target_angle,
            spin_t,
            spin_dur,
            last_sec,
            clapper_kick,
            done,
            won_mult,
            ..
        } = &mut self.phase
        {
            *clapper_kick *= (1.0 - dt * 14.0).clamp(0.0, 1.0);
            if *spinning && !*done {
                *spin_t += dt;
                let p = (*spin_t / *spin_dur).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - p).powi(3);
                *wheel_angle = *start_angle + (*target_angle - *start_angle) * ease;
                let sec = Self::mega_sector_at(*wheel_angle, *flapper);
                if sec != *last_sec {
                    *last_sec = sec;
                    *clapper_kick = 1.0;
                    if p > 0.25 && p < 0.96 {
                        sfx.play(SfxKind::Select);
                    }
                }
                if p >= 1.0 {
                    *wheel_angle = target_angle.rem_euclid(TAU);
                    *spinning = false;
                    let landed = Self::mega_sector_at(*wheel_angle, *flapper);
                    let raw = MEGA_WHEEL_BASE[landed];
                    if raw <= 0 && *scale_mult < 12 {
                        let factor = if raw < 0 { 3 } else { 2 };
                        *scale_mult *= factor;
                        let mult_tag = if raw < 0 { "TRIPLE ×3" } else { "DOUBLE ×2" };
                        self.banner = format!(
                            "★ {}!! Все секторы МЕГА-КОЛЕСА умножены до ×{}! Жми [Space] на бесплатный респин! ★",
                            mult_tag,
                            *scale_mult
                        );
                        self.banner_en = format!(
                            "★ {}!! All MEGA-WHEEL wedges boosted to ×{}! Press [Space] for free respin! ★",
                            mult_tag,
                            *scale_mult
                        );
                        self.banner_col = self.theme.gold;
                        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 2.4, -0.7), 38, self.theme.gold);
                        self.particles.burst(
                            &mut self.rng,
                            (self.w / 2) as f32,
                            self.h as f32,
                            52,
                            46.0,
                            self.theme.gold,
                            self.theme.accent,
                            24.0,
                        );
                        sfx.play(SfxKind::Win);
                    } else {
                        let base = if raw <= 0 { 100 } else { raw };
                        let final_m = base * *scale_mult;
                        *won_mult = final_m;
                        *done = true;
                        let win = *stake * (final_m + 1);
                        self.bankroll += win;
                        if self.bankroll > self.best {
                            self.best = self.bankroll;
                        }
                        self.banner = format!(
                            "CRAZY TIME: Хлопушка {} поймала ×{}!! МЕГА-КУШ {} · [Space] далее",
                            FLAPPER_NAMES[*flapper],
                            final_m,
                            fmt_rub(win)
                        );
                        self.banner_en = format!(
                            "CRAZY TIME: {} flapper landed ×{}!! MEGA PRIZE {} · [Space] continue",
                            FLAPPER_NAMES_EN[*flapper],
                            final_m,
                            fmt_cur(Lang::En, win)
                        );
                        self.banner_col = self.theme.gold;
                        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 2.4, -0.7), 44, self.theme.gold);
                        self.particles.burst(
                            &mut self.rng,
                            (self.w / 2) as f32,
                            self.h as f32,
                            68,
                            52.0,
                            self.theme.gold,
                            FLAPPER_COLS[*flapper],
                            24.0,
                        );
                        sfx.play(SfxKind::Win);
                    }
                }
            } else if !*done {
                *wheel_angle = (*wheel_angle + 0.35 * dt).rem_euclid(TAU);
            }
            return;
        }

        if matches!(self.phase, Phase::Spinning) {
            self.spin_t += dt;
            let p = (self.spin_t / self.spin_dur).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - p).powi(3);
            self.wheel_angle =
                self.spin_start_angle + (self.spin_target_angle - self.spin_start_angle) * ease;

            if !self.top_locked {
                if p >= 0.42 {
                    self.top_locked = true;
                    self.top_lock_flash = 1.2;
                    self.disp_top_sector = self.top_sector;
                    self.disp_top_mult = self.top_mult;
                    self.set_banner(
                        format!("TOP SLOT: {} получает множитель ×{}! Колесо замедляется...", self.top_sector.label_lang(Lang::Ru), self.top_mult),
                        format!("TOP SLOT: {} gets ×{} boost! Wheel slowing down...", self.top_sector.label_lang(Lang::En), self.top_mult),
                        self.theme.gold,
                    );
                    self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 3.6, -1.2), 20, self.theme.gold);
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
                self.clapper_kick = 1.0;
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
            rgb(34, 20, 50),
            rgb(14, 9, 24),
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

        let (stage_top, stage_bot) = stage_bounds(h);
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
            Phase::BonusPachinko {
                stake,
                top_mult,
                drop_lane,
                dropping,
                orb_x,
                orb_y,
                hit_peg,
                pockets,
                landed_slot,
                doubles,
                done,
                ..
            } => {
                self.render_bonus_pachinko(
                    canvas, stage_top, stage_bot, *stake, *top_mult, *drop_lane, *dropping,
                    *orb_x, *orb_y, *hit_peg, pockets, *landed_slot, *doubles, *done,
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
            Phase::BonusCrazyTime {
                stake,
                scale_mult,
                flapper,
                spinning,
                wheel_angle,
                clapper_kick,
                done,
                won_mult,
                ..
            } => {
                self.render_bonus_crazy_time(
                    canvas, stage_top, stage_bot, *stake, *scale_mult, *flapper, *spinning,
                    *wheel_angle, *clapper_kick, *done, *won_mult,
                );
            }
            Phase::Betting | Phase::Spinning => {
                // --- LEFT STAGE: TOP SLOT REEL + SPOTLIGHT STUDIO + GIANT 54-SECTOR WHEEL ---
                let left_w = ((w * 46) / 100).clamp(30, 126);
                let top_slot_above = stage_h >= 22;
                let slot_h = if top_slot_above { 5 } else { 0 };

                if top_slot_above {
                    let sw = (left_w.saturating_sub(6)).clamp(28, 48);
                    let sx = (left_w.saturating_sub(sw)) / 2;
                    let slot_bg = lerp_rgb(th.panel, rgb(52, 28, 76), 0.55);
                    let slot_bdr = if self.top_locked { th.gold } else { th.accent2 };
                    if self.top_lock_flash > 0.0 || self.top_locked {
                        canvas.radial_glow_hd(
                            ((sx + sw / 2) * 2) as i32,
                            ((stage_top + 2) * 2) as i32,
                            (sw as i32 * 12) / 10,
                            8,
                            th.gold,
                            0.22 + self.top_lock_flash * 0.25,
                        );
                    }
                    canvas.draw_panel(
                        sx,
                        stage_top,
                        sw,
                        slot_h,
                        slot_bg,
                        slot_bdr,
                        Some(("TOP SLOT МНОЖИТЕЛЬ", th.gold)),
                        self.top_locked,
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
                    canvas.put_char(sx + 2 + half, stage_top + 2, '│', GOLD_TRIM, Some(slot_bg), true);
                    canvas.put_pill(
                        sx + 2 + half + 1 + half.saturating_sub(m_lbl.chars().count() + 2) / 2,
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
                let ry = ((wheel_ph as f32 * 0.42).round() as i32)
                    .min(((left_w as i32 - 8).max(16) as f32 / 2.25).floor() as i32)
                    .clamp(8, 44);
                let wheel_cx = (left_w / 2) as i32;
                let wheel_cy = (wheel_top * 2) as i32 + wheel_ph / 2 + 1;
                let wheel_hcx = wheel_cx * 2 + 1;

                // Dramatic twin studio spotlights behind the 54-sector show wheel!
                self.draw_studio_spotlights(
                    canvas,
                    wheel_hcx,
                    (wheel_top * 2) as i32,
                    (hist_row * 2) as i32,
                    (left_w as i32 * 2) - 8,
                );
                canvas.radial_glow_hd(
                    wheel_hcx,
                    wheel_cy,
                    (ry * 26) / 10,
                    (ry * 13) / 10,
                    rgb(246, 186, 86),
                    0.16,
                );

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

                // Animated physical HD clapper right above top rim!
                let clapper_y = (wheel_cy - ry - 4).max((wheel_top * 2) as i32) as f32;
                Self::draw_hd_clapper(
                    canvas,
                    wheel_hcx as f32,
                    clapper_y,
                    rgb(252, 212, 92),
                    self.clapper_kick,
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

                // --- RIGHT STAGE: 5 HUGE CLEAR SECTOR BET CARDS ---
                let rx = left_w + 1;
                let rw = w.saturating_sub(rx + 3);
                if rw >= 24 {
                    let mut cur_y = stage_top;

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

                        if focused || won {
                            canvas.draw_focus_panel(rx, cy, rw, card_h, bg, bdr);
                        } else {
                            canvas.draw_panel(rx, cy, rw, card_h, bg, bdr, None, false);
                        }

                        if boosted || won {
                            canvas.radial_glow_hd(
                                ((rx + rw / 2) * 2) as i32,
                                ((cy + card_h / 2) * 2) as i32,
                                (rw as i32).max(16),
                                (card_h as i32 + 2).max(4),
                                if boosted { th.gold } else { base },
                                0.18,
                            );
                        }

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
                            } else if card_h >= 4 && rw >= 34 {
                                draw_mini_chip_hd(
                                    canvas,
                                    ((rx + rw - st_w - 5) * 2) as i32,
                                    (mid_r * 2 + 1) as i32,
                                    staked,
                                );
                            }
                        }
                    }
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (context-aware for main wheel & all 4 bonus mini-games!)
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
                        ActionBtn::primary("Space", "Подбросить 3D-монету!", th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::BonusPachinko {
                dropping,
                done,
                ..
            } => {
                if done {
                    let btns = [ActionBtn::primary("Space", "Забрать приз и к колесу", th.good)];
                    draw_action_buttons(canvas, th, &btns);
                } else if dropping {
                    let btns = [ActionBtn::disabled("Space", "Шар прыгает по штырькам...", th.muted)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let btns = [
                        ActionBtn::normal("←/→", "Канал сброса (1-5)", th.accent2),
                        ActionBtn::primary("Space", "Сбросить шар!", th.gold),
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
            Phase::BonusCrazyTime {
                spinning,
                done,
                ..
            } => {
                if done {
                    let btns = [ActionBtn::primary("Space", "К главному колесу", th.good)];
                    draw_action_buttons(canvas, th, &btns);
                } else if spinning {
                    let btns = [ActionBtn::normal("Space", "Ускорить колесо", th.accent)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let btns = [
                        ActionBtn::normal("←/→/1-3", "Выбор хлопушки", th.accent2),
                        ActionBtn::primary("Space", "Крутить Мега-Колесо!", th.gold),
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
                "Гигантское 54-секторное шоу-колесо + Top Slot до ×25 и 4 HD Бонус-раунда!",
                &[
                    ("×1..×10", th.accent2, "54 сектора + софиты студии и Top Slot до ×25"),
                    ("БОНУСЫ", th.gold, "Coin Flip 3D · Pachinko · Cash Hunt · Crazy Time!"),
                    ("×100+", th.accent, "DOUBLE / TRIPLE респины в Pachinko и Мега-Колесе!"),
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
                    "54 сектора: ×1 (21), ×2 (13), ×5 (7), ×10 (4), БОНУС (9).",
                    "Top Slot каждый спин даёт случайному сектору буст от ×2 до ×25!",
                    "Попадание на [5] БОНУС запускает одно из 4 интерактивных HD-шоу:",
                    "  • Coin Flip 3D — 3D-монета с бонусом +25% за угаданную сторону!",
                    "  • Pachinko — 3D-стена штырьков со слотом DOUBLE (удвоение + редроп)!",
                    "  • Cash Hunt — тир по 9 HD-иконкам с иксами до ×50+!",
                    "  • Crazy Time — 24-секторное Мега-Колесо с 3 хлопушками и DOUBLE/TRIPLE!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let pulse = 0.5 + 0.5 * (self.t * 5.2).sin();

        // Show-stage 3D violet-velvet & gilded-brass studio floor
        Table3D::setup(
            scene,
            th,
            rgb(64, 34, 96),
            rgb(232, 188, 86),
            rgb(255, 224, 146),
            11,
            6,
        );
        scene.camera.pitch = 0.64; // Elevated stage view so upright prize wheel towers cleanly!
        scene.camera.zoom = self.zoom.current;
        scene.camera.target = Vec3::new(0.0, 1.05, 0.35);

        // Twin dynamic show-stage spotlights (cool violet left + warm gold right + top-slot beam)
        let sway = (self.t * 1.4).sin() * 0.8;
        scene.add_light(PointLight {
            pos: Vec3::new(-4.8 + sway, 4.4, -1.2),
            color: rgb(168, 126, 255),
            radius: 10.0,
            intensity: 1.45,
        });
        scene.add_light(PointLight {
            pos: Vec3::new(4.8 - sway, 4.4, -1.2),
            color: rgb(255, 210, 98),
            radius: 10.0,
            intensity: 1.55,
        });
        scene.add_light(PointLight {
            pos: Vec3::new(0.0, 4.6, -1.4),
            color: if self.top_locked { rgb(255, 226, 114) } else { rgb(146, 214, 255) },
            radius: 8.5,
            intensity: 1.25 + self.top_lock_flash * 0.75,
        });
        scene.emit_world_glow(Vec3::new(0.0, 2.25, -0.75), 3.4, rgb(246, 194, 98), 0.18 + 0.06 * pulse);

        // Helper closure-like tilt for upright show wheel built from `mesh_roulette_wheel`
        match &self.phase {
            Phase::Betting | Phase::Spinning => {
                let wheel_origin = Vec3::new(0.0, 2.15, -0.75);
                scene.add_shadow(ShadowCaster {
                    pos: Vec3::new(0.0, 0.0, -0.75),
                    radius: 2.55,
                    height: 3.4,
                });

                // Large upright/tilted 3D spinning prize wheel with bright multiplier sector colors
                let mut wheel_pts = mesh_roulette_wheel(self.wheel_angle, -FRAC_PI_2, 2.48, 2.48);
                for (idx, pt) in wheel_pts.iter_mut().enumerate() {
                    // Recolor the 37*3=111 pocket points (indices 144..255) to vivid Crazy Wheel sector colors!
                    if (144..255).contains(&idx) {
                        let sec_idx = ((idx - 144) / 3) * 54 / 37;
                        pt.color = self.wheel[sec_idx % 54].color();
                        pt.emissive = 0.56;
                    }
                    // Tilt wheel upright facing the studio audience
                    pt.pos = pt.pos.rotate_x(-0.98);
                    pt.normal = pt.normal.rotate_x(-0.98);
                }
                // Deflecting golden top clapper pointer
                let kick_x = self.clapper_kick * 0.28;
                wheel_pts.push(MeshPoint {
                    pos: Vec3::new(kick_x, 2.56, 0.35),
                    normal: Vec3::UP,
                    color: rgb(255, 232, 118),
                    ramp: MaterialRamp::Emissive,
                    emissive: 1.0,
                    scale_mul: 1.25,
                    glyph_override: Some(b'V'),
                });
                scene.emit_mesh(&wheel_pts, wheel_origin, 0.0, 1.05, 0.78, None);
                scene.emit_world_glow(
                    Vec3::new(kick_x, wheel_origin.y + 2.55, wheel_origin.z + 0.35),
                    1.15,
                    th.gold,
                    0.34 + 0.16 * self.clapper_kick,
                );

                // Top Slot glowing stage marquee box behind/left of wheel
                let top_box = mesh_box(
                    2.6,
                    0.85,
                    0.45,
                    3,
                    if self.top_locked { th.gold } else { self.disp_top_sector.color() },
                    MaterialRamp::Emissive,
                    if self.top_locked { 0.65 } else { 0.35 },
                );
                scene.emit_mesh(&top_box, Vec3::new(-4.35, 2.35, -1.65), 0.28, 1.0, 0.72, None);

                // 3D chip stacks along the front betting apron for each of the 5 sectors
                for (i, &sec) in Sector::ALL.iter().enumerate() {
                    let sx = -3.4 + i as f32 * 1.7;
                    let amt = self.bets[i];
                    let pad = mesh_box(1.15, 0.10, 0.85, 2, sec.color(), MaterialRamp::Felt, if self.cursor == i { 0.45 } else { 0.16 });
                    scene.emit_mesh(&pad, Vec3::new(sx, 0.06, 1.55), 0.0, 1.0, 0.72, None);
                    if amt > 0 {
                        let layers = ((amt / 25).max(1) as usize).min(9);
                        let stack = mesh_chip_stack(layers, chip_color(amt));
                        let sp = Vec3::new(sx, 0.12, 1.55);
                        scene.add_shadow(ShadowCaster { pos: sp, radius: 0.42, height: 0.25 + layers as f32 * 0.12 });
                        scene.emit_mesh(&stack, sp, 0.0, 0.92, 0.74, None);
                    }
                }
            }
            Phase::BonusCoinFlip {
                pick_red,
                flipping,
                flip_t,
                landed_red,
                done,
                ..
            } => {
                let p = (flip_t / 1.35).clamp(0.0, 1.0);
                let arc_y = if *flipping { (p * std::f32::consts::PI).sin() * 2.2 } else { 0.0 };
                let rot = if *flipping { flip_t * 14.0 } else { (self.t * 1.8).sin() * 0.3 };
                let show_red = if *done { *landed_red } else if *flipping { rot.cos() >= 0.0 } else { *pick_red };
                let coin_col = if show_red { rgb(236, 82, 98) } else { rgb(78, 154, 246) };
                let mut coin = mesh_sphere(1.55, 180, coin_col, MaterialRamp::Metal, 0.48);
                for pt in &mut coin {
                    pt.pos.z *= 0.22; // flatten into gleaming 3D coin disc
                    pt.pos = pt.pos.rotate_y(rot);
                    pt.normal = pt.normal.rotate_y(rot);
                }
                let cp = Vec3::new(0.0, 1.75 + arc_y, -0.4);
                scene.add_shadow(ShadowCaster { pos: Vec3::new(0.0, 0.0, -0.4), radius: 1.35, height: 2.0 + arc_y });
                scene.emit_world_glow(cp, 2.2, coin_col, 0.32);
                scene.emit_mesh(&coin, cp, 0.0, 1.0, 0.78, None);
            }
            Phase::BonusPachinko {
                orb_x,
                orb_y,
                pockets,
                landed_slot,
                ..
            } => {
                // Luminous 3D peg pyramid + glowing dropping orb
                let mut pegs = Vec::with_capacity(96);
                for r in 0..6 {
                    let cols = if r % 2 == 0 { 7 } else { 8 };
                    for c in 0..cols {
                        let px = ((c as f32 + 0.5) / cols as f32 - 0.5) * 6.8;
                        let py = 3.6 - r as f32 * 0.52;
                        pegs.push(MeshPoint {
                            pos: Vec3::new(px, py, -0.8),
                            normal: Vec3::UP,
                            color: rgb(252, 212, 118),
                            ramp: MaterialRamp::Emissive,
                            emissive: 0.82,
                            scale_mul: 0.92,
                            glyph_override: Some(b'*'),
                        });
                    }
                }
                scene.emit_mesh(&pegs, Vec3::ZERO, 0.0, 1.0, 0.85, None);
                // 7 pocket bases
                for (i, &pk) in pockets.iter().enumerate() {
                    let px = ((i as f32 + 0.5) / 7.0 - 0.5) * 7.0;
                    let col = if pk == 0 { th.gold } else if *landed_slot == Some(i) { th.good } else { rgb(124, 88, 198) };
                    let b = mesh_box(0.82, 0.25, 0.75, 2, col, MaterialRamp::Emissive, if pk == 0 { 0.72 } else { 0.35 });
                    scene.emit_mesh(&b, Vec3::new(px, 0.15, -0.5), 0.0, 1.0, 0.72, None);
                }
                let ox = (*orb_x - 0.5) * 6.8;
                let oy = 3.85 - *orb_y * 3.45;
                let orb_pos = Vec3::new(ox, oy.max(0.35), -0.65);
                let orb = mesh_sphere(0.35, 40, rgb(255, 248, 224), MaterialRamp::Emissive, 0.95);
                scene.add_light(PointLight { pos: orb_pos, color: th.gold, radius: 4.0, intensity: 1.5 });
                scene.emit_world_glow(orb_pos, 1.1, th.gold, 0.36);
                scene.emit_mesh(&orb, orb_pos, 0.0, 1.0, 0.80, None);
            }
            Phase::BonusCashHunt { cursor, picked, .. } => {
                // 3x3 floating 3D target cubes
                for i in 0..9 {
                    let r = i / 3;
                    let c = i % 3;
                    let tx = (c as f32 - 1.0) * 2.4;
                    let ty = 3.1 - r as f32 * 1.15;
                    let sel = *cursor == i;
                    let hit = *picked == Some(i);
                    let col = if hit { th.gold } else if sel { th.accent2 } else { rgb(174, 96, 212) };
                    let cube = mesh_box(1.1, 0.78, 0.78, 3, col, MaterialRamp::Emissive, if sel || hit { 0.68 } else { 0.24 });
                    let tp = Vec3::new(tx, ty, -0.75);
                    if sel || hit {
                        scene.emit_world_glow(tp, 1.35, col, 0.30);
                    }
                    scene.emit_mesh(&cube, tp, self.t * if sel { 1.4 } else { 0.4 } + i as f32 * 0.5, 1.0, 0.74, None);
                }
            }
            Phase::BonusCrazyTime {
                flapper,
                wheel_angle,
                clapper_kick,
                ..
            } => {
                let wheel_origin = Vec3::new(0.0, 2.20, -0.75);
                scene.add_shadow(ShadowCaster { pos: Vec3::new(0.0, 0.0, -0.75), radius: 2.75, height: 3.6 });
                let mut wheel_pts = mesh_roulette_wheel(*wheel_angle, FLAPPER_ANGLES[*flapper % 3], 2.58, 2.62);
                for (idx, pt) in wheel_pts.iter_mut().enumerate() {
                    if (144..255).contains(&idx) {
                        let s = ((idx - 144) / 3) % 24;
                        pt.color = if MEGA_WHEEL_BASE[s] <= 0 {
                            th.gold
                        } else if s % 3 == 0 {
                            FLAPPER_COLS[0]
                        } else if s % 3 == 1 {
                            FLAPPER_COLS[1]
                        } else {
                            rgb(236, 98, 128)
                        };
                        pt.emissive = 0.62;
                    }
                    pt.pos = pt.pos.rotate_x(-0.98);
                    pt.normal = pt.normal.rotate_x(-0.98);
                }
                for f_i in 0..3 {
                    let fx = (f_i as f32 - 1.0) * 1.15 + if *flapper == f_i { clapper_kick * 0.25 } else { 0.0 };
                    wheel_pts.push(MeshPoint {
                        pos: Vec3::new(fx, 2.65, 0.35),
                        normal: Vec3::UP,
                        color: FLAPPER_COLS[f_i],
                        ramp: MaterialRamp::Emissive,
                        emissive: if *flapper == f_i { 1.0 } else { 0.55 },
                        scale_mul: if *flapper == f_i { 1.35 } else { 0.95 },
                        glyph_override: Some(b'V'),
                    });
                }
                scene.emit_mesh(&wheel_pts, wheel_origin, 0.0, 1.05, 0.78, None);
            }
        }

        self.particles3d.render(scene);

        // --- CRISP BILINGUAL HUD & CLICKABLE HIT REGIONS ---
        let top_slot_str = format!(
            "TOP SLOT: {} ×{}",
            self.disp_top_sector.label_lang(lang),
            self.disp_top_mult
        );
        CardHud::top_bar(
            scene,
            th,
            "CRAZY WHEEL SHOW",
            format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "БАНК", "BANK"),
                fmt_cur(lang, self.bankroll),
                tr(lang, "НА КОНУ", "BET"),
                fmt_cur(lang, self.total_bet()),
                tr(lang, "ФИШКА", "CHIP"),
                fmt_cur(lang, self.chip_val())
            ),
            top_slot_str,
        );
        hud_banner(scene, th, self.banner_text(), self.banner_col);

        // History strip top-left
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
        let hist_str: String = self
            .history
            .iter()
            .take(6)
            .map(|s| s.label_lang(lang))
            .collect::<Vec<_>>()
            .join(" · ");
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.164,
            text: format!("{}: {}", tr(lang, "РАУНДЫ", "SPINS"), hist_str),
            color: th.text,
            size: 12.0,
            bold: false,
            align: HudAlign::Left,
        });

        // Context-aware clickable HUD dock at bottom!
        match &self.phase {
            Phase::Betting | Phase::Spinning => {
                // Row 1 (y = 0.735): 5 Sector Bet buttons (1, 2, 5, 10, Bonus)
                let bw = 0.187;
                for (i, &sec) in Sector::ALL.iter().enumerate() {
                    let amt = self.bets[i];
                    let boost = if self.top_locked && self.top_sector == sec {
                        format!(" ★×{}", self.top_mult)
                    } else {
                        String::new()
                    };
                    let lbl = if amt > 0 {
                        format!("[{}] {}{} ({})", i + 1, sec.label_lang(lang), boost, fmt_num(amt))
                    } else {
                        format!("[{}] {}{}", i + 1, sec.label_lang(lang), boost)
                    };
                    let active = self.cursor == i || self.last_sector == Some(sec);
                    scene.hud_button(
                        0.016 + i as f32 * (bw + 0.008),
                        0.735,
                        bw,
                        0.064,
                        lbl,
                        HitAction::Custom(10 + i as u32),
                        sec.color(),
                        active,
                    );
                }

                // Row 2 (y = 0.815): Chip stepper + Add Chip + Clear
                scene.hud_button(0.016, 0.815, 0.070, 0.058, "−", HitAction::Custom(20), th.accent2, false);
                scene.hud_box(HudBox {
                    x: 0.092,
                    y: 0.815,
                    w: 0.19,
                    h: 0.058,
                    bg: th.panel,
                    border: Some(th.gold),
                    alpha: 0.90,
                    radius: 5.0,
                });
                scene.hud_text(HudText {
                    x: 0.187,
                    y: 0.844,
                    text: format!("{}: {}", tr(lang, "ФИШКА", "CHIP"), fmt_cur(lang, self.chip_val())),
                    color: th.gold,
                    size: 13.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_button(0.288, 0.815, 0.070, 0.058, "+", HitAction::Custom(21), th.accent2, false);
                scene.hud_button(
                    0.380,
                    0.815,
                    0.29,
                    0.058,
                    tr(lang, "[Enter] ПОСТАВИТЬ ФИШКУ", "[Enter] PLACE CHIP"),
                    HitAction::Key(Key::Enter),
                    th.gold,
                    false,
                );
                scene.hud_button(
                    0.688,
                    0.815,
                    0.296,
                    0.058,
                    tr(lang, "[X] ОЧИСТИТЬ СТАВКИ", "[X] CLEAR BETS"),
                    HitAction::Key(Key::Alt),
                    th.bad,
                    false,
                );

                // Row 3 (y = 0.892): Big Spin Wheel button
                if self.bankroll == 0 && self.total_bet() == 0 && matches!(self.phase, Phase::Betting) {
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
                    let lbl = if matches!(self.phase, Phase::Spinning) {
                        tr(lang, "[Space] УСКОРИТЬ КОЛЕСО", "[Space] FAST SPIN")
                    } else {
                        tr(lang, "[Space] КРУТИТЬ ШОУ-КОЛЕСО", "[Space] SPIN PRIZE WHEEL")
                    };
                    scene.hud_button(0.24, 0.892, 0.52, 0.068, lbl, HitAction::Key(Key::Space), th.good, true);
                }
            }
            Phase::BonusCoinFlip {
                red_mult,
                blue_mult,
                pick_red,
                flipping,
                done,
                ..
            } => {
                scene.hud_button(
                    0.12,
                    0.76,
                    0.34,
                    0.068,
                    format!("{} (×{})", tr(lang, "КРАСНАЯ", "RED"), red_mult),
                    HitAction::Custom(100),
                    rgb(226, 78, 96),
                    *pick_red,
                );
                scene.hud_button(
                    0.54,
                    0.76,
                    0.34,
                    0.068,
                    format!("{} (×{})", tr(lang, "СИНЯЯ", "BLUE"), blue_mult),
                    HitAction::Custom(101),
                    rgb(76, 152, 246),
                    !*pick_red,
                );
                let act = if *done {
                    tr(lang, "[Space] К ГЛАВНОМУ КОЛЕСУ", "[Space] BACK TO WHEEL")
                } else if *flipping {
                    tr(lang, "МОНЕТА В ВОЗДУХЕ...", "COIN FLIPPING...")
                } else {
                    tr(lang, "[Space] ПОДБРОСИТЬ МОНЕТУ", "[Space] FLIP 3D COIN")
                };
                scene.hud_button(0.28, 0.86, 0.44, 0.072, act, HitAction::Key(Key::Space), th.gold, !*flipping);
            }
            Phase::BonusPachinko {
                drop_lane,
                dropping,
                done,
                ..
            } => {
                for l in 0..5 {
                    scene.hud_button(
                        0.12 + l as f32 * 0.155,
                        0.76,
                        0.14,
                        0.062,
                        format!("{} {}", tr(lang, "КАНАЛ", "LANE"), l + 1),
                        HitAction::Custom(200 + l as u32),
                        th.accent2,
                        *drop_lane == l,
                    );
                }
                let act = if *done {
                    tr(lang, "[Space] ЗАБРАТЬ И К КОЛЕСУ", "[Space] COLLECT & RETURN")
                } else if *dropping {
                    tr(lang, "ШАР ПАДАЕТ...", "ORB DROPPING...")
                } else {
                    tr(lang, "[Space] СБРОСИТЬ ШАР!", "[Space] DROP ORB!")
                };
                scene.hud_button(0.28, 0.86, 0.44, 0.072, act, HitAction::Key(Key::Space), th.gold, !*dropping);
            }
            Phase::BonusCashHunt {
                cells,
                cursor,
                picked,
                ..
            } => {
                for i in 0..9 {
                    let lbl = if picked.is_some() {
                        format!("×{}", cells[i])
                    } else {
                        format!("[{}] ★", i + 1)
                    };
                    scene.hud_button(
                        0.03 + i as f32 * 0.105,
                        0.76,
                        0.098,
                        0.064,
                        lbl,
                        HitAction::Custom(300 + i as u32),
                        if *picked == Some(i) { th.gold } else { th.accent },
                        *cursor == i || *picked == Some(i),
                    );
                }
                let act = if picked.is_some() {
                    tr(lang, "[Space] ЗАБРАТЬ КУШ", "[Space] COLLECT PRIZE")
                } else {
                    tr(lang, "[Space] ВЫСТРЕЛИТЬ В ЦЕЛЬ!", "[Space] FIRE AT TARGET!")
                };
                scene.hud_button(0.28, 0.86, 0.44, 0.072, act, HitAction::Key(Key::Space), th.gold, true);
            }
            Phase::BonusCrazyTime {
                flapper,
                spinning,
                done,
                ..
            } => {
                for f_i in 0..3 {
                    let fname = match lang {
                        Lang::Ru => FLAPPER_NAMES[f_i],
                        Lang::En => FLAPPER_NAMES_EN[f_i],
                    };
                    scene.hud_button(
                        0.16 + f_i as f32 * 0.23,
                        0.76,
                        0.21,
                        0.064,
                        format!("[{}] {}", f_i + 1, fname),
                        HitAction::Custom(400 + f_i as u32),
                        FLAPPER_COLS[f_i],
                        *flapper == f_i,
                    );
                }
                let act = if *done {
                    tr(lang, "[Space] К ГЛАВНОМУ КОЛЕСУ", "[Space] BACK TO WHEEL")
                } else if *spinning {
                    tr(lang, "[Space] УСКОРИТЬ", "[Space] FAST SPIN")
                } else {
                    tr(lang, "[Space] КРУТИТЬ МЕГА-КОЛЕСО!", "[Space] SPIN MEGA-WHEEL!")
                };
                scene.hud_button(0.26, 0.86, 0.48, 0.072, act, HitAction::Key(Key::Space), th.gold, true);
            }
        }

        if !self.started {
            hud_start_overlay(
                scene,
                th,
                lang,
                "CRAZY WHEEL SHOW",
                tr(
                    lang,
                    "Гигантское 3D шоу-колесо с Top Slot до ×25 и 4 интерактивными бонус-раундами!",
                    "Giant 3D glowing prize wheel with Top Slot multipliers up to 25× and 4 bonus rounds!",
                ),
                &[
                    tr(lang, "Секторы ×1, ×2, ×5, ×10 и БОНУС на 54-секторном колесе", "Sectors ×1, ×2, ×5, ×10 & BONUS across 54 wheel wedges"),
                    tr(lang, "TOP SLOT: каждый спин даёт буст до ×25!", "TOP SLOT: every spin adds a random boost up to ×25!"),
                    tr(lang, "4 БОНУСА: Coin Flip 3D · Pachinko · Cash Hunt · Crazy Time!", "4 BONUS SHOWS: Coin Flip 3D · Pachinko · Cash Hunt · Crazy Time!"),
                ],
            );
        } else if self.show_help {
            hud_help_overlay(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: CRAZY WHEEL SHOW", "RULES: CRAZY WHEEL SHOW"),
                &[
                    tr(lang, "54 сектора: ×1 (21), ×2 (13), ×5 (7), ×10 (4), БОНУС (9).", "54 wedges: ×1 (21), ×2 (13), ×5 (7), ×10 (4), BONUS (9)."),
                    tr(lang, "Top Slot выбирает сектор и множитель от ×2 до ×25.", "Top Slot pairs a random wedge with a ×2..×25 multiplier."),
                    tr(lang, "Ставка на [5] БОНУС открывает Coin Flip, Pachinko, Cash Hunt или Crazy Time.", "Betting [5] BONUS enters Coin Flip, Pachinko, Cash Hunt or Crazy Time."),
                    tr(lang, "Кликай секторы мышью или [1-5] · [Space] крутить · +/- зум.", "Click sectors or press [1-5] · [Space] spin · +/- zoom."),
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
