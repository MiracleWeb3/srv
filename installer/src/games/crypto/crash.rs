//! Crash // Ascent — Giant scaled pixel-art rocket, smooth exponential half-block curve,
//! HUGE BigFont live multiplier, SHA-256 Provably Fair round hashes, and explosive crash detonation.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_starfield, fmt_rub, fmt_signed_rub, pick_big_scale, step_bet,
    StageRect, BET_STEPS, COL_CYAN_HI, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID,
    COL_SILVER_HI, START_BANK,
};
use crate::sha256::{sha256_bytes, sha256_hex};
use crate::term::Key;

const ROCKET_F0: &[&str] = &[
    "...........WWW..",
    ".........WWWWWW.",
    "........WWWWWWR.",
    ".......WWWCCWWR.",
    "......WWWCCCWW..",
    ".....WWWWCCWWW..",
    "....WWWWWWWWW...",
    "...RRWWWWWWW....",
    "..RRRWWWWWW.....",
    "..RR.WWWWW......",
    "....OOOWWRR.....",
    "...GGGO.RRR.....",
    "..GGG....RR.....",
    ".GG.............",
];

const ROCKET_F1: &[&str] = &[
    "...........WWW..",
    ".........WWWWWW.",
    "........WWWWWWR.",
    ".......WWWCCWWR.",
    "......WWWCCCWW..",
    ".....WWWWCCWWW..",
    "....WWWWWWWWW...",
    "...RRWWWWWWW....",
    "..RRRWWWWWW.....",
    "..RR.WWWWW......",
    "...OOOOWWRR.....",
    "..GGGG..RRR.....",
    ".GGO.....RR.....",
    "GG..............",
];

const ROCKET_PAL: &[(char, Rgb)] = &[
    ('W', COL_SILVER_HI),
    ('C', COL_CYAN_HI),
    ('R', COL_RUBY_MID),
    ('O', rgb(246, 152, 64)),
    ('G', COL_GOLD_HI),
];

const AUTO_TARGETS: &[f64] = &[0.0, 1.5, 2.0, 3.0, 5.0, 10.0];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Betting,
    Flying,
    Crashed,
}

pub struct CrashAscent {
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
    auto_idx: usize,

    phase: Phase,
    time_all: f32,
    flight_t: f32,
    mult: f64,
    crash_point: f64,
    cashed_out: bool,
    cashout_mult: f64,
    cashout_payout: i64,
    crash_timer: f32,
    shake_t: f32,

    // Provably fair SHA-256
    seed_hex: String,
    nonce: u64,
    round_hash: String,
    history: Vec<f64>,

    // Screen-space last rocket tip for particles & spotlight
    last_tip_norm: (f32, f32),
    particles: ParticlePool,
    popups: PopupManager,
}

