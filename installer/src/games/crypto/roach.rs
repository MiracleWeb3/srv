//! Turbo Roach Bets — Giant 5-lane derby stadium filling 80% of screen height & width,
//! 5 HUGE scaled multi-frame animated pixel-art cyber-roaches with scurrying legs & nitro flames,
//! animated water puddles with splash droplets, checkered photo-finish arch, and live odds.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, step_bet, StageRect, BET_STEPS,
    COL_CYAN_HI, COL_CYAN_MID, COL_EMERALD_HI, COL_GOLD_HI, COL_SILVER_HI, START_BANK,
};
use crate::term::Key;

const LANES: usize = 5;

// 14×7 Multi-frame Cyber-Roach (frame 0 & frame 1 scurrying legs!)
const ROACH_F0: &[&str] = &[
    "..L...L...L.A.",
    "...BBBBBBBBA..",
    "..BBBBCCBBBCW.",
    ".BBBBBCCBBCCC.",
    "..BBBBCCBBBCW.",
    "...BBBBBBBBA..",
    ".L...L...L..A.",
];

const ROACH_F1: &[&str] = &[
    ".L...L...L..A.",
    "...BBBBBBBBA..",
    "..BBBBCCBBBCW.",
    ".BBBBBCCBBCCC.",
    "..BBBBCCBBBCW.",
    "...BBBBBBBBA..",
    "..L...L...L.A.",
];

const ROACH_NAMES: [&str; LANES] = [
    "КИБЕР-УС",
    "ТУРБО-ЖУК",
    "НЕОН-КЛОП",
    "ПАНЦИРЬ-Х",
    "МОЛНИЯ-5",
];

const ROACH_COLORS: [(Rgb, Rgb); LANES] = [
    (rgb(236, 126, 72), rgb(252, 206, 114)), // Copper-Gold
    (rgb(88, 198, 232), rgb(186, 246, 255)), // Cyber-Cyan
    (rgb(104, 212, 148), rgb(198, 252, 218)), // Bio-Emerald
    (rgb(226, 94, 126), rgb(252, 178, 198)), // Crimson-Rose
    (rgb(186, 134, 238), rgb(236, 210, 255)), // Violet-Plasma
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
    puddle_skill: f32, // 0.5..1.0
    turbo_power: f32,  // 0.8..1.35
    form_bars: usize,  // 1..=5
    odds: f64,
    nitro_t: f32,
    splash_t: f32,
    finish_time: Option<f32>,
    puddles: [f32; 2], // normalized X positions
    boost_pad: f32,
}

pub struct TurboRoach {
    w: usize,
    h: usize,
    th: Theme,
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
    winner_idx: Option<usize>,
    last_margin_s: f32,
    last_delta: i64,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl TurboRoach {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("warm")],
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
            winner_idx: None,
            last_margin_s: 0.0,
            last_delta: 0,
            t: 0.0,
            particles: ParticlePool::new(),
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
        self.winner_idx = None;
        self.last_margin_s = 0.0;
        self.bet = clamp_bet(self.bet, self.bank);

