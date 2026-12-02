//! Plinko Pyramid — Zoomed-out 32/64-bit HD pyramid of Phong metallic pegs (`fill_sphere_hd`)
//! flashing with `radial_glow_hd` on impact, gleaming 3D gold & cyan balls with smooth `aa_line_hd`
//! motion trails, smooth gradient multiplier buckets, Risk selector (Низкий/Средний/Высокий),
//! and rapid multi-ball drops ([Space] / [X] ×5 / [Z] ×10).

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, step_bet, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_CYAN_MID, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID,
    COL_SILVER_HI, START_BANK,
};
use crate::term::Key;

const PEG_ROWS: usize = 10;
const BUCKETS: usize = PEG_ROWS + 1; // 11

const RISK_NAMES: &[&str] = &["Низкий", "Средний", "Высокий"];

const RISK_MULTS: &[[f64; BUCKETS]] = &[
    [5.5, 2.4, 1.5, 1.1, 0.9, 0.7, 0.9, 1.1, 1.5, 2.4, 5.5],
    [10.0, 4.0, 2.0, 1.2, 0.7, 0.5, 0.7, 1.2, 2.0, 4.0, 10.0],
    [16.0, 6.0, 2.8, 1.3, 0.5, 0.3, 0.5, 1.3, 2.8, 6.0, 16.0],
];

struct Ball {
    bet: i64,
    risk: usize,
    is_cyan: bool,
    row: usize,
    col: usize,
    next_col: usize,
    seg_t: f32,
    seg_dur: f32,
    u: f32,
    v: f32,
    trail: Vec<(f32, f32)>,
}

pub struct PlinkoPyramid {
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
    risk_idx: usize,
    ball_seq: u32,

    balls: Vec<Ball>,
    volley_rem: usize,
    volley_cd: f32,
    peg_flash: [[f32; BUCKETS]; PEG_ROWS],
    bucket_bounce: [f32; BUCKETS],
    bucket_glow: [f32; BUCKETS],
    recent_mults: Vec<f64>,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl PlinkoPyramid {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            th: THEMES[theme_index_by_key("slate")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 50,
            risk_idx: 2, // Высокий (×16) default
            ball_seq: 0,
            balls: Vec::new(),
            volley_rem: 0,
            volley_cd: 0.0,
            peg_flash: [[0.0; BUCKETS]; PEG_ROWS],
            bucket_bounce: [0.0; BUCKETS],
            bucket_glow: [0.0; BUCKETS],
            recent_mults: Vec::new(),
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn bucket_colors(&self, idx: usize) -> (Rgb, Rgb) {
        let dist = ((idx as i32) - (BUCKETS as i32 / 2)).abs();
        match dist {
            5 => (COL_RUBY_HI, rgb(148, 32, 48)),
            4 => (rgb(252, 166, 86), rgb(174, 78, 36)),
            3 => (COL_GOLD_HI, rgb(168, 114, 34)),
            2 => (COL_CYAN_HI, rgb(44, 118, 164)),
            1 => (rgb(126, 232, 168), rgb(44, 134, 86)),
            _ => (rgb(98, 112, 138), rgb(46, 54, 72)),
        }
    }

    /// Maps normalized pyramid coords `(u, v)` directly into native 2×2 Quadrant HD pixel space!
    fn pyramid_map_hd(st: &StageRect, u: f32, v: f32) -> (f32, f32) {
        let top_hy = st.hy0() + 7;
        let bucket_h = if st.hdh() >= 70 { 10 } else { 6 };
        let pyr_h = (st.hdh() - bucket_h - 12).max(14) as f32;
        let max_hdw = (st.hdw() - 24).max(48) as f32;
        // Zoomed-out crisp proportions (2 HD cols per 1 HD row)
        let spread_hx = (max_hdw / 11.4).min(pyr_h * 0.34).max(5.0);
        let hcx = st.hcx() as f32;
        let hx = hcx + u * spread_hx;
        let hy = top_hy as f32 + (v / PEG_ROWS as f32) * pyr_h;
        (hx, hy)
    }

    fn spawn_ball(&mut self, sfx: &mut Sfx) -> bool {
        if self.balls.len() >= 48 || self.bank < BET_STEPS[0] {
            return false;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;
        self.ball_seq = self.ball_seq.wrapping_add(1);
        let go_right = (self.rng.next_u64() & 1) as usize;
        self.balls.push(Ball {
            bet: self.bet,
            risk: self.risk_idx,
            is_cyan: self.ball_seq % 2 == 0,
            row: 0,
            col: 0,
            next_col: go_right,
            seg_t: 0.0,
            seg_dur: self.rng.range_f32(0.140, 0.172),
            u: 0.0,
            v: -0.58,
            trail: Vec::with_capacity(10),
        });
        self.peg_flash[0][0] = 1.0;
        sfx.play(SfxKind::Chip);
        true
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 50;
        self.volley_rem = 0;
        sfx.play(SfxKind::Coin);
    }
}

impl Game for PlinkoPyramid {
    fn title(&self) -> &str {
        "Plinko Pyramid"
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
                self.spawn_ball(sfx);
            }
            return;
        }

        let broke = self.balls.is_empty() && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            }
            return;
        }
        if broke {
            if matches!(key, Key::Space | Key::Enter) {
                self.refill(sfx);
            }
            return;
        }