impl CrashAscent {
    fn new(w: usize, h: usize) -> Self {
        let mut rng = Rng::from_time();
        let seed_hex = format!("{:016x}", rng.next_u64());
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("slate")],
            rng,
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 100,
            auto_idx: 0,
            phase: Phase::Betting,
            time_all: 0.0,
            flight_t: 0.0,
            mult: 1.0,
            crash_point: 2.5,
            cashed_out: false,
            cashout_mult: 0.0,
            cashout_payout: 0,
            crash_timer: 0.0,
            shake_t: 0.0,
            seed_hex,
            nonce: 0,
            round_hash: String::new(),
            history: vec![1.42, 3.85, 1.12, 6.20, 2.34, 1.88],
            last_tip_norm: (0.2, 0.2),
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.prepare_next_hash();
        g
    }

    fn prepare_next_hash(&mut self) {
        self.nonce += 1;
        let payload = format!("srv-crash:{}:{}", self.seed_hex, self.nonce);
        self.round_hash = sha256_hex(payload.as_bytes());
        let bytes = sha256_bytes(payload.as_bytes());
        let raw = u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        // Provably fair 97% RTP exponential crash distribution
        if raw % 33 == 0 {
            self.crash_point = 1.02;
        } else {
            let u = ((raw >> 12) as f64) / ((1u64 << 52) as f64);
            let raw_m = (0.97 / (1.0 - u).max(0.0001)).clamp(1.03, 99.0);
            self.crash_point = (raw_m * 100.0).floor() / 100.0;
        }
    }

    fn launch_round(&mut self, sfx: &mut Sfx) {
        if self.bank < BET_STEPS[0] {
            return;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;
        self.prepare_next_hash();
        self.phase = Phase::Flying;
        self.flight_t = 0.0;
        self.mult = 1.0;
        self.cashed_out = false;
        self.cashout_mult = 0.0;
        self.cashout_payout = 0;
        self.crash_timer = 0.0;
        self.shake_t = 0.0;
        self.particles.clear();
        sfx.play(SfxKind::Boost);
    }

    fn do_cashout(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Flying || self.cashed_out {
            return;
        }
        self.cashed_out = true;
        self.cashout_mult = self.mult;
        let payout = (self.bet as f64 * self.mult).round() as i64;
        self.cashout_payout = payout;
        self.bank += payout;
        if self.bank > self.best {
            self.best = self.bank;
        }
        let profit = payout - self.bet;
        sfx.play(SfxKind::Win);
        let st = StageRect::compute(self.w, self.h, 3);
        let px = st.px0 as f32 + self.last_tip_norm.0 * st.pw as f32;
        let py = st.py0 as f32 + self.last_tip_norm.1 * st.ph as f32;
        self.particles.burst(&mut self.rng, px, py, 28, 42.0, COL_GOLD_HI, self.th.good, 18.0);
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + st.h / 2) as f32,
            format!("ЗАБРАНО ×{:.2} ({})", self.cashout_mult, fmt_signed_rub(profit)),
            self.th.bg,
            self.th.good,
        );
    }

    fn trigger_crash(&mut self, sfx: &mut Sfx) {
        self.phase = Phase::Crashed;
        self.mult = self.crash_point;
        self.crash_timer = 0.0;
        self.shake_t = 0.35;
        self.history.insert(0, self.crash_point);
        if self.history.len() > 14 {
            self.history.pop();
        }
        self.bet = clamp_bet(self.bet, self.bank);
        sfx.play(SfxKind::Crash);

        let st = StageRect::compute(self.w, self.h, 3);
        let px = st.px0 as f32 + self.last_tip_norm.0 * st.pw as f32;
        let py = st.py0 as f32 + self.last_tip_norm.1 * st.ph as f32;
        self.particles.burst(&mut self.rng, px, py, 56, 68.0, COL_GOLD_HI, COL_RUBY_MID, 28.0);
        self.particles.burst(&mut self.rng, px, py, 24, 34.0, COL_RUBY_HI, rgb(250, 140, 60), 12.0);
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.phase = Phase::Betting;
        sfx.play(SfxKind::Coin);
        self.popups.push(
            (self.w / 2) as f32,
            (self.h / 2) as f32,
            "+1 000 ₽ пополнено!",
            self.th.bg,
            self.th.gold,
        );
    }

    fn compute_curve_point(&self, t_sec: f32, max_t: f32, max_m: f64, c_x0: i32, c_y0: i32, c_w: i32, c_h: i32) -> (i32, i32) {
        let m = (0.165 * t_sec as f64).exp();
        let fx = (t_sec / max_t.max(1.0)).clamp(0.0, 1.0);
        let fy = ((m - 1.0) / (max_m - 1.0).max(0.25)).clamp(0.0, 1.0) as f32;
        let x = c_x0 + (fx * c_w as f32).round() as i32;
        let y = c_y0 + c_h - (fy * c_h as f32).round() as i32;
        (x, y)
    }
}

