//! Plinko Pyramid — Zoomed-out 32/64-bit HD pyramid of Phong metallic pegs (`fill_sphere_hd`)
//! flashing with `radial_glow_hd` on impact, gleaming 3D gold & cyan balls with smooth `aa_line_hd`
//! motion trails, smooth gradient multiplier buckets, Risk selector (Низкий/Средний/Высокий),
//! and rapid multi-ball drops ([Space] / [X] ×5 / [Z] ×10).

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_sphere};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, GlyphInstance, HudAlign, HudBox, HudText};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, emit_bottom_dock, emit_hud_banner, emit_hud_modal,
    emit_world_line, fmt_money, fmt_rub, handle_zoom_key, push_world_hit, step_bet, step_zoom,
    StageRect, BET_STEPS, COL_CYAN_HI, COL_CYAN_MID, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_MID,
    COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, START_BANK,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;

const PEG_ROWS: usize = 10;
const BUCKETS: usize = PEG_ROWS + 1; // 11

const RISK_NAMES: &[&str] = &["Низкий", "Средний", "Высокий"];
const RISK_NAMES_EN: &[&str] = &["Low", "Medium", "High"];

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
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl PlinkoPyramid {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            th: THEMES[theme_index_by_key("slate")],
            lang: Lang::Ru,
            cam_zoom: 1.0,
            cam_target_zoom: 1.0,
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
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        }
    }

    fn uv_to_world(u: f32, v: f32) -> Vec3 {
        let x = u * 0.86;
        let z = -3.7 + (v / PEG_ROWS as f32) * 7.2;
        Vec3::new(x, 0.24, z)
    }

    fn risk_name(&self) -> &'static str {
        match self.lang {
            Lang::Ru => RISK_NAMES[self.risk_idx],
            Lang::En => RISK_NAMES_EN[self.risk_idx],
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                self.on_key(Key::Alt, sfx);
            }
            HitAction::Custom(3) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                self.on_key(Key::Action, sfx);
            }
            HitAction::Custom(4) => self.on_key(Key::Left, sfx),
            HitAction::Custom(5) => self.on_key(Key::Right, sfx),
            HitAction::Custom(6) => self.on_key(Key::Up, sfx),
            HitAction::Custom(id) if (10..13).contains(&id) => {
                self.risk_idx = (id - 10) as usize;
                sfx.play(SfxKind::Select);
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
        step_zoom(&mut self.cam_zoom, self.cam_target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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
                    let p3 = Self::uv_to_world(b.col as f32 - b.row as f32 * 0.5, b.row as f32);
                    self.particles3d.spawn_sparks(&mut self.rng, p3.add(Vec3::new(0.0, 0.25, 0.0)), 4, spark_c);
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
            let b3 = Self::uv_to_world(u, PEG_ROWS as f32 + 0.35);
            if mult >= 2.0 {
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, hx * 0.5, hy, 28, 44.0, COL_GOLD_HI, bcol, 22.0);
                self.particles3d.spawn_sparks(&mut self.rng, b3.add(Vec3::new(0.0, 0.3, 0.0)), 22, COL_GOLD_HI);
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
                self.particles3d.spawn_sparks(&mut self.rng, b3.add(Vec3::new(0.0, 0.2, 0.0)), 7, bcol);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let lang = self.lang;
        let broke = self.balls.is_empty() && self.bank < BET_STEPS[0];

        // 1. 3D Tilted Illuminated Pegboard Table
        Table3D::setup(
            scene,
            self.th,
            rgb(18, 28, 52),
            rgb(56, 76, 118),
            rgb(142, 204, 255),
            8,
            7,
        );
        scene.camera.pitch = 0.94;
        scene.camera.yaw = 0.0;
        scene.camera.target = Vec3::new(0.0, 0.1, 0.25);
        scene.camera.unit_px = 50.0;
        scene.camera.zoom = self.cam_zoom;
        scene.camera.target_zoom = self.cam_target_zoom;

        // Dynamic lights from flashing pegs, active balls, and lit pockets
        let mut dyn_lights = 0usize;
        for r in 0..PEG_ROWS {
            for c in 0..=r {
                let fl = self.peg_flash[r][c];
                if fl > 0.18 && dyn_lights < 6 {
                    dyn_lights += 1;
                    let p = Self::uv_to_world(c as f32 - r as f32 * 0.5, r as f32);
                    scene.add_light(PointLight {
                        pos: p.add(Vec3::new(0.0, 0.45, 0.0)),
                        color: COL_GOLD_HI,
                        radius: 2.2,
                        intensity: 1.5 * fl,
                    });
                }
            }
        }
        for b in self.balls.iter().take(6) {
            let bp = Self::uv_to_world(b.u, b.v);
            let bc = if b.is_cyan { COL_CYAN_HI } else { COL_GOLD_HI };
            scene.add_light(PointLight {
                pos: bp.add(Vec3::new(0.0, 0.45, 0.0)),
                color: bc,
                radius: 2.4,
                intensity: 1.15,
            });
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(bp.x, 0.0, bp.z),
                radius: 0.34,
                height: 0.65,
            });
        }

        // 2. Apex Metallic Launcher Funnel + Pyramid Guide Rails
        let apex = Self::uv_to_world(0.0, -0.78);
        let funnel_mesh = mesh_box(1.18, 0.42, 0.56, 2, rgb(174, 192, 224), MaterialRamp::Metal, 0.28);
        scene.emit_mesh(&funnel_mesh, apex.add(Vec3::new(0.0, 0.18, 0.0)), 0.0, 1.0, 0.72, None);
        scene.emit_world_glow(apex, 1.35, COL_GOLD_HI, 0.28);
        push_world_hit(
            scene,
            apex,
            1.4,
            0.85,
            HitAction::Custom(1),
            tr(lang, "Бросить шар", "Drop Ball"),
        );

        let tl = Self::uv_to_world(-0.95, -0.15);
        let bl = Self::uv_to_world(-(PEG_ROWS as f32) * 0.5 - 0.75, PEG_ROWS as f32);
        let tr_p = Self::uv_to_world(0.95, -0.15);
        let br = Self::uv_to_world((PEG_ROWS as f32) * 0.5 + 0.75, PEG_ROWS as f32);
        emit_world_line(scene, tl, bl, 16, rgb(92, 128, 178), b'/', 0.64);
        emit_world_line(scene, tr_p, br, 16, rgb(92, 128, 178), b'\\', 0.64);

        // 3. Illuminated 3D Pyramid of `mesh_sphere` Pegs Flashing on Bounce!
        let idle_peg = mesh_sphere(0.15, 16, rgb(164, 184, 218), MaterialRamp::Metal, 0.20);
        let hot_peg = mesh_sphere(0.19, 16, COL_GOLD_HI, MaterialRamp::Emissive, 0.95);
        for r in 0..PEG_ROWS {
            for c in 0..=r {
                let u = c as f32 - r as f32 * 0.5;
                let p = Self::uv_to_world(u, r as f32);
                let fl = self.peg_flash[r][c];
                if fl > 0.08 {
                    scene.emit_mesh(&hot_peg, p, 0.0, 1.0 + fl * 0.18, 0.72, None);
                    scene.emit_world_glow(p, 0.75 + fl * 0.6, COL_GOLD_HI, fl * 0.45);
                } else {
                    scene.emit_mesh(&idle_peg, p, 0.0, 1.0, 0.66, None);
                }
            }
        }

        // 4. Glowing 3D Multiplier Pockets at Bottom of Board!
        let mults = RISK_MULTS[self.risk_idx];
        for i in 0..BUCKETS {
            let u = i as f32 - PEG_ROWS as f32 * 0.5;
            let bounce = self.bucket_bounce[i] * 0.24;
            let glow = self.bucket_glow[i];
            let (c_top, _) = self.bucket_colors(i);
            let pcol = lerp_rgb(c_top, rgb(255, 252, 230), glow * 0.55);
            let p = Self::uv_to_world(u, PEG_ROWS as f32 + 0.52).add(Vec3::new(0.0, -bounce * 0.4, bounce));
            let pocket = mesh_box(0.70, 0.34, 0.56, 2, pcol, MaterialRamp::Emissive, 0.48 + glow * 0.50);
            scene.emit_mesh(&pocket, p, 0.0, 1.0, 0.66, None);
            if glow > 0.06 {
                scene.emit_world_glow(p, 1.15, c_top, glow * 0.50);
            }
            // Project crisp multiplier label right over each 3D pocket!
            let (sx, sy, _) = scene.camera.project(p.add(Vec3::new(0.0, 0.24, 0.22)), scene.view_w, scene.view_h);
            let nx = (sx / scene.view_w.max(1.0)).clamp(0.02, 0.98);
            let ny = (sy / scene.view_h.max(1.0)).clamp(0.14, 0.88);
            let lbl = if mults[i] >= 10.0 {
                format!("{:.0}×", mults[i])
            } else {
                format!("{:.1}", mults[i])
            };
            scene.hud_text(HudText {
                x: nx,
                y: ny,
                text: lbl,
                color: pcol,
                size: 11.0,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // 5. Falling Glowing 3D `mesh_sphere` Balls + Motion Trails!
        let gold_ball = mesh_sphere(0.22, 18, COL_GOLD_HI, MaterialRamp::Emissive, 0.92);
        let cyan_ball = mesh_sphere(0.22, 18, COL_CYAN_HI, MaterialRamp::Emissive, 0.92);
        let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
        for (bi, b) in self.balls.iter().enumerate() {
            let bc = if b.is_cyan { COL_CYAN_HI } else { COL_GOLD_HI };
            let bp = Self::uv_to_world(b.u, b.v).add(Vec3::new(0.0, 0.18, 0.0));
            for (ti, &(tu, tv)) in b.trail.iter().enumerate().step_by(2) {
                let tp = Self::uv_to_world(tu, tv).add(Vec3::new(0.0, 0.14, 0.0));
                let (sx, sy, d) = scene.camera.project(tp, scene.view_w, scene.view_h);
                let alpha = (((ti + 1) as f32 / b.trail.len().max(1) as f32) * 190.0) as u8;
                scene.emit_glyph(GlyphInstance {
                    sx,
                    sy,
                    depth: d + 0.03,
                    scale: (unit * 0.24).clamp(5.0, 16.0),
                    rotation: 0.0,
                    ch: b':',
                    color: bc,
                    alpha,
                });
            }
            scene.emit_world_glow(bp, 0.88, bc, 0.34);
            if bi < 14 {
                scene.emit_mesh(if b.is_cyan { &cyan_ball } else { &gold_ball }, bp, self.t * 4.0, 1.0, 0.72, None);
            } else {
                let (sx, sy, d) = scene.camera.project(bp, scene.view_w, scene.view_h);
                scene.emit_glyph(GlyphInstance {
                    sx,
                    sy,
                    depth: d + 0.08,
                    scale: (unit * 0.42).clamp(8.0, 24.0),
                    rotation: 0.0,
                    ch: b'O',
                    color: bc,
                    alpha: 255,
                });
            }
        }

        self.particles3d.render(scene);

        // 6. Crisp Bilingual HUD
        CardHud::top_bar(
            scene,
            self.th,
            "PLINKO DROP // 3D PYRAMID",
            format!(
                "{}: {}  │  {}: {}  │  {}: {}  │  {}: {}",
                tr(lang, "Банк", "Bank"),
                fmt_money(lang, self.bank),
                tr(lang, "Ставка", "Bet"),
                fmt_money(lang, self.bet),
                tr(lang, "Риск", "Risk"),
                self.risk_name(),
                tr(lang, "Шаров", "Balls"),
                self.balls.len(),
            ),
            format!("{}: {}", tr(lang, "Рекорд", "Best"), fmt_money(lang, self.best)),
        );

        let (b_txt, b_col) = if !self.started {
            (
                tr(
                    lang,
                    "ЗАПУСКАЙ 3D-ШАРЫ В НЕОНОВУЮ ПИРАМИДУ — КРАЙНИЕ ЛУНКИ ПЛАТЯТ ×16!",
                    "DROP GLOWING 3D ORBS DOWN THE PIN PYRAMID — EDGE POCKETS PAY ×16!",
                ),
                self.th.gold,
            )
        } else if broke {
            (
                tr(
                    lang,
                    "БАНК ПУСТ — НАЖМИ ПОПОЛНИТЬ [R] ДЛЯ НОВЫХ 1 000 ₽!",
                    "BANKROLL EMPTY — CLICK REFILL [R] FOR FREE $1,000!",
                ),
                self.th.warn,
            )
        } else {
            (
                tr(
                    lang,
                    "КЛИКАЙ БРОСОК [SPACE] · ЗАЛП ×5 [X] · МЕГА ×10 [Z] · РИСК [1-3]",
                    "CLICK DROP [SPACE] · VOLLEY ×5 [X] · MEGA ×10 [Z] · RISK [1-3]",
                ),
                self.th.accent2,
            )
        };
        emit_hud_banner(scene, self.th, lang, b_txt, b_col);

        // Recent landed multiplier pills on upper-left
        let mut hx = 0.018f32;
        for &m in self.recent_mults.iter().take(6) {
            let hc = if m >= 5.0 {
                COL_RUBY_HI
            } else if m >= 2.0 {
                COL_GOLD_HI
            } else if m >= 1.0 {
                self.th.good
            } else {
                self.th.muted
            };
            scene.hud_box(HudBox {
                x: hx,
                y: 0.146,
                w: 0.048,
                h: 0.036,
                bg: scale_rgb(hc, 0.24),
                border: Some(hc),
                alpha: 0.88,
                radius: 4.0,
            });
            scene.hud_text(HudText {
                x: hx + 0.024,
                y: 0.164,
                text: format!("×{:.1}", m),
                color: hc,
                size: 11.0,
                bold: true,
                align: HudAlign::Center,
            });
            hx += 0.052;
        }

        // Clickable Risk Mode Selector Pills on upper-right
        for r_i in 0..RISK_NAMES.len() {
            let lbl = match lang {
                Lang::Ru => RISK_NAMES[r_i],
                Lang::En => RISK_NAMES_EN[r_i],
            };
            scene.hud_button(
                0.70 + r_i as f32 * 0.095,
                0.146,
                0.089,
                0.042,
                lbl,
                HitAction::Custom(10 + r_i as u32),
                if r_i == 2 { COL_RUBY_HI } else if r_i == 1 { COL_GOLD_HI } else { self.th.good },
                self.risk_idx == r_i,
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
            vec![
                (tr(lang, "БРОСИТЬ [Space]", "DROP BALL [Space]").to_string(), HitAction::Custom(1), self.th.gold, true),
                (tr(lang, "Залп ×5 [X]", "Volley ×5 [X]").to_string(), HitAction::Custom(2), self.th.accent2, false),
                (tr(lang, "Мега ×10 [Z]", "Mega ×10 [Z]").to_string(), HitAction::Custom(3), COL_EMERALD_MID, false),
                (tr(lang, "Ставка -", "Bet -").to_string(), HitAction::Custom(4), self.th.accent, false),
                (tr(lang, "Ставка +", "Bet +").to_string(), HitAction::Custom(5), self.th.accent, false),
            ]
        };
        emit_bottom_dock(scene, &dock);

        if !self.started {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                "PLINKO DROP 3D",
                tr(
                    lang,
                    "Наклонная 3D-пирамида светящихся пинов — крайние лунки дают ×16!",
                    "3D tilted illuminated pin pyramid — hit outer jackpot pockets up to ×16!",
                ),
                &[
                    tr(lang, "• [Space] / клик — бросить 3D-шар, [X] залп ×5, [Z] мега ×10", "• [Space] / click — drop 3D ball, [X] volley ×5, [Z] mega ×10"),
                    tr(lang, "• [1-3 / ↑↓] — уровень риска: Низкий / Средний / Высокий", "• [1-3 / ↑↓] — switch Risk: Low / Medium / High"),
                    tr(lang, "• [←/→] — ставка на шар, [+/-] — зум 3D камеры", "• [←/→] — stake per ball, [+/-] — 3D camera zoom"),
                ],
                tr(lang, "БРОСИТЬ ШАР [Space]", "DROP FIRST BALL [Space]"),
                HitAction::Key(Key::Space),
                COL_GOLD_HI,
            );
        } else if broke {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ШАРЫ ЗАКОНЧИЛИСЬ", "OUT OF BALLS"),
                tr(lang, "На счёте не осталось фишек.", "No balance left for drops."),
                &[tr(lang, "• Бесплатное пополнение на 1 000 ₽!", "• Free $1,000 bankroll refill!")],
                tr(lang, "ПОПОЛНИТЬ [R]", "REFILL [R]"),
                HitAction::Key(Key::Restart),
                self.th.gold,
            );
        } else if self.show_help {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПРАВИЛА: PLINKO DROP", "RULES: PLINKO DROP"),
                tr(lang, "10 рядов пинов · 11 корзин · Залпы до ×10", "10 Pin Rows · 11 Pockets · Multi-Ball Volleys"),
                &[
                    tr(lang, "• [Space] — шар, [X] — залп ×5, [Z] — мега-залп ×10.", "• [Space] — ball, [X] — 5x volley, [Z] — 10x mega burst."),
                    tr(lang, "• [←/→] — ставка, [1-3 / ↑↓] — риск (до ×16).", "• [←/→] — bet, [1-3 / ↑↓] — risk tier (up to ×16)."),
                    tr(lang, "• [+/-] — приближение/отдаление камеры.", "• [+/-] — camera zoom in/out."),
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

pub fn create_plinko(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(PlinkoPyramid::new(w, h))
}