        let mut strengths = [0.0f64; LANES];
        for i in 0..LANES {
            let base_spd = self.rng.range_f32(0.088, 0.118);
            let puddle_skill = self.rng.range_f32(0.48, 0.96);
            let turbo_power = self.rng.range_f32(0.85, 1.32);
            let score = (base_spd as f64) * 5.2 + (puddle_skill as f64) * 0.18 + (turbo_power as f64) * 0.16;
            strengths[i] = score.exp();

            let p1 = self.rng.range_f32(0.22, 0.44);
            let p2 = self.rng.range_f32(0.56, 0.78);
            let bp = self.rng.range_f32(0.32, 0.84);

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
                finish_time: None,
                puddles: [p1, p2],
                boost_pad: bp,
            });
        }

        let sum_s: f64 = strengths.iter().sum::<f64>().max(0.001);
        for i in 0..LANES {
            let prob = (strengths[i] / sum_s).clamp(0.08, 0.48);
            let raw_odds = (0.94 / prob).clamp(1.9, 9.8);
            self.roaches[i].odds = (raw_odds * 10.0).round() / 10.0;
            self.roaches[i].form_bars = ((prob * 14.0).round() as usize).clamp(1, 5);
        }
    }

    fn start_race(&mut self, sfx: &mut Sfx) {
        if self.bank < BET_STEPS[0] {
            return;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;
        self.phase = RacePhase::Racing;
        self.race_t = 0.0;
        self.speed_mult = 1;
        for r in &mut self.roaches {
            r.pos = 0.0;
            r.vel = r.base_spd;
            r.nitro_t = 0.25;
            r.splash_t = 0.0;
            r.finish_time = None;
        }
        sfx.play(SfxKind::Boost);
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.generate_race();
        sfx.play(SfxKind::Coin);
    }

    fn lane_geometry(st: &StageRect) -> (i32, i32, i32, i32, i32) {
        let badge_w = if st.pw >= 120 { 26 } else if st.pw >= 86 { 20 } else { 15 };
        let track_x0 = st.px0 + badge_w + 1;
        let finish_w = if st.pw >= 120 { 6 } else { 4 };
        let track_w = (st.pw - badge_w - finish_w - 4).max(20);
        let lane_h = ((st.ph - 4) / LANES as i32).max(4);
        let track_y0 = st.py0 + (st.ph - lane_h * LANES as i32) / 2;
        (badge_w, track_x0, track_w, track_y0, lane_h)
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
                if matches!(key, Key::Space | Key::Enter) {
                    self.speed_mult = match self.speed_mult {
                        1 => 2,
                        2 => 4,
                        _ => 1,
                    };
                    sfx.play(SfxKind::Select);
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
        self.particles.step(dt);
        self.popups.step(dt);

        if !self.started || self.phase != RacePhase::Racing {
            return;
        }

        let sim_dt = dt * self.speed_mult as f32;
        self.race_t += sim_dt;

        let st = StageRect::compute(self.w, self.h, 2);
        let (_, track_x0, track_w, track_y0, lane_h) = Self::lane_geometry(&st);

        let mut finished_count = 0usize;
        for i in 0..LANES {
            let r = &mut self.roaches[i];
            if r.finish_time.is_some() {
                finished_count += 1;
                continue;
            }
            if r.nitro_t > 0.0 {
                r.nitro_t = (r.nitro_t - sim_dt).max(0.0);
            }
            if r.splash_t > 0.0 {
                r.splash_t = (r.splash_t - sim_dt).max(0.0);
            }

            // Check water puddles
            let in_puddle = r.puddles.iter().any(|&px| (r.pos - px).abs() < 0.042);
            if in_puddle {
                r.splash_t = 0.25;
                if self.rng.f32() < 0.45 {
                    let sx = track_x0 as f32 + r.pos * track_w as f32;
                    let sy = track_y0 as f32 + (i as f32 + 0.5) * lane_h as f32;
                    self.particles.burst(&mut self.rng, sx, sy, 2, 20.0, COL_CYAN_HI, COL_CYAN_MID, 28.0);
                }
            }

            // Check orange turbo boost pad
            if (r.pos - r.boost_pad).abs() < 0.025 && r.nitro_t < 0.3 {
                r.nitro_t = 0.85;
            }
            // Random late-race nitro surge!
            if r.pos > 0.72 && r.nitro_t <= 0.0 && self.rng.f32() < 0.025 * self.speed_mult as f32 {
                r.nitro_t = 0.75;
            }

            let jitter = self.rng.range_f32(0.76, 1.30);
            let mut target_v = r.base_spd * jitter;
            if in_puddle {
                target_v *= 0.45 + 0.45 * r.puddle_skill;
            }
            if r.nitro_t > 0.0 {
                target_v *= 1.25 * r.turbo_power.min(1.3);
                if self.rng.f32() < 0.55 {
                    let sx = track_x0 as f32 + r.pos * track_w as f32 - 6.0;
                    let sy = track_y0 as f32 + (i as f32 + 0.5) * lane_h as f32;
                    self.particles.burst(&mut self.rng, sx, sy, 2, 16.0, COL_GOLD_HI, rgb(246, 118, 48), 4.0);
                }
            }

            r.vel += (target_v - r.vel) * (sim_dt * 5.0).min(1.0);
            r.pos += r.vel * sim_dt;

            if r.pos >= 1.0 {
                r.pos = 1.0;
                r.finish_time = Some(self.race_t);
                finished_count += 1;
                if self.winner_idx.is_none() {
                    self.winner_idx = Some(i);
                }
            }
        }

        // End race once top 2 finish or winner + 0.55s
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
            self.last_margin_s = if times.len() >= 2 { (times[1] - times[0]).max(0.01) } else { 0.12 };

            if win_i == self.pick {
                let payout = (self.bet as f64 * self.roaches[win_i].odds).round() as i64;
                self.bank += payout;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_delta = payout - self.bet;
                sfx.play(SfxKind::Win);
                self.particles.burst(
                    &mut self.rng,
                    (track_x0 + track_w) as f32,
                    (track_y0 + (win_i as i32) * lane_h + lane_h / 2) as f32,
                    48,
                    58.0,
                    COL_GOLD_HI,
                    COL_EMERALD_HI,
                    22.0,
                );
                self.popups.push(
                    (st.x0 + st.w / 2) as f32,
                    (st.y0 + 5) as f32,
                    format!("ПОБЕДА #{}! +{}", win_i + 1, fmt_rub(payout)),
                    self.th.bg,
                    self.th.good,
                );
            } else {
                self.last_delta = -self.bet;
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
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.phase != RacePhase::Racing && self.bank < BET_STEPS[0];
        let picked = &self.roaches[self.pick];

        draw_top_stats(
            canvas,
            &self.th,
            "TURBO ROACH BETS · СТАДИОН",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Бегун:", format!("#{} ×{:.1}", self.pick + 1, picked.odds), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("5 ГИГАНТСКИХ КИБЕР-ТАРАКАНОВ, ЛУЖИ И ТУРБО — ВЫБЕРИ ПОБЕДИТЕЛЯ!", self.th.gold)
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
                        4 => "ЗАБЕГ ИДЁТ (СКОРОСТЬ ×4)! ЖМИ [SPACE] ДЛЯ ПЕРЕКЛЮЧЕНИЯ КАМЕРЫ",
                        2 => "ЗАБЕГ ИДЁТ (СКОРОСТЬ ×2)! ЖМИ [SPACE] ДЛЯ ×4 УСКОРЕНИЯ!",
                        _ => "ЗАБЕГ ИДЁТ (СКОРОСТЬ ×1)! ЖМИ [SPACE] ДЛЯ ×2 / ×4!",
                    },
                    self.th.gold,
                ),
                RacePhase::Finished => {
                    if self.winner_idx == Some(self.pick) {
                        ("ФОТОФИНИШ! ТВОЙ КИБЕР-ТАРАКАН ПРИШЁЛ ПЕРВЫМ! ЖМИ [SPACE]", self.th.good)
                    } else {
                        ("ФОТОФИНИШ! В ЭТОТ РАЗ ПОБЕДИЛ ДРУГОЙ БЕГУН — ЖМИ [SPACE]!", self.th.bad)
                    }
                }
            }
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let (badge_w, track_x0, track_w, track_y0, lane_h) = Self::lane_geometry(&st);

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

        let roach_sc_y = ((lane_h as f32 - 3.0) / 7.5).clamp(0.75, 2.2);
        let roach_sc_x = (roach_sc_y * 1.15).clamp(0.85, 2.4);

        // Draw 5 full-width stadium lanes!
        for i in 0..LANES {
            let r = &self.roaches[i];
            let ly = track_y0 + (i as i32) * lane_h;
            let is_pick = i == self.pick;
            let is_win = self.winner_idx == Some(i);

            let lane_bg = if is_win {
                lerp_rgb(self.th.panel, self.th.good, 0.22)
            } else if i % 2 == 0 {
                rgb(28, 24, 22)
            } else {
                rgb(22, 19, 18)
            };
            canvas.fill_rect_px(track_x0, ly, track_w + 6, lane_h, lane_bg);
            // Lane separator dashed stripe
            if i > 0 {
                for gx in (track_x0..track_x0 + track_w).step_by(4) {
                    canvas.fill_rect_px(gx, ly, 2, 1, scale_rgb(self.th.border, 0.65));
                }
            }
            // Distance marker lines (25%, 50%, 75%)
            for pct in [0.25f32, 0.50, 0.75] {
                let mx = track_x0 + (track_w as f32 * pct).round() as i32;
                canvas.fill_rect_px(mx, ly + 1, 1, lane_h - 2, scale_rgb(self.th.border, 0.35));
            }

            // Left Russian Lane Badge panel
            let bx = st.px0;
            let badge_bg = if is_pick {
                lerp_rgb(self.th.panel, self.th.gold, 0.20)
            } else {
                self.th.panel
            };
            let badge_bdr = if is_win {
                self.th.good
            } else if is_pick {
                self.th.gold
            } else {
                self.th.border
            };
            canvas.fill_rect_px(bx, ly, badge_w, lane_h, badge_bg);
            canvas.stroke_rect_px(bx, ly, badge_w, lane_h, badge_bdr);
            if is_pick {
                canvas.fill_rect_px(bx + 1, ly + 1, 2, lane_h - 2, ROACH_COLORS[i].0);
            }

            let row_top = ((ly + 1) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let row_mid = ((ly + lane_h / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let b_text_x = (bx + 4).max(0) as usize;
            let b_text_w = (badge_w - 5).max(6) as usize;

            let name_line = format!("{} {} ×{:.1}", i + 1, ROACH_NAMES[i], r.odds);
            canvas.put_text_clipped(
                b_text_x,
                row_top,
                b_text_w,
                &name_line,
                if is_pick { COL_GOLD_HI } else { self.th.text },
                Some(badge_bg),
                is_pick,
            );
            if lane_h >= 6 && row_mid > row_top {
                let mut form = String::new();
                for k in 0..5 {
                    form.push(if k < r.form_bars { '■' } else { '·' });
                }
                let rank_pos = order.iter().position(|&x| x == i).unwrap_or(i) + 1;
                let sub = if self.phase == RacePhase::Betting {
                    format!("{} {}", form, if is_pick { "★ СТАВКА" } else { "" })
                } else {
                    format!("{} · {}-е место", form, rank_pos)
                };
                canvas.put_text_clipped(
                    b_text_x,
                    row_mid,
                    b_text_w,
                    &sub,
                    if is_win { self.th.good } else if is_pick { self.th.gold } else { self.th.muted },
                    Some(badge_bg),
                    is_win || is_pick,
                );
            }

            // Animated shimmering water puddles on this lane!
            let cy_lane = ly + lane_h / 2;
            for &pud in &r.puddles {
                let px = track_x0 + (pud * track_w as f32).round() as i32;
                let rx = (track_w / 24).clamp(4, 9);
                let ry = (lane_h / 3).clamp(2, 4);
                canvas.fill_ellipse_px(px, cy_lane, rx, ry, rgb(28, 74, 118));
                canvas.fill_ellipse_px(px, cy_lane, (rx - 2).max(2), (ry - 1).max(1), rgb(52, 134, 192));
                // Animated shimmer ripple
                let rip = ((self.t * 5.0 + i as f32 + pud * 10.0).sin() * (rx as f32 * 0.45)).round() as i32;
                canvas.fill_rect_px(px + rip - 1, cy_lane - 1, 3, 1, COL_CYAN_HI);
            }

            // Orange turbo boost chevrons pad
            let bpx = track_x0 + (r.boost_pad * track_w as f32).round() as i32;
            let bp_col = if ((self.t * 8.0) as u32 + i as u32) % 2 == 0 {
                COL_GOLD_HI
            } else {
                rgb(236, 134, 52)
            };
            for off in [-2, 1] {
                canvas.line_px(bpx + off, cy_lane - 2, bpx + off + 2, cy_lane, bp_col);
                canvas.line_px(bpx + off, cy_lane + 2, bpx + off + 2, cy_lane, bp_col);
            }

            // Giant scaled multi-frame Cyber-Roach cleanly inside start gate!
            let half_r = (8.0 * roach_sc_x).round() as i32;
            let rx_px = track_x0 + half_r + 2 + (r.pos * (track_w - half_r * 2 - 4).max(4) as f32).round() as i32;
            let stride_phase = if self.phase == RacePhase::Racing {
                (self.t * (14.0 + r.vel * 80.0) + i as f32) as u32
            } else {
                (self.t * 5.0 + i as f32) as u32
            };
            let frame = if stride_phase % 2 == 0 { ROACH_F0 } else { ROACH_F1 };
            let wobble_y = if r.splash_t > 0.0 {
                ((self.t * 28.0).sin() * 1.5).round() as i32
            } else {
                0
            };

            // Nitro flame exhaust behind tail!
            if r.nitro_t > 0.0 && self.phase == RacePhase::Racing {
                let fl_len = ((6.0 + (self.t * 32.0).sin() * 3.0) * roach_sc_x * 0.6) as i32;
                let tail_x = rx_px - (7.0 * roach_sc_x) as i32;
                canvas.fill_rect_px(tail_x - fl_len, cy_lane - 1, fl_len, 3, rgb(244, 128, 44));
                canvas.fill_rect_px(tail_x - fl_len / 2, cy_lane, fl_len / 2, 1, COL_GOLD_HI);
            }

            let (body_c, stripe_c) = ROACH_COLORS[i];
            let r_pal: [(char, Rgb); 5] = [
                ('B', body_c),
                ('C', stripe_c),
                ('L', scale_rgb(body_c, 0.72)),
                ('A', COL_GOLD_HI),
                ('W', COL_SILVER_HI),
            ];
            blit_sprite_centered(
                canvas,
                frame,
                &r_pal,
                rx_px,
                cy_lane + wobble_y,
                roach_sc_x,
                roach_sc_y,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // Tall checkered black-and-white photo-finish arch on right edge!
        let fin_x = track_x0 + track_w;
        let fin_w = if st.pw >= 120 { 6 } else { 4 };
        let sq = 2;
        for fy in (track_y0..track_y0 + lane_h * LANES as i32).step_by(sq as usize) {
            for fx in (0..fin_w).step_by(sq as usize) {
                let even = ((fy / sq) + (fx / sq)) % 2 == 0;
                let col = if even { rgb(242, 240, 232) } else { rgb(18, 20, 26) };
                canvas.fill_rect_px(fin_x + fx, fy, sq.min(fin_w - fx), sq, col);
            }
        }
        canvas.stroke_rect_px(track_x0, track_y0, track_w + fin_w, lane_h * LANES as i32, self.th.border);

        // Photo-finish summary pill when finished
        if self.phase == RacePhase::Finished {
            if let Some(wi) = self.winner_idx {
                let res_r = st.y0 + st.h - 1;
                let msg = format!(
                    " ★ ФИНИШ: #{} {} (×{:.1}) · Отрыв +{:.2}с · Итог: {} ",
                    wi + 1,
                    ROACH_NAMES[wi],
                    self.roaches[wi].odds,
                    self.last_margin_s,
                    fmt_signed_rub(self.last_delta)
                );
                let pill_col = if wi == self.pick { self.th.good } else { self.th.bad };
                let mx = st.x0 + st.w.saturating_sub(msg.chars().count() + 2) / 2;
                canvas.put_pill(mx, res_r, &msg, self.th.bg, pill_col, true);
            }
        }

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
                        "Space",
                        match self.speed_mult {
                            1 => "УСКОРИТЬ ×2",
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
                "Ставь на кибер-тараканов в забеге с лужами, турбо-падами и фотофинишем!",
                &[
                    ("×2–9", self.th.gold, "Честные коэффициенты по форме бегунов"),
                    ("ЛУЖИ", COL_CYAN_MID, "Тормозят бегунов и поднимают брызги"),
                    ("ТУРБО", self.th.warn, "Оранжевые стрелки дают огненный рывок!"),
                ],
                &[
                    ("1-5 / ↑↓", "Выбрать кибер-таракана"),
                    ("← / →", "Изменить ставку"),
                    ("Space", "Старт забега / Ускорение ×2 / ×4"),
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
                    "• Выбери своего фаворита [1-5 / ↑↓], настрой ставку [←/→] и жми [Space]!",
                    "• Голубые лужи замедляют бегунов; оранжевые шевроны зажигают нитро-ускорение!",
                    "• Во время забега жми [Space], чтобы переключать скорость камеры: ×1 → ×2 → ×4.",
                    "• Закончился банк? Нажми [R] для мгновенных новых 1 000 ₽.",
                ],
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