        match key {
            Key::Space | Key::Enter => {
                self.spawn_ball(sfx);
            }
            Key::Alt => {
                // Rapid 5-ball volley!
                self.volley_rem = (self.volley_rem + 5).min(20);
                self.volley_cd = 0.0;
            }
            Key::Action => {
                // Rapid 10-ball turbo burst!
                self.volley_rem = (self.volley_rem + 10).min(25);
                self.volley_cd = 0.0;
            }
            Key::Left => {
                self.bet = step_bet(self.bet, -1, self.bank);
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.bet = step_bet(self.bet, 1, self.bank);
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                self.risk_idx = (self.risk_idx + 1) % RISK_NAMES.len();
                sfx.play(SfxKind::Select);
            }
            Key::Down => {
                self.risk_idx = (self.risk_idx + RISK_NAMES.len() - 1) % RISK_NAMES.len();
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=3).contains(&d) => {
                self.risk_idx = (d - 1) as usize;
                sfx.play(SfxKind::Select);
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        for row in &mut self.peg_flash {
            for f in row.iter_mut() {
                if *f > 0.0 {
                    *f = (*f - dt * 3.4).max(0.0);
                }
            }
        }
        for i in 0..BUCKETS {
            if self.bucket_bounce[i] > 0.0 {
                self.bucket_bounce[i] = (self.bucket_bounce[i] - dt * 5.0).max(0.0);
            }
            if self.bucket_glow[i] > 0.0 {
                self.bucket_glow[i] = (self.bucket_glow[i] - dt * 2.2).max(0.0);
            }
        }

        if self.started && self.volley_rem > 0 {
            self.volley_cd -= dt;
            if self.volley_cd <= 0.0 {
                if self.spawn_ball(sfx) {
                    self.volley_rem -= 1;
                    self.volley_cd = 0.072;
                } else {
                    self.volley_rem = 0;
                }
            }
        }

        let st = StageRect::compute(self.w, self.h, 2);
        let mut landed: Vec<(usize, i64, usize)> = Vec::new();

        for b in &mut self.balls {
            b.seg_t += dt;
            let p = (b.seg_t / b.seg_dur).clamp(0.0, 1.0);
            let u0 = b.col as f32 - b.row as f32 * 0.5;
            let u1 = b.next_col as f32 - (b.row + 1) as f32 * 0.5;
            let v0 = b.row as f32;
            let v1 = (b.row + 1) as f32;

            let smooth_u = u0 + (u1 - u0) * (1.0 - (1.0 - p) * (1.0 - p));
            let bounce_hop = -(p * std::f32::consts::PI).sin() * 0.30;
            let grav_v = v0 + (v1 - v0) * (p * p * 0.65 + p * 0.35) + bounce_hop;

            b.u = smooth_u;
            b.v = grav_v;
            b.trail.push((b.u, b.v));
            if b.trail.len() > 9 {
                b.trail.remove(0);
            }

            if b.seg_t >= b.seg_dur {
                b.seg_t -= b.seg_dur;
                b.row += 1;
                b.col = b.next_col;
                if b.row >= PEG_ROWS {
                    landed.push((b.col.min(BUCKETS - 1), b.bet, b.risk));
                } else {
                    self.peg_flash[b.row][b.col.min(BUCKETS - 1)] = 1.0;
                    let step_r = (self.rng.next_u64() & 1) as usize;
                    b.next_col = b.col + step_r;
                    let (hx, hy) = Self::pyramid_map_hd(&st, b.col as f32 - b.row as f32 * 0.5, b.row as f32);
                    let spark_c = if b.is_cyan { COL_CYAN_HI } else { COL_GOLD_HI };
                    self.particles.burst(&mut self.rng, hx * 0.5, hy, 3, 18.0, spark_c, COL_SILVER_HI, 16.0);
                }
            }
        }
        self.balls.retain(|b| b.row < PEG_ROWS);

        for (bkt, bet, risk) in landed {
            let mult = RISK_MULTS[risk][bkt];
            let payout = (bet as f64 * mult).round() as i64;
            self.bank += payout;
            if self.bank > self.best {
                self.best = self.bank;
            }
            self.bucket_bounce[bkt] = 1.0;
            self.bucket_glow[bkt] = 1.0;
            self.recent_mults.insert(0, mult);
            if self.recent_mults.len() > 10 {
                self.recent_mults.pop();
            }

            let u = bkt as f32 - PEG_ROWS as f32 * 0.5;
            let (hx, hy) = Self::pyramid_map_hd(&st, u, PEG_ROWS as f32 + 0.3);
            let (bcol, _) = self.bucket_colors(bkt);
            if mult >= 2.0 {
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, hx * 0.5, hy, 28, 44.0, COL_GOLD_HI, bcol, 22.0);
                self.popups.push(
                    hx * 0.5,
                    ((hy / 2.0) - 1.0).max(3.0),
                    format!("×{:.1} +{}", mult, fmt_rub(payout)),
                    self.th.bg,
                    bcol,
                );
            } else {
                sfx.play(SfxKind::Coin);
                self.particles.burst(&mut self.rng, hx * 0.5, hy, 8, 22.0, bcol, COL_GOLD_MID, 20.0);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.balls.is_empty() && self.bank < BET_STEPS[0];

        draw_top_stats(
            canvas,
            &self.th,
            "PLINKO PYRAMID · 3D PHONG HD",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Риск:", RISK_NAMES[self.risk_idx].to_string(), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("БРОСАЙ 3D-ШАРЫ В ПИРАМИДУ МЕТАЛЛИЧЕСКИХ ПИНОВ — КРАЙНИЕ ДАЮТ ×16!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if !self.balls.is_empty() {
            ("ШАРЫ В ПОЛЁТЕ! [SPACE] ШАР · [X] ЗАЛП ×5 · [Z] МЕГА-ЗАЛП ×10!", self.th.accent2)
        } else {
            ("ЖМИ [SPACE] ШАР · [X] ЗАЛП ×5 · [↑/↓ / 1-3] РИСК · [←/→] СТАВКА", self.th.accent)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);

        // Sleek deep studio gradient arena with soft central overhead spotlight
        canvas.fill_rect_grad_v_hd(
            st.hx0(),
            st.hy0(),
            st.hdw(),
            st.hdh(),
            rgb(11, 16, 28),
            rgb(16, 22, 38),
        );
        canvas.radial_glow_hd(
            st.hcx(),
            st.hy0() + st.hdh() / 3,
            st.hdw() / 3,
            st.hdh() / 2,
            rgb(44, 72, 118),
            0.22,
        );
        canvas.stroke_rect_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), self.th.border);

        // Recent multiplier pills top-left & risk selector pills top-right
        let top_r = st.y0 + 1;
        let mut hx = st.x0 + 2;
        for &m in self.recent_mults.iter().take(7) {
            let s = format!("×{:.1}", m);
            if hx + s.chars().count() + 4 >= st.x0 + st.w / 2 - 4 {
                break;
            }
            let bg = if m >= 5.0 {
                COL_RUBY_MID
            } else if m >= 2.0 {
                COL_GOLD_MID
            } else if m >= 1.0 {
                self.th.good
            } else {
                self.th.panel
            };
            let fg = if m >= 1.0 { self.th.bg } else { self.th.muted };
            let used = canvas.put_pill(hx, top_r, &s, fg, bg, true);
            hx += used + 1;
        }
        let risk_str = format!(
            "Шаров: {} │ [1]Низк [2]Сред [3]Высок · {}",
            self.balls.len(),
            RISK_NAMES[self.risk_idx]
        );
        canvas.put_text(
            (st.x0 + st.w).saturating_sub(risk_str.chars().count() + 2),
            top_r,
            &risk_str,
            self.th.accent2,
            None,
            true,
        );

        // 1. SLEEK METALLIC APEX LAUNCHER FUNNEL + ANTI-ALIASED PYRAMID GUIDE RAILS
        let (apex_hx, apex_hy) = Self::pyramid_map_hd(&st, 0.0, -0.72);
        let funnel = [
            (apex_hx - 12.0, apex_hy - 3.0),
            (apex_hx + 12.0, apex_hy - 3.0),
            (apex_hx + 6.0, apex_hy + 2.0),
            (apex_hx - 6.0, apex_hy + 2.0),
        ];
        canvas.fill_poly_grad_hd(&funnel, rgb(146, 162, 188), rgb(52, 62, 82), Some(HD_OUTLINE));
        canvas.radial_glow_hd(apex_hx as i32, (apex_hy + 2.0) as i32, 14, 5, COL_GOLD_HI, 0.28);

        let (tl_x, tl_y) = Self::pyramid_map_hd(&st, -0.85, -0.1);
        let (bl_x, bl_y) = Self::pyramid_map_hd(&st, -(PEG_ROWS as f32) * 0.5 - 0.72, PEG_ROWS as f32);
        let (tr_x, tr_y) = Self::pyramid_map_hd(&st, 0.85, -0.1);
        let (br_x, br_y) = Self::pyramid_map_hd(&st, (PEG_ROWS as f32) * 0.5 + 0.72, PEG_ROWS as f32);
        canvas.aa_line_hd(tl_x, tl_y, bl_x, bl_y, rgb(76, 98, 134), 0.72);
        canvas.aa_line_hd(tr_x, tr_y, br_x, br_y, rgb(76, 98, 134), 0.72);

        // 2. ZOOMED-OUT PYRAMID OF 3D PHONG METALLIC PEGS (`fill_sphere_hd`) + `radial_glow_hd` ON HIT!
        let peg_r = (st.hdh() as f32 * 0.022).clamp(1.2, 2.3);
        for r in 0..PEG_ROWS {
            for c in 0..=r {
                let u = c as f32 - r as f32 * 0.5;
                let (px, py) = Self::pyramid_map_hd(&st, u, r as f32);
                let fl = self.peg_flash[r][c];
                if fl > 0.04 {
                    canvas.radial_glow_hd(
                        px as i32,
                        py as i32,
                        ((peg_r * 5.2 + fl * 5.0) as i32).max(6),
                        ((peg_r * 2.6 + fl * 2.5) as i32).max(3),
                        COL_GOLD_HI,
                        fl * 0.72,
                    );
                    let ring_r = ((peg_r + (1.0 - fl) * 4.5) as i32).max(2);
                    canvas.stroke_ellipse_hd(
                        px as i32,
                        py as i32,
                        ring_r * 2,
                        ring_r,
                        lerp_rgb(rgb(28, 38, 58), COL_CYAN_HI, fl),
                    );
                }
                let base_c = lerp_rgb(rgb(156, 174, 202), COL_GOLD_HI, fl);
                let rim_c = lerp_rgb(rgb(64, 92, 138), COL_CYAN_HI, fl);
                canvas.fill_sphere_hd(
                    px as i32,
                    py as i32,
                    peg_r,
                    base_c,
                    rgb(255, 255, 255),
                    rim_c,
                    Some(HD_OUTLINE),
                );
            }
        }

        // 3. SMOOTH GRADIENT MULTIPLIER BUCKETS ALONG THE BOTTOM!
        let (b0_hx, base_bhy) = Self::pyramid_map_hd(&st, -(PEG_ROWS as f32) * 0.5, PEG_ROWS as f32);
        let (b1_hx, _) = Self::pyramid_map_hd(&st, -(PEG_ROWS as f32) * 0.5 + 1.0, PEG_ROWS as f32);
        let slot_step = (b1_hx - b0_hx).round().max(8.0) as i32;
        let bw = (slot_step - 2).max(6);
        let bh = if st.hdh() >= 70 { 8 } else { 5 };
        let mults = RISK_MULTS[self.risk_idx];

        for i in 0..BUCKETS {
            let u = i as f32 - PEG_ROWS as f32 * 0.5;
            let (bx_f, _) = Self::pyramid_map_hd(&st, u, PEG_ROWS as f32);
            let bx = bx_f.round() as i32;
            let bounce_dy = (self.bucket_bounce[i] * 3.0).round() as i32;
            let glow = self.bucket_glow[i];
            let (c_top, c_bot) = self.bucket_colors(i);
            let fill_top = lerp_rgb(c_top, rgb(255, 252, 224), glow * 0.60);
            let fill_bot = lerp_rgb(c_bot, COL_GOLD_HI, glow * 0.45);
            let by = (base_bhy as i32 + 2 + bounce_dy).min(st.hy0() + st.hdh() - bh - 2);

            if glow > 0.05 {
                canvas.radial_glow_hd(bx, by + bh / 2, bw, bh * 2, c_top, glow * 0.55);
            }
            canvas.fill_rect_grad_v_hd(bx - bw / 2, by, bw, bh, fill_top, fill_bot);
            // Glossy top lip highlight
            canvas.fill_rect_hd(bx - bw / 2 + 1, by + 1, (bw - 2).max(1), 1, lerp_rgb(fill_top, rgb(255, 255, 255), 0.45));
            canvas.stroke_rect_hd(bx - bw / 2, by, bw, bh, HD_OUTLINE);

            let lbl = if mults[i] >= 10.0 {
                format!("{:.0}×", mults[i])
            } else {
                format!("{:.1}", mults[i])
            };
            let lr = ((by + bh / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let bx_cell = bx / 2;
            let lx = (bx_cell - lbl.chars().count() as i32 / 2).max(st.x0 as i32) as usize;
            canvas.put_text_clipped(lx, lr, (bw / 2).max(3) as usize, &lbl, self.th.bg, Some(fill_top), true);
        }

        // 4. GLEAMING 3D GOLD / CYAN BALLS WITH ANTI-ALIASED MOTION TRAILS!
        let ball_r = (st.hdh() as f32 * 0.028).clamp(1.6, 3.0);
        for b in &self.balls {
            let (base_c, rim_c, trail_c) = if b.is_cyan {
                (COL_CYAN_HI, rgb(42, 134, 212), COL_CYAN_MID)
            } else {
                (COL_GOLD_HI, rgb(212, 124, 34), COL_GOLD_MID)
            };

            let tlen = b.trail.len();
            for ti in 1..tlen {
                let (x0, y0) = Self::pyramid_map_hd(&st, b.trail[ti - 1].0, b.trail[ti - 1].1);
                let (x1, y1) = Self::pyramid_map_hd(&st, b.trail[ti].0, b.trail[ti].1);
                let alpha = (ti as f32 / tlen as f32) * 0.78;
                canvas.aa_line_hd(x0, y0, x1, y1, trail_c, alpha);
                canvas.aa_line_hd(x0, y0 + 0.6, x1, y1 + 0.6, base_c, alpha * 0.55);
            }

            let (px, py) = Self::pyramid_map_hd(&st, b.u, b.v);
            canvas.radial_glow_hd(
                px as i32,
                py as i32,
                (ball_r * 4.0) as i32,
                (ball_r * 2.2) as i32,
                base_c,
                0.35,
            );
            canvas.fill_sphere_hd(
                px as i32,
                py as i32,
                ball_r,
                base_c,
                rgb(255, 255, 255),
                rim_c,
                Some(HD_OUTLINE),
            );
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            vec![
                ActionBtn::primary("Space", "БРОСИТЬ ШАР", self.th.gold),
                ActionBtn::normal("X", "Залп ×5", self.th.accent2),
                ActionBtn::normal("Z", "Мега ×10", COL_EMERALD_MID),
                ActionBtn::normal("←/→", "Ставка", self.th.accent),
                ActionBtn::normal("↑/↓ / 1-3", "Риск", self.th.bad),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "PLINKO PYRAMID",
                "3D-пирамида металлических пинов — запускай золотые и неоновые шары!",
                &[
                    ("×16", COL_RUBY_MID, "Крайние корзины на Высоком риске"),
                    ("ЗАЛП", self.th.accent2, "[X] — залп ×5 шаров, [Z] — мега-залп ×10!"),
                    ("РИСК", self.th.gold, "Низкий / Средний / Высокий меняют таблицу"),
                ],
                &[
                    ("Space", "Бросить 3D-шар"),
                    ("X / Z", "Залп из 5 или 10 шаров подряд!"),
                    ("← / →", "Изменить ставку на шар"),
                    ("↑ / ↓ / 1-3", "Переключить уровень риска"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "ШАРЫ ЗАКОНЧИЛИСЬ",
                "На счёте не осталось средств для новых бросков.",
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
                "ПРАВИЛА: PLINKO PYRAMID",
                &[
                    "• Нажимай [Space] сколько угодно раз — каждый клик запускает 3D-шар.",
                    "• [X] — залп из 5 шаров подряд, [Z] — быстрый мега-залп из 10 шаров!",
                    "• Шар случайно отскакивает от каждого пина влево или вправо (50/50).",
                    "• Крайние корзины платят до ×16 на Высоком риске!",
                    "• [←/→] — ставка, [↑/↓ / 1-3] — риск, [R] — новые 1 000 ₽.",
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

pub fn create_plinko(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(PlinkoPyramid::new(w, h))
}
