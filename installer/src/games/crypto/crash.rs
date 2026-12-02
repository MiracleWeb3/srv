//! Crash // Ascent — 64-bit HD Space Rocket tilted along curve tangent,
//! altitude atmosphere transition (sky → stratosphere → deep space via `draw_hd_space_backdrop`),
//! smooth glowing `aa_line_hd` trajectory with shaded gradient area, clear auto-cashout target line,
//! dramatic shockwave detonation, and SHA-256 Provably Fair round hashes.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::{draw_hd_rocket, draw_hd_space_backdrop};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, pick_big_scale, step_bet, StageRect,
    BET_STEPS, COL_CYAN_HI, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID, START_BANK,
};
use crate::sha256::{sha256_bytes, sha256_hex};
use crate::term::Key;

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
            last_tip_norm: (0.14, 0.85),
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
        self.particles.burst(&mut self.rng, px, py, 32, 44.0, COL_GOLD_HI, self.th.good, 18.0);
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
        self.shake_t = 0.38;
        self.history.insert(0, self.crash_point);
        if self.history.len() > 14 {
            self.history.pop();
        }
        self.bet = clamp_bet(self.bet, self.bank);
        sfx.play(SfxKind::Crash);

        let st = StageRect::compute(self.w, self.h, 3);
        let px = st.px0 as f32 + self.last_tip_norm.0 * st.pw as f32;
        let py = st.py0 as f32 + self.last_tip_norm.1 * st.ph as f32;
        self.particles.burst(&mut self.rng, px, py, 60, 72.0, COL_GOLD_HI, COL_RUBY_MID, 26.0);
        self.particles.burst(&mut self.rng, px, py, 28, 38.0, COL_RUBY_HI, rgb(252, 146, 60), 10.0);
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

    fn compute_curve_hd(
        t_sec: f32,
        max_t: f32,
        max_m: f64,
        c_hx0: i32,
        c_hy0: i32,
        c_hdw: i32,
        c_hdh: i32,
    ) -> (f32, f32) {
        let m = (0.165 * t_sec as f64).exp();
        let fx = (t_sec / max_t.max(1.0)).clamp(0.0, 1.0);
        let fy = ((m - 1.0) / (max_m - 1.0).max(0.25)).clamp(0.0, 1.0) as f32;
        let x = c_hx0 as f32 + fx * c_hdw as f32;
        let y = (c_hy0 + c_hdh) as f32 - fy * c_hdh as f32;
        (x, y)
    }

    fn altitude_zone(mult: f64) -> &'static str {
        if mult < 1.6 {
            "ТРОПОСФЕРА"
        } else if mult < 3.0 {
            "СТРАТОСФЕРА"
        } else if mult < 6.0 {
            "МЕЗОСФЕРА"
        } else if mult < 14.0 {
            "ОРБИТА"
        } else {
            "ДАЛЬНИЙ КОСМОС"
        }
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
            self.flight_t = (self.time_all * 0.9) % 7.5;
            self.mult = (0.165 * self.flight_t as f64).exp();
            return;
        }

        match self.phase {
            Phase::Flying => {
                self.flight_t += dt;
                self.mult = (0.165 * self.flight_t as f64).exp();

                let max_t = (self.flight_t * 1.25).max(5.5);
                let max_m = (self.mult * 1.25).max(2.4);
                let fx = (self.flight_t / max_t).clamp(0.0, 1.0);
                let fy = ((self.mult - 1.0) / (max_m - 1.0).max(0.25)).clamp(0.0, 1.0) as f32;
                self.last_tip_norm = (0.08 + fx * 0.80, 0.90 - fy * 0.78);

                if self.rng.f32() < 0.70 {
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
                        rgb(242, 118, 52),
                        8.0,
                    );
                }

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
            "CRASH // ASCENT · HD",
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
            ("РАКЕТА НА СТАРТЕ — ПРОБИВАЙ АТМОСФЕРУ И ЗАБИРАЙ КУШ ДО ВЗРЫВА!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ БЕСПЛАТНЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.phase {
                Phase::Betting => ("ВЫБЕРИ СТАВКУ [←/→], АВТО-ВЫВОД [↑/↓] И ЖМИ [SPACE]!", self.th.accent),
                Phase::Flying if self.cashed_out => ("ВЫИГРЫШ ЗАБРАН! НАБЛЮДАЕМ ДО ТОЧКИ КРАША…", self.th.good),
                Phase::Flying => ("ПОЛЁТ ИДЁТ! ЖМИ [SPACE] ЧТОБЫ ЗАБРАТЬ КУШ!", self.th.gold),
                Phase::Crashed if self.cashed_out => ("РАКЕТА ВЗОРВАЛАСЬ — НО ТЫ УСПЕЛ ЗАБРАТЬ ВЫИГРЫШ!", self.th.good),
                Phase::Crashed => ("БУМ! РАКЕТА ВЗОРВАЛАСЬ — ЖМИ [SPACE] ДЛЯ НОВОГО ЗАПУСКА", self.th.bad),
            }
        };
        draw_turn_banner(canvas, &self.th, 1, banner_txt, banner_col);

        let st = StageRect::compute(canvas.w, canvas.h, 3);
        let shake_hx = if self.shake_t > 0.0 {
            ((self.time_all * 78.0).sin() * 5.0 * (self.shake_t / 0.38)).round() as i32
        } else {
            0
        };
        let shake_hy = if self.shake_t > 0.0 {
            ((self.time_all * 64.0).cos() * 2.5 * (self.shake_t / 0.38)).round() as i32
        } else {
            0
        };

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

        // 1. 64-BIT SPACE BACKDROP + DYNAMIC ALTITUDE ATMOSPHERE TRANSITION (SKY → STRATOSPHERE → DEEP SPACE)!
        let scroll = self.time_all * 12.0 + disp_t * 36.0;
        draw_hd_space_backdrop(canvas, st.hy0(), st.hy0() + st.hdh(), scroll, self.time_all);

        // Altitude 0.0 (1.0x ground sky) -> 0.5 (stratosphere violet) -> 1.0 (deep space)
        let alt = ((disp_m.max(1.0).ln() / 2.2) as f32).clamp(0.0, 1.0);
        if alt < 0.96 {
            let sky_alpha = (1.0 - alt) * 0.72;
            let strat_alpha = (1.0 - (alt - 0.38).abs() * 2.4).clamp(0.0, 1.0) * 0.42;
            // Lower blue atmospheric haze near bottom of chart
            let atmos_h = ((st.hdh() as f32) * (0.45 + 0.55 * (1.0 - alt))).round() as i32;
            let atmos_y0 = st.hy0() + st.hdh() - atmos_h;
            let bands = 8;
            for b in 0..bands {
                let f = b as f32 / bands as f32;
                let by = atmos_y0 + (b * atmos_h) / bands;
                let bh = (atmos_h / bands + 1).max(1);
                let col = lerp_rgb(rgb(28, 42, 86), rgb(64, 128, 186), f);
                canvas.fill_rect_alpha_hd(st.hx0(), by, st.hdw(), bh, col, sky_alpha * (0.25 + 0.75 * f));
            }
            if strat_alpha > 0.03 {
                canvas.fill_rect_alpha_hd(
                    st.hx0(),
                    st.hy0() + st.hdh() / 3,
                    st.hdw(),
                    (st.hdh() * 2) / 3,
                    rgb(92, 46, 128),
                    strat_alpha,
                );
            }
            // Drifting translucent cloud wisps at low altitude
            if alt < 0.55 {
                let cloud_fade = (1.0 - alt / 0.55) * 0.32;
                for c in 0..6 {
                    let cx = st.hx0()
                        + (((c as f32 * 97.0 - scroll * 1.4).rem_euclid(st.hdw().max(1) as f32)) as i32);
                    let cy = st.hy0() + st.hdh() - 6 - (c * 7 % (st.hdh() / 2).max(4));
                    canvas.radial_glow_hd(cx, cy, 26 + c * 4, 4, rgb(206, 232, 252), cloud_fade);
                }
            }
        }

        // Subtle launchpad glow at bottom-left on low altitude
        if alt < 0.35 {
            canvas.radial_glow_hd(
                st.hx0() + 28,
                st.hy0() + st.hdh() - 4,
                44,
                14,
                rgb(246, 178, 86),
                (1.0 - alt / 0.35) * 0.28,
            );
        }

        let border_col = match self.phase {
            Phase::Crashed if !self.cashed_out => self.th.bad,
            Phase::Flying if self.cashed_out => self.th.good,
            Phase::Flying => self.th.accent2,
            _ => self.th.border,
        };
        canvas.stroke_rect_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), border_col);

        // 2. RECENT CRASH PILLS + SHA-256 HASH + ALTITUDE ZONE BADGE
        let pills_row = st.y0 + 1;
        let hash_short = if self.round_hash.len() >= 14 {
            format!("SHA-256: {}… #{}", &self.round_hash[..10], self.nonce)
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

        let alt_lbl = format!(" {} ", Self::altitude_zone(disp_m));
        let alt_x = (st.x0 + st.w).saturating_sub(alt_lbl.chars().count() + 2);
        canvas.put_pill(
            alt_x,
            pills_row,
            alt_lbl.trim(),
            self.th.bg,
            lerp_rgb(COL_CYAN_HI, rgb(186, 134, 242), alt),
            true,
        );

        let mut px_c = st.x0 + 2 + hash_short.chars().count() + 2;
        for &hm in &self.history {
            let txt = format!("{:.2}×", hm);
            let need = txt.chars().count() + 3;
            if px_c + need >= alt_x.saturating_sub(2) {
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

        // 3. INNER HD GRAPH COORDINATES
        let pad_l_cells = if st.w >= 110 { 10 } else { 7 };
        let pad_r_cells = if st.w >= 110 { 12 } else { 6 };
        let c_hx0 = st.hx0() + pad_l_cells * 2 + shake_hx;
        let c_hy0 = st.hy0() + 6 + shake_hy;
        let c_hdw = (st.hdw() - (pad_l_cells + pad_r_cells) * 2).max(32);
        let c_hdh = (st.hdh() - 10).max(12);

        let max_t = (disp_t * 1.25).max(5.5);
        let max_m = (disp_m * 1.25).max(2.4);

        // Horizontal altitude grid lines in HD
        let grid_col = rgb(58, 72, 102);
        let levels = 4;
        for i in 0..=levels {
            let frac = i as f32 / levels as f32;
            let gy = c_hy0 + c_hdh - (frac * c_hdh as f32).round() as i32;
            for gx in (c_hx0..=(c_hx0 + c_hdw)).step_by(6) {
                canvas.blend_hd(gx, gy, grid_col, 0.55);
                canvas.blend_hd(gx + 1, gy, grid_col, 0.55);
            }
            let m_val = 1.0 + (max_m - 1.0) * frac as f64;
            let gr = (gy / 2).max(0) as usize;
            if gr > pills_row && gr < st.y0 + st.h {
                let lbl = format!("{:.1}×", m_val);
                canvas.put_text(st.x0 + 1, gr, &lbl, self.th.muted, None, false);
            }
        }
        // Baseline & left axis
        canvas.fill_rect_hd(c_hx0, c_hy0 + c_hdh, c_hdw + 2, 1, self.th.border);
        canvas.fill_rect_hd(c_hx0, c_hy0, 2, c_hdh + 1, self.th.border);

        // 4. CLEAR AUTO-CASHOUT TARGET LINE!
        let auto_t = AUTO_TARGETS[self.auto_idx];
        if auto_t > 1.0 {
            let auto_reached = disp_m >= auto_t;
            let auto_col = if auto_reached { self.th.good } else { COL_GOLD_HI };
            if auto_t <= max_m {
                let fy = ((auto_t - 1.0) / (max_m - 1.0).max(0.25)).clamp(0.0, 1.0) as f32;
                let ay = c_hy0 + c_hdh - (fy * c_hdh as f32).round() as i32;
                for gx in (c_hx0..c_hx0 + c_hdw).step_by(8) {
                    canvas.fill_rect_hd(gx, ay, 5, 1, auto_col);
                }
                let ar = (ay / 2)
                    .clamp(pills_row as i32 + 1, ((st.y0 + st.h) as i32 - 1).max(pills_row as i32 + 1))
                    as usize;
                let lbl = format!("АВТО ×{:.1}", auto_t);
                let ax = ((c_hx0 + c_hdw) / 2 + 1)
                    .min((st.x0 + st.w).saturating_sub(lbl.chars().count() + 2) as i32)
                    .max(st.x0 as i32 + 1) as usize;
                canvas.put_pill(ax, ar, &lbl, self.th.bg, auto_col, true);
            } else {
                let lbl = format!("▲ АВТО ×{:.1}", auto_t);
                let ax = ((c_hx0 + c_hdw) / 2 + 1)
                    .min((st.x0 + st.w).saturating_sub(lbl.chars().count() + 2) as i32)
                    .max(st.x0 as i32 + 1) as usize;
                canvas.put_pill(ax, pills_row + 1, &lbl, self.th.bg, COL_GOLD_MID, true);
            }
        }

        // 5. SMOOTH GLOWING `aa_line_hd` TRAJECTORY CURVE + SHADED AREA UNDERNEATH!
        let curve_col = match self.phase {
            Phase::Crashed if !self.cashed_out => self.th.bad,
            Phase::Flying if self.cashed_out => COL_GOLD_HI,
            _ => self.th.good,
        };
        let curve_hi = match self.phase {
            Phase::Crashed if !self.cashed_out => COL_RUBY_HI,
            Phase::Flying if self.cashed_out => rgb(255, 250, 214),
            _ => rgb(198, 255, 224),
        };

        let steps = (c_hdw / 3).clamp(32, 160);
        let mut tip = (c_hx0 as f32 + 16.0, (c_hy0 + c_hdh - 6) as f32);
        let mut rocket_angle = -0.52f32;

        if disp_t > 0.01 {
            let mut prev = (c_hx0 as f32, (c_hy0 + c_hdh) as f32);
            // Pass 1: Smooth translucent shaded area underneath curve!
            for s in 1..=steps {
                let st_t = disp_t * (s as f32 / steps as f32);
                let pt = Self::compute_curve_hd(st_t, max_t, max_m, c_hx0, c_hy0, c_hdw, c_hdh);
                let x_lo = (prev.0.round() as i32).max(c_hx0);
                let x_hi = (pt.0.round() as i32).min(c_hx0 + c_hdw);
                for fx in x_lo..=x_hi {
                    let frac_x = if x_hi > x_lo {
                        (fx - x_lo) as f32 / (x_hi - x_lo) as f32
                    } else {
                        1.0
                    };
                    let y_top = (prev.1 + (pt.1 - prev.1) * frac_x).round() as i32;
                    let y_top = y_top.clamp(c_hy0, c_hy0 + c_hdh);
                    let h_fill = (c_hy0 + c_hdh - y_top).max(0);
                    if h_fill > 0 {
                        // Top bright edge glow fading smoothly down to baseline
                        let top_glow = h_fill.min(8);
                        canvas.fill_rect_alpha_hd(fx, y_top, 1, top_glow, curve_col, 0.28);
                        if h_fill > top_glow {
                            canvas.fill_rect_alpha_hd(
                                fx,
                                y_top + top_glow,
                                1,
                                h_fill - top_glow,
                                scale_rgb(curve_col, 0.72),
                                0.13,
                            );
                        }
                    }
                }
                prev = pt;
            }

            // Pass 2: Glowing anti-aliased curve via `aa_line_hd`!
            prev = (c_hx0 as f32, (c_hy0 + c_hdh) as f32);
            let mut prev_for_angle = prev;
            for s in 1..=steps {
                let st_t = disp_t * (s as f32 / steps as f32);
                let pt = Self::compute_curve_hd(st_t, max_t, max_m, c_hx0, c_hy0, c_hdw, c_hdh);
                // Soft outer neon halo
                canvas.aa_line_hd(prev.0, prev.1 - 1.2, pt.0, pt.1 - 1.2, curve_col, 0.35);
                canvas.aa_line_hd(prev.0, prev.1 + 1.2, pt.0, pt.1 + 1.2, curve_col, 0.35);
                // Crisp glowing core
                canvas.aa_line_hd(prev.0, prev.1, pt.0, pt.1, curve_hi, 0.95);
                canvas.aa_line_hd(prev.0, prev.1 + 0.6, pt.0, pt.1 + 0.6, curve_col, 0.85);
                if s + 3 >= steps && s < steps {
                    prev_for_angle = pt;
                }
                prev = pt;
                tip = pt;
            }
            let dx_vis = (tip.0 - prev_for_angle.0) * 0.5;
            let dy_vis = tip.1 - prev_for_angle.1;
            if dx_vis.abs() + dy_vis.abs() > 0.2 {
                rocket_angle = dy_vis.atan2(dx_vis).clamp(-1.35, -0.15);
            }
        }

        // 6. 64-BIT HD ROCKET OR DRAMATIC EXPLOSION SHOCKWAVE!
        let rocket_size = (c_hdh as f32 * 0.20).clamp(7.0, 14.0);
        if self.phase == Phase::Crashed && self.started {
            let ct = self.crash_timer;
            // Volumetric detonation fireball + double expanding circular HD shockwave rings!
            if ct < 0.75 {
                let glow_f = (1.0 - ct / 0.75).max(0.0);
                let gr = (12.0 + ct * 42.0) as i32;
                canvas.radial_glow_hd(tip.0 as i32, tip.1 as i32, gr * 2, gr, rgb(252, 132, 56), glow_f * 0.85);
            }
            if ct < 1.3 {
                let r1 = (5.0 + ct * 44.0).min(42.0) as i32;
                let r2 = (2.0 + ct * 28.0).min(28.0) as i32;
                let fade = (1.0 - ct / 1.3).max(0.0);
                canvas.stroke_ellipse_hd(tip.0 as i32, tip.1 as i32, r1 * 2, r1, lerp_rgb(rgb(30, 14, 22), self.th.bad, fade));
                canvas.stroke_ellipse_hd(tip.0 as i32, tip.1 as i32, r2 * 2, r2, lerp_rgb(rgb(40, 22, 18), COL_GOLD_HI, fade));
            }
            if ct < 0.35 {
                let core_r = (rocket_size * 0.85 * (1.0 - ct / 0.35)).max(2.0);
                canvas.fill_sphere_hd(
                    tip.0 as i32,
                    tip.1 as i32,
                    core_r,
                    COL_GOLD_HI,
                    rgb(255, 255, 250),
                    COL_RUBY_HI,
                    None,
                );
            }
        } else {
            let bob = if self.phase == Phase::Betting && self.started {
                (self.time_all * 4.0).sin() * 1.4
            } else {
                0.0
            };
            let thrust = if self.phase == Phase::Betting && self.started {
                0.45
            } else {
                (0.85 + (disp_m as f32 - 1.0) * 0.14).clamp(0.85, 1.5)
            };
            canvas.radial_glow_hd(
                tip.0 as i32,
                (tip.1 + bob) as i32,
                (rocket_size * 2.8) as i32,
                (rocket_size * 1.5) as i32,
                curve_col,
                0.24,
            );
            draw_hd_rocket(
                canvas,
                tip.0,
                tip.1 + bob,
                rocket_size,
                rocket_angle,
                thrust,
                self.time_all,
            );
        }

        self.particles.render(canvas);

        // 7. HUGE BigFont LIVE MULTIPLIER CENTERED IN UPPER-CENTER SKY!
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
                format!(
                    "Ставка: {} · Авто-вывод: {}",
                    fmt_rub(self.bet),
                    if self.auto_idx == 0 {
                        "Выкл".to_string()
                    } else {
                        format!("×{:.1}", AUTO_TARGETS[self.auto_idx])
                    }
                )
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
                Phase::Flying => vec![ActionBtn::normal("Space", "Выигрыш забран", self.th.good)],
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

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "CRASH // ASCENT",
                "64-битная ракета пробивает атмосферу в космос — успей забрать до взрыва!",
                &[
                    ("×2.5", self.th.good, "Плавная кривая роста с линией Авто-вывода"),
                    ("SHA", self.th.accent2, "Честный SHA-256 хэш каждого полёта"),
                    ("БУМ", self.th.bad, "Не успел нажать Space — ударная волна и краш"),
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
                    "• Выбери ставку [←/→] и жми [Space] — ракета взлетает из тропосферы в космос.",
                    "• Множитель растёт по экспоненте. Жми [Space] в любой момент — ЗАБРАТЬ!",
                    "• Если ракета взорвалась раньше вывода — текущая ставка сгорает.",
                    "• [↑/↓] задаёт линию Авто-вывода прямо на графике (×1.5 .. ×10).",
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
