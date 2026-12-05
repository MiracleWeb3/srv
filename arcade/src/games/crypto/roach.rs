//! Turbo Roach Bets — Zoomed-out 32/64-bit HD 5-lane Cyber-Stadium,
//! sleek articulated `draw_hd_cyber_roach` racers with huge visible track ahead,
//! overhead floodlights & neon crowd strips, glossy ripple water puddles,
//! glowing turbo chevrons, photo-finish checkered arch, [1×/2×/4×] speed & live Russian commentary.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_cyber_roach, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_drone};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, Camera3D, GlyphInstance};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, emit_3d_ring, emit_bottom_dock,
    emit_hud_banner, emit_hud_modal, emit_world_line, fmt_money, fmt_rub, fmt_signed_rub,
    handle_zoom_key, push_world_hit, step_bet, step_zoom, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_CYAN_MID, COL_EMERALD_HI, COL_GOLD_HI, COL_GOLD_MID, COL_SILVER_HI, START_BANK,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;

const LANES: usize = 5;

const ROACH_NAMES: [&str; LANES] = [
    "КИБЕР-УС",
    "ТУРБО-ЖУК",
    "НЕОН-КЛОП",
    "ПАНЦИРЬ-Х",
    "МОЛНИЯ-5",
];

const ROACH_NAMES_EN: [&str; LANES] = [
    "CYBER-WHISK",
    "TURBO-BUG",
    "NEON-ROACH",
    "SHELL-X",
    "BOLT-5",
];

const ROACH_COLORS: [(Rgb, Rgb); LANES] = [
    (rgb(236, 126, 72), rgb(252, 214, 124)), // Copper-Gold
    (rgb(78, 194, 236), rgb(192, 248, 255)), // Cyber-Cyan
    (rgb(94, 214, 146), rgb(206, 254, 222)), // Bio-Emerald
    (rgb(232, 86, 124), rgb(254, 186, 206)), // Crimson-Rose
    (rgb(184, 128, 242), rgb(238, 216, 255)), // Violet-Plasma
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum RacePhase {
    Betting,
    Racing,
    Finished,
}

#[derive(Clone)]
struct Roach {
    pos: f32, // 0.0..=1.0
    vel: f32,
    base_spd: f32,
    puddle_skill: f32,
    turbo_power: f32,
    form_bars: usize,
    odds: f64,
    nitro_t: f32,
    splash_t: f32,
    leg_phase: f32,
    finish_time: Option<f32>,
    puddles: [f32; 2],
    boost_pad: f32,
    hit_boost: bool,
}

struct StadiumGeom {
    badge_w_cells: i32,
    badge_hdw: i32,
    track_hx0: i32,
    track_hdw: i32,
    fin_hdw: i32,
    grand_hy0: i32,
    grand_h: i32,
    track_hy0: i32,
    lane_h: i32,
    ticker_row: usize,
}

pub struct TurboRoach {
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
    pick: usize,
    speed_mult: usize, // 1, 2, 4

    phase: RacePhase,
    race_t: f32,
    roaches: Vec<Roach>,
    leader_idx: usize,
    winner_idx: Option<usize>,
    last_margin_s: f32,
    last_delta: i64,
    photo_flash_t: f32,
    commentary: String,
    commentary_cd: f32,

    t: f32,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl TurboRoach {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("warm")],
            lang: Lang::Ru,
            cam_zoom: 1.0,
            cam_target_zoom: 1.0,
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 100,
            pick: 0,
            speed_mult: 1,
            phase: RacePhase::Betting,
            race_t: 0.0,
            roaches: Vec::with_capacity(LANES),
            leader_idx: 0,
            winner_idx: None,
            last_margin_s: 0.0,
            last_delta: 0,
            photo_flash_t: 0.0,
            commentary: "КОММЕНТАТОР: Трибуны Кибер-Стадиона гудят! Выбирай фаворита и жми [Space]!".to_string(),
            commentary_cd: 0.0,
            t: 0.0,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        };
        g.generate_race();
        g
    }

    fn generate_race(&mut self) {
        self.roaches.clear();
        self.phase = RacePhase::Betting;
        self.race_t = 0.0;
        self.speed_mult = 1;
        self.leader_idx = 0;
        self.winner_idx = None;
        self.last_margin_s = 0.0;
        self.photo_flash_t = 0.0;
        self.commentary_cd = 0.0;
        self.bet = clamp_bet(self.bet, self.bank);
        self.particles3d.clear();

        let mut strengths = [0.0f64; LANES];
        for i in 0..LANES {
            let base_spd = self.rng.range_f32(0.086, 0.116);
            let puddle_skill = self.rng.range_f32(0.48, 0.96);
            let turbo_power = self.rng.range_f32(0.86, 1.34);
            let score = (base_spd as f64) * 5.2
                + (puddle_skill as f64) * 0.18
                + (turbo_power as f64) * 0.16;
            strengths[i] = score.exp();

            let p1 = self.rng.range_f32(0.18, 0.43);
            let p2 = self.rng.range_f32(0.55, 0.80);
            let bp = self.rng.range_f32(0.28, 0.84);

            self.roaches.push(Roach {
                pos: 0.0,
                vel: 0.0,
                base_spd,
                puddle_skill,
                turbo_power,
                form_bars: 3,
                odds: 4.0,
                nitro_t: 0.0,
                splash_t: 0.0,
                leg_phase: i as f32 * 1.3,
                finish_time: None,
                puddles: [p1, p2],
                boost_pad: bp,
                hit_boost: false,
            });
        }

        let sum_s: f64 = strengths.iter().sum::<f64>().max(0.001);
        let mut fav = 0usize;
        let mut best_p = 0.0f64;
        for i in 0..LANES {
            let prob = (strengths[i] / sum_s).clamp(0.08, 0.48);
            if prob > best_p {
                best_p = prob;
                fav = i;
            }
            let raw_odds = (0.94 / prob).clamp(1.9, 9.8);
            self.roaches[i].odds = (raw_odds * 10.0).round() / 10.0;
            self.roaches[i].form_bars = ((prob * 14.0).round() as usize).clamp(1, 5);
        }
        self.commentary = format!(
            "ЭФИР: Фаворит забега — #{} {} (×{:.1})! Лужи пролиты, турбо-пады заряжены!",
            fav + 1,
            ROACH_NAMES[fav],
            self.roaches[fav].odds
        );
    }

    fn start_race(&mut self, sfx: &mut Sfx) {
        if self.bank < BET_STEPS[0] {
            return;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.particles3d.clear();
        self.bank -= self.bet;
        self.phase = RacePhase::Racing;
        self.race_t = 0.0;
        self.speed_mult = 1;
        self.photo_flash_t = 0.0;
        self.commentary_cd = 0.7;
        self.leader_idx = self.pick;
        for r in &mut self.roaches {
            r.pos = 0.0;
            r.vel = r.base_spd;
            r.nitro_t = 0.28;
            r.splash_t = 0.0;
            r.finish_time = None;
            r.hit_boost = false;
        }
        self.commentary = format!(
            "СТАРТ! Ворота открыты! Ставка {} на #{} {} — ПОГНАЛИ!",
            fmt_rub(self.bet),
            self.pick + 1,
            ROACH_NAMES[self.pick]
        );
        sfx.play(SfxKind::Boost);
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.generate_race();
        sfx.play(SfxKind::Coin);
    }

    fn stadium_geometry(st: &StageRect) -> StadiumGeom {
        let badge_w_cells = if st.w >= 130 {
            26
        } else if st.w >= 92 {
            21
        } else {
            16
        };
        let badge_hdw = badge_w_cells * 2;
        let fin_hdw = if st.w >= 120 { 12 } else { 8 };
        let track_hx0 = st.hx0() + badge_hdw + 2;
        let track_hdw = (st.hdw() - badge_hdw - fin_hdw - 6).max(36);

        let grand_h = if st.hdh() >= 68 {
            10
        } else if st.hdh() >= 44 {
            6
        } else {
            2
        };
        let ticker_h = if st.hdh() >= 36 { 4 } else { 2 };
        let avail_h = (st.hdh() - grand_h - ticker_h - 2).max(LANES as i32 * 5);
        let lane_h = (avail_h / LANES as i32).max(5);
        let track_h = lane_h * LANES as i32;
        let grand_hy0 = st.hy0();
        let track_hy0 = grand_hy0 + grand_h + ((avail_h - track_h) / 2).max(0);
        let ticker_row = (st.y0 + st.h).saturating_sub(1).max(st.y0);

        StadiumGeom {
            badge_w_cells,
            badge_hdw,
            track_hx0,
            track_hdw,
            fin_hdw,
            grand_hy0,
            grand_h,
            track_hy0,
            lane_h,
            ticker_row,
        }
    }

    fn cycle_speed(&mut self, sfx: &mut Sfx) {
        self.speed_mult = match self.speed_mult {
            1 => 2,
            2 => 4,
            _ => 1,
        };
        sfx.play(SfxKind::Select);
    }

    fn roach_name(&self, idx: usize) -> &'static str {
        match self.lang {
            Lang::Ru => ROACH_NAMES[idx],
            Lang::En => ROACH_NAMES_EN[idx],
        }
    }

    fn track_pos_3d(lane: usize, progress: f32) -> Vec3 {
        let x = -5.8 + progress.clamp(0.0, 1.05) * 11.8;
        let z = (lane as f32 - 2.0) * 1.28;
        Vec3::new(x, 0.28, z)
    }
}