impl Game for CrashAscent {
    fn title(&self) -> &str {
        "Crash // Ascent"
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
                self.launch_round(sfx);
            }
            return;
        }

        let broke = self.phase != Phase::Flying && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke || self.phase == Phase::Crashed {
                if broke {
                    self.refill(sfx);
                } else {
                    self.phase = Phase::Betting;
                    sfx.play(SfxKind::Select);
                }
            }
            return;
        }

        match self.phase {
            Phase::Betting => match key {
                Key::Left => {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Up => {
                    self.auto_idx = (self.auto_idx + 1) % AUTO_TARGETS.len();
                    sfx.play(SfxKind::Select);
                }
                Key::Down => {
                    self.auto_idx = (self.auto_idx + AUTO_TARGETS.len() - 1) % AUTO_TARGETS.len();
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    if !broke {
                        self.launch_round(sfx);
                    }
                }
                _ => {}
            },
            Phase::Flying => match key {
                Key::Space | Key::Enter | Key::Alt => {
                    self.do_cashout(sfx);
                }
                _ => {}
            },
            Phase::Crashed => match key {
                Key::Left => {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    self.phase = Phase::Betting;
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    self.phase = Phase::Betting;
                    sfx.play(SfxKind::Chip);
                }
                Key::Up => {
                    self.auto_idx = (self.auto_idx + 1) % AUTO_TARGETS.len();
                    sfx.play(SfxKind::Select);
                }
                Key::Down => {
                    self.auto_idx = (self.auto_idx + AUTO_TARGETS.len() - 1) % AUTO_TARGETS.len();
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    if broke {
                        self.refill(sfx);
                    } else {
                        self.launch_round(sfx);
                    }
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.time_all += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }

        if !self.started {
            // Smooth preview animation behind start card
            self.flight_t = (self.time_all * 0.9) % 7.0;
            self.mult = (0.165 * self.flight_t as f64).exp();
            return;
        }

        match self.phase {
            Phase::Flying => {
                self.flight_t += dt;
                self.mult = (0.165 * self.flight_t as f64).exp();

                // Track normalized rocket tip for accurate exhaust & crash explosions across resizes
                let max_t = (self.flight_t * 1.25).max(5.5);
                let max_m = (self.mult * 1.25).max(2.4);
                let fx = (self.flight_t / max_t).clamp(0.0, 1.0);
                let fy = ((self.mult - 1.0) / (max_m - 1.0).max(0.25)).clamp(0.0, 1.0) as f32;
                self.last_tip_norm = (0.06 + fx * 0.84, 0.92 - fy * 0.80);

                // Exhaust sparks behind rocket
                if self.rng.f32() < 0.65 {
                    let st = StageRect::compute(self.w, self.h, 3);
                    let px = st.px0 as f32 + self.last_tip_norm.0 * st.pw as f32 - 3.0;
                    let py = st.py0 as f32 + self.last_tip_norm.1 * st.ph as f32 + 3.0;
                    self.particles.burst(
                        &mut self.rng,
                        px,
                        py,
                        2,
                        18.0,
                        COL_GOLD_HI,
                        rgb(236, 118, 54),
                        6.0,
                    );
                }

                // Auto-cashout check
                let auto_t = AUTO_TARGETS[self.auto_idx];
                if !self.cashed_out && auto_t > 1.0 && self.mult >= auto_t && self.mult < self.crash_point {
                    self.mult = auto_t;
                    self.do_cashout(sfx);
                }

                if self.mult >= self.crash_point {
                    self.trigger_crash(sfx);
                }
            }
            Phase::Crashed => {
                self.crash_timer += dt;
            }
            Phase::Betting => {}
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let auto_lbl = if self.auto_idx == 0 {
            "Выкл".to_string()
        } else {
            format!("×{:.1}", AUTO_TARGETS[self.auto_idx])
        };

        draw_top_stats(
            canvas,
            &self.th,
            "CRASH // ASCENT",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Авто:", auto_lbl, self.th.muted),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let broke = self.phase != Phase::Flying && self.bank < BET_STEPS[0];

        let (banner_txt, banner_col) = if !self.started {
            ("РАКЕТА ГОТОВА К ВЗЛЁТУ — УСПЕЙ ЗАБРАТЬ ДО ВЗРЫВА!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ БЕСПЛАТНЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.phase {
                Phase::Betting => ("ВЫБЕРИ СТАВКУ [←/→] И ЖМИ [SPACE] ДЛЯ СТАРТА!", self.th.accent),
                Phase::Flying if self.cashed_out => (
                    "ВЫИГРЫШ ЗАБРАН! НАБЛЮДАЕМ ДО ТОЧКИ КРАША…",
                    self.th.good,
                ),
                Phase::Flying => ("ПОЛЁТ ИДЁТ! ЖМИ [SPACE] ЧТОБЫ ЗАБРАТЬ КУШ!", self.th.gold),
                Phase::Crashed if self.cashed_out => (
                    "РАКЕТА ВЗОРВАЛАСЬ — НО ТЫ УСПЕЛ ЗАБРАТЬ ВЫИГРЫШ!",
                    self.th.good,
                ),
                Phase::Crashed => ("БУМ! РАКЕТА ВЗОРВАЛАСЬ — ЖМИ [SPACE] ДЛЯ НОВОГО ЗАПУСКА", self.th.bad),
            }
        };
        draw_turn_banner(canvas, &self.th, 1, banner_txt, banner_col);

        // Main flight stage
        let st = StageRect::compute(canvas.w, canvas.h, 3);
        let shake_x = if self.shake_t > 0.0 {
            ((self.time_all * 75.0).sin() * 2.5 * (self.shake_t / 0.35)).round() as i32
        } else {
            0
        };
        let shake_y = if self.shake_t > 0.0 {
            ((self.time_all * 63.0).cos() * 2.0 * (self.shake_t / 0.35)).round() as i32
        } else {
            0
        };

        // Deep cosmos chart box filling entire stage
        let frame_bg_top = rgb(10, 14, 24);
        let frame_bg_bot = lerp_rgb(self.th.bg, rgb(18, 26, 44), 0.7);
        canvas.fill_rect_grad_v(st.px0, st.py0, st.pw, st.ph, frame_bg_top, frame_bg_bot);
        let border_col = match self.phase {
            Phase::Crashed if !self.cashed_out => self.th.bad,
            Phase::Flying if self.cashed_out => self.th.good,
            Phase::Flying => self.th.accent2,
            _ => self.th.border,
        };
        canvas.stroke_rect_px(st.px0, st.py0, st.pw, st.ph, border_col);

        let star_speed = if self.phase == Phase::Flying || !self.started {
            (1.2 + self.mult as f32 * 0.6).min(12.0)
        } else {
            0.4
        };
        draw_starfield(canvas, &st, self.time_all, star_speed, &self.th);

        // Recent crash pills strip cleanly inside top of stage
        let pills_row = st.y0 + 1;
        let hash_short = if self.round_hash.len() >= 14 {
            format!("SHA-256: {}… #{}", &self.round_hash[..12], self.nonce)
        } else {
            format!("SHA-256 #{}", self.nonce)
        };
        canvas.put_text_clipped(
            st.x0 + 2,
            pills_row,
            st.w.saturating_sub(4),
            &hash_short,
            self.th.muted,
            None,
            false,
        );

        let mut px_c = st.x0 + 2 + hash_short.chars().count() + 3;
        for &hm in &self.history {
            let txt = format!("{:.2}×", hm);
            let need = txt.chars().count() + 3;
            if px_c + need >= st.x0 + st.w - 2 {
                break;
            }
            let pbg = if hm >= 10.0 {
                COL_GOLD_MID
            } else if hm >= 3.0 {
                self.th.good
            } else if hm >= 1.5 {
                self.th.accent2
            } else {
                self.th.bad
            };
            let used = canvas.put_pill(px_c, pills_row, &txt, self.th.bg, pbg, true);
            px_c += used + 1;
        }

        // Inner graph coordinates
        let pad_l = if st.w >= 110 { 10 } else { 7 };
        let pad_r = if st.w >= 110 { 10 } else { 5 };
        let c_x0 = st.px0 + pad_l + shake_x;
        let c_y0 = st.py0 + 6 + shake_y;
        let c_w = (st.pw - pad_l - pad_r).max(16);
        let c_h = (st.ph - 10).max(10);

        // Dynamic axes scaling so rocket climbs across ~78% of chart smoothly
        let disp_t = if self.phase == Phase::Betting && self.started {
            0.0
        } else {
            self.flight_t
        };
        let disp_m = if self.phase == Phase::Betting && self.started {
            1.0
        } else {
            self.mult
        };
        let max_t = (disp_t * 1.25).max(5.5);
        let max_m = (disp_m * 1.25).max(2.4);

        // Subtle horizontal altitude grid lines
        let grid_col = lerp_rgb(frame_bg_bot, self.th.border, 0.42);
        let levels = 4;
        for i in 0..=levels {
            let frac = i as f32 / levels as f32;
            let gy = c_y0 + c_h - (frac * c_h as f32).round() as i32;
            for gx in (c_x0..=(c_x0 + c_w)).step_by(3) {
                canvas.set_px(gx, gy, grid_col);
            }
            let m_val = 1.0 + (max_m - 1.0) * frac as f64;
            let gr = (gy / 2).max(0) as usize;
            if gr > pills_row && gr < st.y0 + st.h {
                let lbl = format!("{:.1}×", m_val);
                canvas.put_text(st.x0 + 1, gr, &lbl, self.th.muted, None, false);
            }
        }
        // Baseline & left axis
        canvas.fill_rect_px(c_x0, c_y0 + c_h, c_w + 1, 1, self.th.border);
        canvas.fill_rect_px(c_x0, c_y0, 1, c_h + 1, self.th.border);

        // Plot smooth exponential curve + shaded glow under curve
        let curve_col = match self.phase {
            Phase::Crashed if !self.cashed_out => self.th.bad,
            Phase::Flying if self.cashed_out => self.th.gold,
            _ => self.th.good,
        };
        let fill_col = lerp_rgb(frame_bg_bot, curve_col, 0.22);

        let steps = (c_w / 2).clamp(24, 140);
        let mut prev = (c_x0, c_y0 + c_h);
        let mut tip = prev;

        if disp_t > 0.01 {
            for s in 1..=steps {
                let st_t = disp_t * (s as f32 / steps as f32);
                let pt = self.compute_curve_point(st_t, max_t, max_m, c_x0, c_y0, c_w, c_h);
                // Vertical subtle shaded ribbon below curve
                let x_lo = prev.0.min(pt.0);
                let x_hi = prev.0.max(pt.0);
                for fx in x_lo..=x_hi {
                    let y_top = pt.1.clamp(c_y0, c_y0 + c_h);
                    let h_fill = (c_y0 + c_h - y_top).max(0);
                    if h_fill > 0 {
                        canvas.fill_rect_px(fx, y_top, 1, h_fill, fill_col);
                    }
                }
                prev = pt;
                tip = pt;
            }
            // Second pass: crisp thick curve stroke over fill
            prev = (c_x0, c_y0 + c_h);
            let thickness = if st.ph >= 70 { 3 } else { 2 };
            for s in 1..=steps {
                let st_t = disp_t * (s as f32 / steps as f32);
                let pt = self.compute_curve_point(st_t, max_t, max_m, c_x0, c_y0, c_w, c_h);
                canvas.thick_line_px(prev.0, prev.1, pt.0, pt.1, thickness, curve_col);
                prev = pt;
            }
        } else {
            // Rocket poised on launch pad at bottom-left
            tip = (c_x0 + 8, c_y0 + c_h - 6);
        }

        // Rocket or Crash Explosion at tip!
        let r_scale = ((st.ph as f32 / 36.0).min(st.pw as f32 / 78.0)).clamp(0.95, 2.5);
        if self.phase == Phase::Crashed && self.started {
            // Expanding shockwave rings + fiery detonation core
            let r1 = (6.0 + self.crash_timer * 44.0).min(38.0) as i32;
            let r2 = (2.0 + self.crash_timer * 26.0).min(24.0) as i32;
            if self.crash_timer < 1.1 {
                canvas.stroke_circle_px(tip.0, tip.1, r1, self.th.bad);
                canvas.stroke_circle_px(tip.0, tip.1, r2, COL_GOLD_HI);
            }
            if self.crash_timer < 0.35 {
                let core = (10.0 * (1.0 - self.crash_timer / 0.35)) as i32;
                canvas.fill_circle_px(tip.0, tip.1, core.max(2), COL_GOLD_HI);
            }
        } else {
            let frame = if ((self.time_all * 16.0) as u32) % 2 == 0 {
                ROCKET_F0
            } else {
                ROCKET_F1
            };
            let bob = if self.phase == Phase::Betting && self.started {
                ((self.time_all * 4.0).sin() * 1.5).round() as i32
            } else {
                0
            };
            blit_sprite_centered(
                canvas,
                frame,
                ROCKET_PAL,
                tip.0,
                tip.1 + bob,
                r_scale,
                r_scale,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // Particles on top of chart
        self.particles.render(canvas);

        // HUGE BigFont live multiplier centered cleanly in upper-center sky!
        let mult_str = format!("{:.2}×", disp_m);
        let (sx, sy) = pick_big_scale(st.pw - 18, st.ph / 2, &mult_str, 3, 3);
        let (top_c, bot_c) = match self.phase {
            Phase::Crashed if !self.cashed_out => (COL_RUBY_HI, self.th.bad),
            Phase::Flying if self.cashed_out => (COL_GOLD_HI, self.th.good),
            Phase::Flying => (rgb(252, 248, 236), self.th.gold),
            _ => (self.th.text, self.th.accent2),
        };
        let big_y = st.py0 + (st.ph / 5).max(8);
        draw_big_centered(canvas, st.cx_px(), big_y, &mult_str, sx, sy, top_c, bot_c, true);

        // Clean subtitle directly under BigFont multiplier
        let sub_row = ((big_y + 7 * sy + 3) / 2) as usize;
        if sub_row + 1 < st.y0 + st.h {
            let sub = if self.phase == Phase::Flying && !self.cashed_out {
                let pot = (self.bet as f64 * disp_m).round() as i64;
                format!("Выплата сейчас: {} ({})", fmt_rub(pot), fmt_signed_rub(pot - self.bet))
            } else if self.cashed_out {
                format!(
                    "ЗАБРАНО ×{:.2} · Выплата {} ({})",
                    self.cashout_mult,
                    fmt_rub(self.cashout_payout),
                    fmt_signed_rub(self.cashout_payout - self.bet)
                )
            } else if self.phase == Phase::Crashed && self.started {
                format!("КРАШ НА {:.2}× · Ставка {} сгорела", self.crash_point, fmt_rub(self.bet))
            } else {
                format!("Ставка: {} · Авто-вывод: {}", fmt_rub(self.bet), if self.auto_idx == 0 { "Выкл".to_string() } else { format!("×{:.1}", AUTO_TARGETS[self.auto_idx]) })
            };
            let sub_col = if self.cashed_out {
                self.th.good
            } else if self.phase == Phase::Crashed && self.started {
                self.th.bad
            } else {
                self.th.gold
            };
            canvas.put_text_centered(st.x0 + 2, st.w - 4, sub_row, &sub, sub_col, None, true);
        }

        self.popups.render(canvas);

        // Bottom context Russian buttons
        let btns: Vec<ActionBtn> = if broke {
            vec![
                ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else {
            match self.phase {
                Phase::Flying if !self.cashed_out => vec![
                    ActionBtn::primary("Space", "ЗАБРАТЬ!", self.th.good),
                    ActionBtn::normal("?", "Правила", self.th.muted),
                ],
                Phase::Flying => vec![
                    ActionBtn::normal("Space", "Выигрыш забран", self.th.good),
                ],
                Phase::Betting => vec![
                    ActionBtn::primary("Space", "ЗАПУСК РАКЕТЫ", self.th.gold),
                    ActionBtn::normal("←/→", "Ставка", self.th.accent2),
                    ActionBtn::normal("↑/↓", "Авто-вывод", self.th.accent),
                    ActionBtn::normal("?", "Правила", self.th.muted),
                ],
                Phase::Crashed => vec![
                    ActionBtn::primary("Space", "ЕЩЁ ПОЛЁТ", self.th.gold),
                    ActionBtn::normal("←/→", "Ставка", self.th.accent2),
                    ActionBtn::normal("↑/↓", "Авто-вывод", self.th.accent),
                ],
            }
        };
        draw_action_buttons(canvas, &self.th, &btns);

        // Modal overlays
        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "CRASH // ASCENT",
                "Ракета разгоняет множитель — успей забрать выигрыш до взрыва!",
                &[
                    ("×2.5", self.th.good, "Растущий множитель в реальном времени"),
                    ("SHA", self.th.accent2, "Честный SHA-256 хэш каждого полёта"),
                    ("БУМ", self.th.bad, "Не успел нажать Space — ставка сгорает"),
                ],
                &[
                    ("Space", "Запуск ракеты / ЗАБРАТЬ выигрыш!"),
                    ("← / →", "Изменить размер ставки"),
                    ("↑ / ↓", "Авто-вывод (1.5× .. 10×)"),
                ],
                self.time_all,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На счету меньше минимальной ставки (10 ₽).",
                "Нажми [R] или [Space], чтобы мгновенно пополнить банк на 1 000 ₽!",
                &format!("Лучший банк: {} · Раундов: {}", fmt_rub(self.best), self.nonce),
                false,
                None,
                self.time_all,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: CRASH // ASCENT",
                &[
                    "• Выбери ставку [←/→] и жми [Space] — ракета начинает взлёт от 1.00×.",
                    "• Множитель растёт по экспоненте. Жми [Space] в любой момент — ЗАБРАТЬ!",
                    "• Если ракета взорвалась раньше вывода — текущая ставка сгорает.",
                    "• [↑/↓] задаёт Авто-вывод: ракета сама зафиксирует прибыль на цели.",
                    "• Каждый раунд определяется криптографическим SHA-256 хэшем.",
                    "• Закончились фишки? Жми [R] — мгновенно получишь новые 1 000 ₽.",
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

pub fn create_crash_ascent(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CrashAscent::new(w, h))
}