impl Game for TurboRoach {
    fn title(&self) -> &str {
        "Turbo Roach Bets"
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
            HitAction::Cell(lane, _) if (0..LANES as i32).contains(&lane) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                if self.phase == RacePhase::Betting {
                    self.pick = lane as usize;
                    sfx.play(SfxKind::Select);
                }
            }
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => self.on_key(Key::Left, sfx),
            HitAction::Custom(3) => self.on_key(Key::Right, sfx),
            HitAction::Custom(id) if (10..15).contains(&id) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                if self.phase == RacePhase::Betting {
                    self.pick = (id - 10) as usize;
                    sfx.play(SfxKind::Select);
                }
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
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        let broke = self.phase != RacePhase::Racing && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            } else if self.phase == RacePhase::Finished {
                self.generate_race();
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if broke {
            if matches!(key, Key::Space | Key::Enter) {
                self.refill(sfx);
            }
            return;
        }

        match self.phase {
            RacePhase::Betting => match key {
                Key::Up => {
                    self.pick = (self.pick + LANES - 1) % LANES;
                    sfx.play(SfxKind::Select);
                }
                Key::Down => {
                    self.pick = (self.pick + 1) % LANES;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=5).contains(&d) => {
                    self.pick = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Left => {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Space | Key::Enter => self.start_race(sfx),
                _ => {}
            },
            RacePhase::Racing => {
                if matches!(key, Key::Space | Key::Enter | Key::Alt | Key::Tab) {
                    self.cycle_speed(sfx);
                }
            }
            RacePhase::Finished => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.generate_race();
                    sfx.play(SfxKind::Confirm);
                }
            }
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        step_zoom(&mut self.cam_zoom, self.cam_target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
        self.popups.step(dt);
        if self.photo_flash_t > 0.0 {
            self.photo_flash_t = (self.photo_flash_t - dt * 2.4).max(0.0);
        }
        if self.commentary_cd > 0.0 {
            self.commentary_cd = (self.commentary_cd - dt).max(0.0);
        }

        // Idle subtle leg twitch in starting gates
        if self.phase != RacePhase::Racing {
            for r in &mut self.roaches {
                r.leg_phase += dt * 4.5;
            }
            return;
        }
        if !self.started {
            return;
        }

        let sim_dt = dt * self.speed_mult as f32;
        self.race_t += sim_dt;

        let st = StageRect::compute(self.w, self.h, 2);
        let geom = Self::stadium_geometry(&st);

        let mut finished_count = 0usize;
        let mut best_pos = -1.0f32;
        let mut cur_leader = self.leader_idx;

        for i in 0..LANES {
            let r = &mut self.roaches[i];
            if r.finish_time.is_some() {
                finished_count += 1;
                if r.pos > best_pos {
                    best_pos = r.pos;
                    cur_leader = i;
                }
                continue;
            }
            if r.nitro_t > 0.0 {
                r.nitro_t = (r.nitro_t - sim_dt).max(0.0);
            }
            if r.splash_t > 0.0 {
                r.splash_t = (r.splash_t - sim_dt).max(0.0);
            }

            let in_puddle = r.puddles.iter().any(|&px| (r.pos - px).abs() < 0.042);
            if in_puddle {
                let first_splash = r.splash_t <= 0.01;
                r.splash_t = 0.28;
                if self.rng.f32() < 0.45 {
                    let hx = geom.track_hx0 as f32 + r.pos * geom.track_hdw as f32;
                    let hy = geom.track_hy0 as f32 + (i as f32 + 0.5) * geom.lane_h as f32;
                    self.particles.burst(
                        &mut self.rng,
                        hx * 0.5,
                        hy,
                        2,
                        18.0,
                        COL_CYAN_HI,
                        COL_CYAN_MID,
                        28.0,
                    );
                    let p3 = Self::track_pos_3d(i, r.pos);
                    self.particles3d.spawn_sparks(&mut self.rng, p3, 2, COL_CYAN_HI);
                }
                if first_splash && self.commentary_cd <= 0.0 && (i == self.pick || self.rng.f32() < 0.35) {
                    self.commentary = format!(
                        "БРЫЗГИ! #{} {} влетает в лужу — потеря скорости!",
                        i + 1,
                        ROACH_NAMES[i]
                    );
                    self.commentary_cd = 1.0;
                }
            }

            // Turbo boost pad trigger
            if !r.hit_boost && (r.pos - r.boost_pad).abs() < 0.028 {
                r.hit_boost = true;
                r.nitro_t = 0.92;
                if self.commentary_cd <= 0.0 {
                    self.commentary = format!(
                        "ТУРБО-РЫВОК! #{} {} врубает форсаж на оранжевых шевронах!",
                        i + 1,
                        ROACH_NAMES[i]
                    );
                    self.commentary_cd = 1.05;
                }
            }
            // Dramatic late-race overdrive!
            if r.pos > 0.74 && r.nitro_t <= 0.0 && self.rng.f32() < 0.025 * self.speed_mult as f32 {
                r.nitro_t = 0.72;
                if self.commentary_cd <= 0.0 {
                    self.commentary = format!(
                        "ФИНИШНЫЙ СПУРТ! #{} {} выжимает максимум перед аркой!",
                        i + 1,
                        ROACH_NAMES[i]
                    );
                    self.commentary_cd = 1.0;
                }
            }

            let jitter = self.rng.range_f32(0.76, 1.30);
            let mut target_v = r.base_spd * jitter;
            if in_puddle {
                target_v *= 0.46 + 0.44 * r.puddle_skill;
            }
            if r.nitro_t > 0.0 {
                target_v *= 1.26 * r.turbo_power.min(1.32);
                if self.rng.f32() < 0.55 {
                    let hx = geom.track_hx0 as f32 + r.pos * geom.track_hdw as f32 - 12.0;
                    let hy = geom.track_hy0 as f32 + (i as f32 + 0.5) * geom.lane_h as f32;
                    self.particles.burst(
                        &mut self.rng,
                        hx * 0.5,
                        hy,
                        2,
                        15.0,
                        COL_GOLD_HI,
                        rgb(246, 118, 48),
                        4.0,
                    );
                    let p3 = Self::track_pos_3d(i, r.pos).add(Vec3::new(-0.45, 0.0, 0.0));
                    self.particles3d.spawn_sparks(&mut self.rng, p3, 2, COL_GOLD_HI);
                }
            }

            r.vel += (target_v - r.vel) * (sim_dt * 5.0).min(1.0);
            r.pos += r.vel * sim_dt;
            r.leg_phase += sim_dt * (16.0 + r.vel * 110.0);

            if r.pos > best_pos {
                best_pos = r.pos;
                cur_leader = i;
            }

            if r.pos >= 1.0 {
                r.pos = 1.0;
                r.finish_time = Some(self.race_t);
                finished_count += 1;
                if self.winner_idx.is_none() {
                    self.winner_idx = Some(i);
                    self.photo_flash_t = 1.0;
                }
            }
        }

        if cur_leader != self.leader_idx && self.winner_idx.is_none() {
            self.leader_idx = cur_leader;
            if self.commentary_cd <= 0.0 {
                self.commentary = format!(
                    "ОБГОН! #{} {} вырывается в лидеры ({:.0}% дистанции)!",
                    cur_leader + 1,
                    ROACH_NAMES[cur_leader],
                    best_pos * 100.0
                );
                self.commentary_cd = 0.9;
            }
        }

        let first_ft = self
            .roaches
            .iter()
            .filter_map(|r| r.finish_time)
            .fold(f32::MAX, f32::min);
        if self.winner_idx.is_some() && (finished_count >= 2 || self.race_t - first_ft > 0.55) {
            self.phase = RacePhase::Finished;
            let win_i = self.winner_idx.unwrap_or(0);
            let mut times: Vec<f32> = self.roaches.iter().filter_map(|r| r.finish_time).collect();
            times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            self.last_margin_s = if times.len() >= 2 {
                (times[1] - times[0]).max(0.01)
            } else {
                0.12
            };

            if win_i == self.pick {
                let payout = (self.bet as f64 * self.roaches[win_i].odds).round() as i64;
                self.bank += payout;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_delta = payout - self.bet;
                self.commentary = format!(
                    "ФОТОФИНИШ! ПОБЕДА #{} {} (+{:.2}с)! Твой куш: {} ({})!",
                    win_i + 1,
                    ROACH_NAMES[win_i],
                    self.last_margin_s,
                    fmt_rub(payout),
                    fmt_signed_rub(self.last_delta)
                );
                sfx.play(SfxKind::Win);
                self.particles.burst(
                    &mut self.rng,
                    ((geom.track_hx0 + geom.track_hdw) as f32) * 0.5,
                    (geom.track_hy0 + (win_i as i32) * geom.lane_h + geom.lane_h / 2) as f32,
                    50,
                    58.0,
                    COL_GOLD_HI,
                    COL_EMERALD_HI,
                    22.0,
                );
                let fp = Self::track_pos_3d(win_i, 1.0);
                self.particles3d.spawn_sparks(&mut self.rng, fp.add(Vec3::new(0.0, 0.6, 0.0)), 38, COL_GOLD_HI);
                self.popups.push(
                    (st.x0 + st.w / 2) as f32,
                    (st.y0 + 5) as f32,
                    format!("ПОБЕДА #{}! +{}", win_i + 1, fmt_rub(payout)),
                    self.th.bg,
                    self.th.good,
                );
            } else {
                self.last_delta = -self.bet;
                self.commentary = format!(
                    "ФОТОФИНИШ! #{} {} берёт кубок с отрывом +{:.2}с · Ставка {} не сыграла",
                    win_i + 1,
                    ROACH_NAMES[win_i],
                    self.last_margin_s,
                    fmt_rub(self.bet)
                );
                sfx.play(SfxKind::Hit);
                self.popups.push(
                    (st.x0 + st.w / 2) as f32,
                    (st.y0 + 5) as f32,
                    format!("ПОБЕДИЛ #{} ({})", win_i + 1, ROACH_NAMES[win_i]),
                    self.th.bg,
                    self.th.bad,
                );
            }
            self.bet = clamp_bet(self.bet, self.bank);
        self.particles3d.clear();
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.phase != RacePhase::Racing && self.bank < BET_STEPS[0];
        let picked = &self.roaches[self.pick];

        draw_top_stats(
            canvas,
            &self.th,
            "TURBO ROACH BETS · КИБЕР-СТАДИОН HD",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Бегун:", format!("#{} ×{:.1}", self.pick + 1, picked.odds), self.th.accent),
                ("Скорость:", format!("×{}", self.speed_mult), self.th.gold),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("5 КИБЕР-ТАРАКАНОВ НА ПРОСТОРНОМ СТАДИОНЕ — ВЫБЕРИ ПОБЕДИТЕЛЯ!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.phase {
                RacePhase::Betting => (
                    "ВЫБЕРИ БЕГУНА [1-5 / ↑↓], СТАВКУ [←/→] И ЖМИ [SPACE] ДЛЯ СТАРТА!",
                    self.th.accent,
                ),
                RacePhase::Racing => (
                    match self.speed_mult {
                        4 => "ЗАБЕГ ИДЁТ [×4 ТУРБО] · ЖМИ [SPACE] ДЛЯ ПЕРЕКЛЮЧЕНИЯ ×1/×2/×4",
                        2 => "ЗАБЕГ ИДЁТ [×2 УСКОР.] · ЖМИ [SPACE] ДЛЯ ×4 ФОРСАЖА!",
                        _ => "ЗАБЕГ ИДЁТ [×1 КАМЕРА] · ЖМИ [SPACE] ДЛЯ ×2 ИЛИ ×4!",
                    },
                    self.th.gold,
                ),
                RacePhase::Finished => {
                    if self.winner_idx == Some(self.pick) {
                        ("ФОТОФИНИШ! ТВОЙ КИБЕР-ТАРАКАН ПРИШЁЛ ПЕРВЫМ! ЖМИ [SPACE]", self.th.good)
                    } else {
                        ("ФОТОФИНИШ! ПОБЕДИЛ ДРУГОЙ БЕГУН — ЖМИ [SPACE] ДЛЯ НОВОГО ЗАБЕГА", self.th.bad)
                    }
                }
            }
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let geom = Self::stadium_geometry(&st);
        let track_total_h = geom.lane_h * LANES as i32;

        // 1. OVERHEAD STADIUM GRANDSTAND + NEON CROWD STRIPS + FLOODLIGHTS!
        if geom.grand_h >= 4 {
            canvas.fill_rect_grad_v_hd(
                st.hx0(),
                geom.grand_hy0,
                st.hdw(),
                geom.grand_h,
                rgb(12, 15, 26),
                rgb(24, 22, 34),
            );
            // Animated stadium neon crowd dots (2 rows of tiny cheering spectators)
            let crowd_palette = [
                rgb(242, 186, 84),
                rgb(92, 212, 246),
                rgb(236, 96, 134),
                rgb(112, 226, 156),
                rgb(198, 146, 246),
            ];
            let crowd_y = geom.grand_hy0 + geom.grand_h - 3;
            let excitement = if self.phase == RacePhase::Racing { 11.0 } else { 3.5 };
            let mut cx = geom.track_hx0;
            let mut idx_c = 0usize;
            while cx < geom.track_hx0 + geom.track_hdw + geom.fin_hdw {
                let hash = (idx_c.wrapping_mul(2654435761)) >> 20;
                let bob = if ((self.t * excitement + idx_c as f32 * 0.7).sin()) > 0.35 {
                    -1
                } else {
                    0
                };
                let c_col = crowd_palette[hash % crowd_palette.len()];
                canvas.fill_rect_hd(cx, (crowd_y + bob).max(geom.grand_hy0), 2, 1, scale_rgb(c_col, 0.78));
                if geom.grand_h >= 8 && hash % 3 != 0 {
                    canvas.set_hd(cx + 1, (crowd_y - 2 + bob).max(geom.grand_hy0), scale_rgb(c_col, 0.50));
                }
                cx += 5;
                idx_c += 1;
            }
            // Neon LED ribbon bar separating crowd from track
            let led_shift = (self.t * 34.0) as i32;
            for lx in (geom.track_hx0..geom.track_hx0 + geom.track_hdw + geom.fin_hdw).step_by(6) {
                let seg = ((lx + led_shift) / 18) & 1;
                let lc = if seg == 0 { COL_CYAN_MID } else { COL_GOLD_MID };
                canvas.fill_rect_hd(lx, geom.track_hy0 - 1, 4, 1, scale_rgb(lc, 0.85));
            }
            // Overhead stadium floodlight towers casting soft sweeping cones onto the track!
            let lamps = 4;
            for l in 0..lamps {
                let frac = (l as f32 + 0.5) / lamps as f32;
                let lx = geom.track_hx0 + (geom.track_hdw as f32 * frac) as i32;
                let ly = geom.grand_hy0 + 1;
                canvas.fill_rect_hd(lx - 5, ly, 10, 2, rgb(186, 202, 224));
                canvas.fill_rect_hd(lx - 4, ly + 1, 8, 1, rgb(252, 250, 232));
                let sway = ((self.t * 1.1 + l as f32 * 1.4).sin() * 14.0) as i32;
                canvas.radial_glow_hd(lx + sway, geom.track_hy0 + 6, 42, 18, rgb(228, 236, 255), 0.14);
            }
        }

        // Compute live ranking order
        let mut order: Vec<usize> = (0..LANES).collect();
        order.sort_by(|&a, &b| {
            let ra = &self.roaches[a];
            let rb = &self.roaches[b];
            match (ra.finish_time, rb.finish_time) {
                (Some(ta), Some(tb)) => ta.partial_cmp(&tb).unwrap_or(std::cmp::Ordering::Equal),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => rb.pos.partial_cmp(&ra.pos).unwrap_or(std::cmp::Ordering::Equal),
            }
        });

        // Sleek zoomed-out HD Cyber-Roach height (~6-10.5 HD rows!) -> huge visible track ahead!
        let roach_size = (geom.lane_h as f32 * 0.56).clamp(5.0, 10.5);
        let roach_half_hx = (roach_size * 1.5).round() as i32;

        // 2. DRAW 5 FULL-WIDTH ZOOMED-OUT STADIUM LANES IN HD!
        for i in 0..LANES {
            let r = &self.roaches[i];
            let ly = geom.track_hy0 + (i as i32) * geom.lane_h;
            let cy_lane = ly + geom.lane_h / 2;
            let is_pick = i == self.pick;
            let is_win = self.winner_idx == Some(i);

            let (lane_top, lane_bot) = if is_win {
                (
                    lerp_rgb(rgb(26, 30, 38), self.th.good, 0.28),
                    lerp_rgb(rgb(18, 22, 28), self.th.good, 0.16),
                )
            } else if is_pick {
                (
                    lerp_rgb(rgb(28, 26, 30), COL_GOLD_MID, 0.12),
                    lerp_rgb(rgb(19, 18, 22), COL_GOLD_MID, 0.06),
                )
            } else if i % 2 == 0 {
                (rgb(29, 25, 25), rgb(21, 18, 19))
            } else {
                (rgb(23, 20, 22), rgb(17, 15, 17))
            };
            canvas.fill_rect_grad_v_hd(
                geom.track_hx0,
                ly,
                geom.track_hdw + geom.fin_hdw,
                geom.lane_h,
                lane_top,
                lane_bot,
            );

            // Crisp dashed lane separator stripe
            if i > 0 {
                for gx in (geom.track_hx0..geom.track_hx0 + geom.track_hdw).step_by(8) {
                    canvas.fill_rect_hd(gx, ly, 4, 1, scale_rgb(self.th.border, 0.65));
                }
            }
            // Start gate line & distance yardage lines (25%, 50%, 75%)
            let gate_x = geom.track_hx0 + roach_half_hx * 2 + 4;
            canvas.fill_rect_hd(gate_x, ly + 1, 1, geom.lane_h - 2, scale_rgb(COL_SILVER_HI, 0.28));
            for pct in [0.25f32, 0.50, 0.75] {
                let mx = geom.track_hx0 + (geom.track_hdw as f32 * pct).round() as i32;
                canvas.fill_rect_hd(mx, ly + 1, 1, geom.lane_h - 2, scale_rgb(self.th.border, 0.30));
            }

            // Left 3D Beveled Runner Badge Panel
            let bx_hd = st.hx0();
            let badge_top = if is_pick {
                lerp_rgb(self.th.panel, COL_GOLD_MID, 0.24)
            } else {
                lerp_rgb(self.th.panel, rgb(36, 40, 54), 0.35)
            };
            let badge_bot = if is_pick {
                lerp_rgb(self.th.bg2, COL_GOLD_MID, 0.14)
            } else {
                self.th.bg2
            };
            let badge_bdr = if is_win {
                self.th.good
            } else if is_pick {
                COL_GOLD_HI
            } else {
                self.th.border
            };
            draw_bevel_tile_hd(
                canvas,
                bx_hd,
                ly,
                geom.badge_hdw,
                geom.lane_h,
                badge_top,
                badge_bot,
                lerp_rgb(badge_top, COL_SILVER_HI, 0.22),
                rgb(10, 11, 16),
                Some(badge_bdr),
            );
            // Color-coded racing strip on left edge of badge
            canvas.fill_rect_hd(bx_hd + 2, ly + 2, 4, (geom.lane_h - 4).max(1), ROACH_COLORS[i].0);

            // Mini live progress bar along bottom of badge
            let prog_w = ((geom.badge_hdw - 10) as f32 * r.pos).round() as i32;
            if geom.lane_h >= 8 && prog_w > 0 {
                canvas.fill_rect_hd(bx_hd + 7, ly + geom.lane_h - 2, prog_w, 1, ROACH_COLORS[i].1);
            }

            let row_top = ((ly + 1) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let row_mid = ((ly + geom.lane_h / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let b_text_x = (st.x0 + 4).min(canvas.w.saturating_sub(2));
            let b_text_w = (geom.badge_w_cells - 5).max(6) as usize;

            let name_line = format!("{} {} ×{:.1}", i + 1, ROACH_NAMES[i], r.odds);
            canvas.put_text_clipped(
                b_text_x,
                row_top,
                b_text_w,
                &name_line,
                if is_pick { COL_GOLD_HI } else { self.th.text },
                Some(badge_top),
                is_pick,
            );
            if geom.lane_h >= 6 && row_mid > row_top {
                let mut form = String::new();
                for k in 0..5 {
                    form.push(if k < r.form_bars { '■' } else { '·' });
                }
                let rank_pos = order.iter().position(|&x| x == i).unwrap_or(i) + 1;
                let sub = if self.phase == RacePhase::Betting {
                    format!("{} {}", form, if is_pick { "★ СТАВКА" } else { "" })
                } else {
                    format!("{} · {}-й", form, rank_pos)
                };
                canvas.put_text_clipped(
                    b_text_x,
                    row_mid,
                    b_text_w,
                    &sub,
                    if is_win {
                        self.th.good
                    } else if is_pick {
                        COL_GOLD_HI
                    } else {
                        self.th.muted
                    },
                    Some(badge_bot),
                    is_win || is_pick,
                );
            }

            // 3. GLOSSY SHADED WATER PUDDLES WITH CONCENTRIC RIPPLE RINGS (proportional to roaches!)
            for (pi, &pud) in r.puddles.iter().enumerate() {
                let px_hd = geom.track_hx0 + (pud * geom.track_hdw as f32).round() as i32;
                let rx = (geom.track_hdw / 42).clamp(5, 11);
                let ry = (geom.lane_h / 4).clamp(2, 3);
                // Soft water shadow & deep blue body
                canvas.fill_ellipse_hd(px_hd, cy_lane, rx + 2, ry + 1, rgb(14, 34, 56));
                canvas.fill_ellipse_hd(px_hd, cy_lane, rx, ry, rgb(28, 84, 138));
                canvas.fill_ellipse_hd(px_hd - 1, cy_lane - 1, (rx * 7) / 10, (ry * 7) / 10, rgb(56, 152, 214));
                // Animated expanding concentric ripple ring!
                let rip_f = (self.t * 1.4 + i as f32 * 0.5 + pi as f32 * 0.7).fract();
                let rrx = ((rx as f32) * (0.25 + rip_f * 0.72)).max(2.0) as i32;
                let rry = ((ry as f32) * (0.25 + rip_f * 0.72)).max(1.0) as i32;
                canvas.stroke_ellipse_hd(px_hd, cy_lane, rrx, rry, lerp_rgb(rgb(56, 152, 214), COL_CYAN_HI, 1.0 - rip_f));
                // Glossy water specular highlight
                canvas.fill_rect_hd(px_hd - rx / 3, cy_lane - (ry / 2).max(1), (rx / 2).max(3), 1, rgb(216, 248, 255));
            }

            // 4. GLOWING TURBO BOOST CHEVRONS PAD!
            let bpx_hd = geom.track_hx0 + (r.boost_pad * geom.track_hdw as f32).round() as i32;
            let chev_h = (geom.lane_h as f32 * 0.30).clamp(2.0, 4.5);
            canvas.radial_glow_hd(bpx_hd, cy_lane, 14, (chev_h * 1.5) as i32, rgb(252, 162, 52), 0.30);
            for k in 0..3 {
                let phase_k = ((self.t * 6.0 - k as f32 * 0.65).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let cx_off = bpx_hd - 7 + k * 6;
                let c_col = lerp_rgb(rgb(198, 92, 34), COL_GOLD_HI, phase_k);
                canvas.aa_line_hd(cx_off as f32, cy_lane as f32 - chev_h, (cx_off + 4) as f32, cy_lane as f32, c_col, 0.95);
                canvas.aa_line_hd(cx_off as f32, cy_lane as f32 + chev_h, (cx_off + 4) as f32, cy_lane as f32, c_col, 0.95);
            }

            // 5. SLEEK 32/64-BIT HD CYBER-ROACH RACER!
            let travel_span = (geom.track_hdw - roach_half_hx * 2 - 8).max(8) as f32;
            let rx_hd = geom.track_hx0 as f32 + roach_half_hx as f32 + 4.0 + r.pos * travel_span;
            let wobble_y = if r.splash_t > 0.0 {
                (self.t * 32.0).sin() * 1.4
            } else {
                0.0
            };

            // Subtle pick glow beneath player's chosen roach
            if is_pick {
                canvas.radial_glow_hd(
                    rx_hd as i32,
                    cy_lane,
                    (roach_size * 2.2) as i32,
                    (roach_size * 0.9) as i32,
                    COL_GOLD_HI,
                    0.22,
                );
            }
            // Speed streak lines behind nitro roach
            if r.nitro_t > 0.0 && self.phase == RacePhase::Racing {
                for s_i in -1..=1 {
                    let sy = cy_lane as f32 + s_i as f32 * (roach_size * 0.28);
                    canvas.aa_line_hd(
                        rx_hd - roach_size * 3.4,
                        sy,
                        rx_hd - roach_size * 1.4,
                        sy,
                        COL_GOLD_HI,
                        0.65,
                    );
                }
            }

            let (body_c, hi_c) = ROACH_COLORS[i];
            draw_hd_cyber_roach(
                canvas,
                rx_hd,
                cy_lane as f32 + wobble_y,
                roach_size,
                r.leg_phase,
                r.nitro_t > 0.0 && self.phase == RacePhase::Racing,
                body_c,
                hi_c,
            );
        }

        // 6. PHOTO-FINISH CHECKERED ARCH + LASER LINE!
        let fin_hx = geom.track_hx0 + geom.track_hdw;
        let sq_x = 3;
        let sq_y = 2;
        let mut fy = geom.track_hy0;
        let mut ry_i = 0;
        while fy < geom.track_hy0 + track_total_h {
            let mut fx = 0;
            let mut rx_i = 0;
            while fx < geom.fin_hdw {
                let even = (ry_i + rx_i) % 2 == 0;
                let col = if even { rgb(246, 244, 236) } else { rgb(18, 20, 28) };
                canvas.fill_rect_hd(
                    fin_hx + fx,
                    fy,
                    sq_x.min(geom.fin_hdw - fx),
                    sq_y.min(geom.track_hy0 + track_total_h - fy),
                    col,
                );
                fx += sq_x;
                rx_i += 1;
            }
            fy += sq_y;
            ry_i += 1;
        }
        // Glowing red photo-finish laser beam across arch
        canvas.aa_line_hd(
            fin_hx as f32,
            geom.track_hy0 as f32,
            fin_hx as f32,
            (geom.track_hy0 + track_total_h) as f32,
            rgb(252, 92, 108),
            0.85,
        );
        // Illuminated top & bottom arch pylons
        canvas.fill_rect_grad_h_hd(fin_hx - 2, geom.track_hy0 - 2, geom.fin_hdw + 4, 3, COL_GOLD_HI, COL_GOLD_MID);
        canvas.fill_rect_grad_h_hd(fin_hx - 2, geom.track_hy0 + track_total_h, geom.fin_hdw + 4, 3, COL_GOLD_HI, COL_GOLD_MID);
        canvas.stroke_rect_hd(geom.track_hx0, geom.track_hy0, geom.track_hdw + geom.fin_hdw, track_total_h, HD_OUTLINE);

        // Camera flash bloom on photo-finish!
        if self.photo_flash_t > 0.05 {
            canvas.radial_glow_hd(
                fin_hx,
                geom.track_hy0 + track_total_h / 2,
                36,
                track_total_h / 2,
                rgb(255, 252, 236),
                self.photo_flash_t * 0.55,
            );
        }

        // 7. LIVE RUSSIAN COMMENTARY TICKER AT BOTTOM OF STADIUM!
        let ticker_bg = rgb(16, 18, 28);
        canvas.fill_rect_hd(
            st.hx0(),
            (geom.ticker_row * 2) as i32,
            st.hdw(),
            2,
            ticker_bg,
        );
        let speed_badge = format!(" [×{}] ", self.speed_mult);
        let speed_w = speed_badge.chars().count();
        let pill_bg = match self.speed_mult {
            4 => self.th.bad,
            2 => COL_GOLD_MID,
            _ => self.th.panel,
        };
        let pill_fg = if self.speed_mult > 1 { self.th.bg } else { self.th.accent2 };
        canvas.put_text(st.x0 + 1, geom.ticker_row, &speed_badge, pill_fg, Some(pill_bg), true);
        let ticker_col = if self.phase == RacePhase::Finished {
            if self.winner_idx == Some(self.pick) {
                self.th.good
            } else {
                self.th.bad
            }
        } else {
            COL_GOLD_HI
        };
        canvas.put_text_clipped(
            st.x0 + 2 + speed_w,
            geom.ticker_row,
            st.w.saturating_sub(speed_w + 4),
            &self.commentary,
            ticker_col,
            Some(ticker_bg),
            true,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            match self.phase {
                RacePhase::Betting => vec![
                    ActionBtn::primary("Space", "СТАРТ ЗАБЕГА!", self.th.gold),
                    ActionBtn::normal("1-5 / ↑↓", "Выбор бегуна", self.th.accent),
                    ActionBtn::normal("←/→", "Ставка", self.th.accent2),
                    ActionBtn::normal("?", "Правила", self.th.muted),
                ],
                RacePhase::Racing => vec![
                    ActionBtn::primary(
                        "Space / X",
                        match self.speed_mult {
                            1 => "СКОРОСТЬ ×2",
                            2 => "ТУРБО ×4",
                            _ => "ОБЫЧНАЯ ×1",
                        },
                        self.th.gold,
                    ),
                ],
                RacePhase::Finished => vec![
                    ActionBtn::primary("Space", "НОВЫЙ ЗАБЕГ", self.th.gold),
                    ActionBtn::normal("?", "Правила", self.th.muted),
                ],
            }
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "TURBO ROACH BETS",
                "Кибер-стадион HD: 5 тараканов, лужи с рябью, турбо-пады и фотофиниш!",
                &[
                    ("×2–9", self.th.gold, "Честные коэффициенты по форме бегунов"),
                    ("ЛУЖИ", COL_CYAN_MID, "Тормозят бегунов и поднимают брызги"),
                    ("ТУРБО", self.th.warn, "Оранжевые шевроны включают нитро-форсаж!"),
                ],
                &[
                    ("1-5 / ↑↓", "Выбрать кибер-таракана"),
                    ("← / →", "Изменить ставку"),
                    ("Space", "Старт забега / Скорость ×1 → ×2 → ×4"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На стадионе закончились фишки для ставок.",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽!",
                &format!("Лучший банк: {}", fmt_rub(self.best)),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: TURBO ROACH BETS",
                &[
                    "• На 5 дорожках соревнуются 5 кибер-тараканов со своей формой и коэффициентом.",
                    "• Выбери фаворита [1-5 / ↑↓], настрой ставку [←/→] и жми [Space]!",
                    "• Голубые лужи замедляют бегунов; оранжевые шевроны зажигают нитро-ускорение!",
                    "• Во время забега [Space / X] переключает скорость камеры: ×1 → ×2 → ×4.",
                    "• Следи за живым комментатором внизу и фотофинишем у клетчатой арки!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let lang = self.lang;
        let broke = self.phase != RacePhase::Racing && self.bank < BET_STEPS[0];
        let picked = &self.roaches[self.pick];

        // 1. Isometric Neon Stadium Camera (follows race leader subtly!)
        let leader_x = Self::track_pos_3d(self.leader_idx, self.roaches[self.leader_idx].pos).x;
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.42;
        cam.pitch = 0.48;
        cam.unit_px = 42.0;
        cam.target = Vec3::new(if self.phase == RacePhase::Racing { leader_x * 0.35 } else { 0.2 }, 0.35, 0.0);
        cam.zoom = self.cam_zoom;
        cam.target_zoom = self.cam_target_zoom;
        scene.camera = cam;

        scene.light_rig.key_dir = Vec3::new(-0.55, 0.74, 0.38).normalize();
        scene.light_rig.key_color = rgb(228, 232, 248);
        scene.light_rig.key_intensity = 0.86;
        scene.light_rig.ambient_color = rgb(52, 48, 72);
        scene.light_rig.ambient_intensity = 0.26;

        // Overhead stadium floodlights casting sweeping bright beams onto the track
        for (li, &(fx, fz)) in [(-4.8f32, -3.7f32), (4.8, -3.7), (-4.8, 3.7), (4.8, 3.7)].iter().enumerate() {
            let sway = (self.t * 1.1 + li as f32 * 1.4).sin() * 0.75;
            scene.add_light(PointLight {
                pos: Vec3::new(fx + sway, 3.4, fz),
                color: if li % 2 == 0 { rgb(232, 240, 255) } else { COL_GOLD_HI },
                radius: 8.5,
                intensity: 1.35,
            });
            scene.emit_world_glow(Vec3::new(fx, 3.1, fz), 1.5, rgb(246, 248, 255), 0.32);
        }

        // Racer cast shadows & nitro thruster lights
        for i in 0..LANES {
            let r = &self.roaches[i];
            let rp = Self::track_pos_3d(i, r.pos);
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(rp.x, 0.0, rp.z),
                radius: 0.62,
                height: 0.95,
            });
            if r.nitro_t > 0.0 && self.phase == RacePhase::Racing {
                scene.add_light(PointLight {
                    pos: rp.add(Vec3::new(-0.5, 0.3, 0.0)),
                    color: rgb(255, 166, 62),
                    radius: 3.2,
                    intensity: 1.35,
                });
            }
        }
        if self.photo_flash_t > 0.05 {
            scene.add_light(PointLight {
                pos: Vec3::new(6.0, 2.2, 0.0),
                color: rgb(255, 254, 240),
                radius: 10.0,
                intensity: 2.6 * self.photo_flash_t,
            });
            scene.emit_world_glow(Vec3::new(6.0, 1.5, 0.0), 3.6, rgb(255, 254, 240), 0.55 * self.photo_flash_t);
        }

        // 2. Neon Stadium Racetrack Floor Grid + Lane Rails + Floodlight Towers!
        World3D::floor_grid(scene, 11, 5, 0.66, rgb(64, 58, 76), MaterialRamp::Stone);
        for rail in 0..=LANES {
            let rz = (rail as f32 - 2.5) * 1.28;
            let outer = rail == 0 || rail == LANES;
            emit_world_line(
                scene,
                Vec3::new(-6.4, 0.08, rz),
                Vec3::new(6.2, 0.08, rz),
                20,
                if outer { COL_CYAN_HI } else { rgb(98, 108, 138) },
                if outer { b'=' } else { b'-' },
                if outer { 0.65 } else { 0.50 },
            );
        }
        let tower = mesh_box(0.42, 3.1, 0.42, 2, rgb(124, 136, 164), MaterialRamp::Metal, 0.22);
        for &(fx, fz) in &[(-4.8f32, -3.7f32), (4.8, -3.7), (-4.8, 3.7), (4.8, 3.7)] {
            scene.emit_mesh(&tower, Vec3::new(fx, 1.55, fz), 0.0, 1.0, 0.68, None);
        }

        // 3. Checkered 3D Finish-Line Arch + Photo-Finish Crimson Laser!
        let arch_post = mesh_box(0.45, 2.8, 0.45, 2, COL_GOLD_HI, MaterialRamp::Metal, 0.42);
        scene.emit_mesh(&arch_post, Vec3::new(6.0, 1.4, -3.45), 0.0, 1.0, 0.72, None);
        scene.emit_mesh(&arch_post, Vec3::new(6.0, 1.4, 3.45), 0.0, 1.0, 0.72, None);
        let arch_bar = mesh_box(0.55, 0.48, 7.2, 2, rgb(246, 244, 236), MaterialRamp::Emissive, 0.65);
        scene.emit_mesh(&arch_bar, Vec3::new(6.0, 2.85, 0.0), 0.0, 1.0, 0.70, None);
        emit_world_line(scene, Vec3::new(6.0, 0.22, -3.2), Vec3::new(6.0, 0.22, 3.2), 14, rgb(252, 86, 108), b'|', 0.66);

        // 4. Water Puddles, Boost Pads & 5 Animated 3D Cyber-Roach Racers!
        let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
        for i in 0..LANES {
            let r = &self.roaches[i];
            let (body_c, hi_c) = ROACH_COLORS[i];
            let is_pick = i == self.pick;

            // Puddles along lane
            for &pud in &r.puddles {
                let pp = Self::track_pos_3d(i, pud);
                emit_3d_ring(scene, Vec3::new(pp.x, 0.06, pp.z), 0.44, 8, COL_CYAN_MID, b'~', 0.55);
            }
            // Glowing orange turbo boost chevron pad
            let bp = Self::track_pos_3d(i, r.boost_pad);
            let (bsx, bsy, bd) = scene.camera.project(Vec3::new(bp.x, 0.10, bp.z), scene.view_w, scene.view_h);
            scene.emit_glyph(GlyphInstance {
                sx: bsx,
                sy: bsy,
                depth: bd + 0.02,
                scale: (unit * 0.40).clamp(7.0, 22.0),
                rotation: 0.0,
                ch: b'>',
                color: COL_GOLD_HI,
                alpha: 245,
            });
            scene.emit_world_glow(bp, 0.85, rgb(252, 162, 52), 0.24);

            // Animated 3D racer (`mesh_drone` + armored carapace `mesh_box`!)
            let rp = Self::track_pos_3d(i, r.pos);
            let wobble = if r.splash_t > 0.0 { (self.t * 30.0).sin() * 0.14 } else { 0.0 };
            let rpos = rp.add(Vec3::new(0.0, 0.12 + (r.leg_phase.sin().abs() * 0.08), wobble));
            let drone = mesh_drone(r.leg_phase * 0.2, body_c, hi_c);
            scene.emit_mesh(&drone, rpos, 0.0, 0.82, 0.68, None);
            let shell = mesh_box(0.86, 0.26, 0.48, 2, hi_c, MaterialRamp::Metal, if is_pick { 0.42 } else { 0.20 });
            scene.emit_mesh(&shell, rpos.add(Vec3::new(-0.18, 0.06, 0.0)), 0.0, 1.0, 0.64, None);

            if is_pick {
                emit_3d_ring(scene, Vec3::new(rpos.x, 0.08, rpos.z), 0.66, 12, COL_GOLD_HI, b'*', 0.85);
                scene.emit_world_glow(rpos, 1.15, COL_GOLD_HI, 0.28);
            }
            if r.nitro_t > 0.0 && self.phase == RacePhase::Racing {
                scene.emit_world_glow(rpos.add(Vec3::new(-0.55, 0.0, 0.0)), 1.0, rgb(255, 168, 56), 0.42);
            }

            push_world_hit(
                scene,
                rpos,
                0.85,
                0.55,
                HitAction::Cell(i as i32, 0),
                format!("#{} {} ×{:.1}", i + 1, self.roach_name(i), r.odds),
            );
        }

        self.particles3d.render(scene);

        // 5. Crisp Bilingual Stadium HUD
        CardHud::top_bar(
            scene,
            self.th,
            "ROACH DERBY // NEON STADIUM 3D",
            format!(
                "{}: {}  │  {}: {}  │  {}: #{} ×{:.1}  │  ×{}",
                tr(lang, "Банк", "Bank"),
                fmt_money(lang, self.bank),
                tr(lang, "Ставка", "Bet"),
                fmt_money(lang, self.bet),
                tr(lang, "Бегун", "Pick"),
                self.pick + 1,
                picked.odds,
                self.speed_mult,
            ),
            format!("{}: {}", tr(lang, "Рекорд", "Best"), fmt_money(lang, self.best)),
        );

        let b_txt = match lang {
            Lang::Ru => self.commentary.clone(),
            Lang::En => match self.phase {
                RacePhase::Betting => format!(
                    "PICK YOUR CYBER-ROACH (#{} {} ×{:.1}) & HIT START RACE [SPACE]!",
                    self.pick + 1,
                    self.roach_name(self.pick),
                    picked.odds
                ),
                RacePhase::Racing => format!(
                    "RACE LIVE [×{}]! LEADER: #{} {} — CLICK SPEED TO BOOST!",
                    self.speed_mult,
                    self.leader_idx + 1,
                    self.roach_name(self.leader_idx)
                ),
                RacePhase::Finished => {
                    let wi = self.winner_idx.unwrap_or(0);
                    if wi == self.pick {
                        format!(
                            "PHOTO FINISH! #{} {} WINS (+{:.2}s) — YOU WON!",
                            wi + 1,
                            self.roach_name(wi),
                            self.last_margin_s
                        )
                    } else {
                        format!(
                            "PHOTO FINISH! #{} {} TAKES THE CUP (+{:.2}s) — NEW RACE [SPACE]",
                            wi + 1,
                            self.roach_name(wi),
                            self.last_margin_s
                        )
                    }
                }
            },
        };
        let b_col = match self.phase {
            RacePhase::Betting => self.th.accent,
            RacePhase::Racing => self.th.gold,
            RacePhase::Finished => {
                if self.winner_idx == Some(self.pick) { self.th.good } else { self.th.bad }
            }
        };
        emit_hud_banner(scene, self.th, lang, b_txt, b_col);

        // Left Clickable Racer-Pick Column (5 lanes with name, odds & form bars!)
        for i in 0..LANES {
            let r = &self.roaches[i];
            let (rc, _) = ROACH_COLORS[i];
            let is_pick = i == self.pick;
            let lbl = format!("#{} {} ×{:.1}", i + 1, self.roach_name(i), r.odds);
            scene.hud_button(
                0.016,
                0.148 + i as f32 * 0.068,
                0.195,
                0.058,
                lbl,
                HitAction::Custom(10 + i as u32),
                if is_pick { COL_GOLD_HI } else { rc },
                is_pick,
            );
        }

        // Bottom clickable action dock
        let dock: Vec<(String, HitAction, Rgb, bool)> = if broke {
            vec![(
                tr(lang, "Пополнить 1 000 ₽ [R]", "Refill $1,000 [R]").to_string(),
                HitAction::Key(Key::Restart),
                self.th.gold,
                true,
            )]
        } else {
            match self.phase {
                RacePhase::Betting => vec![
                    (tr(lang, "СТАРТ ЗАБЕГА! [Space]", "START RACE! [Space]").to_string(), HitAction::Custom(1), self.th.gold, true),
                    (tr(lang, "Ставка -", "Bet -").to_string(), HitAction::Custom(2), self.th.accent2, false),
                    (tr(lang, "Ставка +", "Bet +").to_string(), HitAction::Custom(3), self.th.accent2, false),
                    (tr(lang, "Правила [?]", "Rules [?]").to_string(), HitAction::Key(Key::Help), self.th.muted, false),
                ],
                RacePhase::Racing => vec![(
                    format!("{} ×{} [Space]", tr(lang, "СКОРОСТЬ", "SPEED"), match self.speed_mult { 1 => 2, 2 => 4, _ => 1 }),
                    HitAction::Custom(1),
                    self.th.gold,
                    true,
                )],
                RacePhase::Finished => vec![
                    (tr(lang, "НОВЫЙ ЗАБЕГ [Space]", "NEW RACE [Space]").to_string(), HitAction::Custom(1), self.th.gold, true),
                    (tr(lang, "Правила [?]", "Rules [?]").to_string(), HitAction::Key(Key::Help), self.th.muted, false),
                ],
            }
        };
        emit_bottom_dock(scene, &dock);

        if !self.started {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                "ROACH DERBY 3D",
                tr(
                    lang,
                    "Неоновый 3D-стадион с прожекторами, 5 кибер-бегунов и фотофиниш!",
                    "Isometric 3D neon stadium racetrack: 5 cyber-racers, floodlights & photo finish!",
                ),
                &[
                    tr(lang, "• Кликни по бегуну слева [1-5 / ↑↓] и настрой ставку [←/→]", "• Click any racer [1-5 / ↑↓] & adjust stake [←/→]"),
                    tr(lang, "• Голубые лужи тормозят, оранжевые шевроны дают нитро-форсаж!", "• Cyan puddles slow racers; orange chevrons ignite turbo boost!"),
                    tr(lang, "• [Space] — старт забега и ускорение камеры ×1 → ×2 → ×4", "• [Space] — start race & toggle camera speed ×1 → ×2 → ×4"),
                ],
                tr(lang, "НА СТАДИОН [Space]", "ENTER STADIUM [Space]"),
                HitAction::Key(Key::Space),
                COL_GOLD_HI,
            );
        } else if broke {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "БАНК ИСЧЕРПАН", "BANKROLL EMPTY"),
                tr(lang, "На стадионе закончились фишки.", "Out of derby chips."),
                &[tr(lang, "• Бесплатное пополнение на 1 000 ₽!", "• Free $1,000 stadium refill!")],
                tr(lang, "ПОПОЛНИТЬ [R]", "REFILL [R]"),
                HitAction::Key(Key::Restart),
                self.th.gold,
            );
        } else if self.show_help {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПРАВИЛА: ROACH DERBY", "RULES: ROACH DERBY"),
                tr(lang, "5 дорожек · Честные коэффициенты · Фотофиниш", "5 Lanes · Parimutuel Odds · Photo Finish"),
                &[
                    tr(lang, "• Кликни дорожку [1-5 / ↑↓], выбери ставку [←/→] и жми [Space].", "• Click a lane [1-5 / ↑↓], set bet [←/→], and hit [Space]."),
                    tr(lang, "• Во время забега [Space] меняет скорость ×1 / ×2 / ×4.", "• During race, [Space] switches speed ×1 / ×2 / ×4."),
                    tr(lang, "• [+/-] — зум 3D камеры стадиона.", "• [+/-] — zoom 3D stadium camera."),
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

pub fn create_turbo_roach(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(TurboRoach::new(w, h))
}
