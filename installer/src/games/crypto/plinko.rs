//! Plinko Pyramid — Giant full-screen triangular peg pyramid scaling on BOTH X and Y,
//! multi-ball physics with golden comet trails, flashing pegs, bouncing multiplier buckets,
//! and Low / Med / High risk modes.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, step_bet, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_MID, COL_SILVER_HI, START_BANK,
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
    row: usize,
    col: usize,
    next_col: usize,
    seg_t: f32,
    seg_dur: f32,
    // Normalized pyramid coords (u in [-5.5, 5.5], v in [-0.6, 10.2])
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
            risk_idx: 2, // Высокий (×16) default!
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

    fn bucket_color(&self, idx: usize) -> Rgb {
        let dist = ((idx as i32) - (BUCKETS as i32 / 2)).abs();
        match dist {
            5 => COL_RUBY_MID,
            4 => rgb(236, 134, 68),
            3 => COL_GOLD_MID,
            2 => self.th.accent2,
            1 => COL_EMERALD_MID,
            _ => lerp_rgb(self.th.panel, self.th.muted, 0.35),
        }
    }

    fn pyramid_map(st: &StageRect, u: f32, v: f32) -> (i32, i32) {
        let top_y = st.py0 + 6;
        let bucket_h = if st.ph >= 72 { 10 } else { 6 };
        let pyr_h = (st.ph - bucket_h - 10).max(12) as f32;
        let max_w = (st.pw - 12).max(22) as f32;
        // Scale horizontally generously to fill 75-82% of width while staying pyramid-shaped
        let spread_x = (max_w / 11.4).min(pyr_h / 6.2).max(2.2);
        let cx = st.cx_px() as f32;
        let px = (cx + u * spread_x).round() as i32;
        let py = (top_y as f32 + (v / PEG_ROWS as f32) * pyr_h).round() as i32;
        (px, py)
    }

    fn spawn_ball(&mut self, sfx: &mut Sfx) -> bool {
        if self.balls.len() >= 36 || self.bank < BET_STEPS[0] {
            return false;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;
        let go_right = (self.rng.next_u64() & 1) as usize;
        self.balls.push(Ball {
            bet: self.bet,
            risk: self.risk_idx,
            row: 0,
            col: 0,
            next_col: go_right,
            seg_t: 0.0,
            seg_dur: self.rng.range_f32(0.145, 0.175),
            u: 0.0,
            v: -0.55,
            trail: Vec::with_capacity(8),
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
                self.volley_rem = (self.volley_rem + 5).min(15);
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
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        // Decay peg flashes & bucket springs
        for row in &mut self.peg_flash {
            for f in row.iter_mut() {
                if *f > 0.0 {
                    *f = (*f - dt * 3.8).max(0.0);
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

        // Handle rapid volley queue
        if self.started && self.volley_rem > 0 {
            self.volley_cd -= dt;
            if self.volley_cd <= 0.0 {
                if self.spawn_ball(sfx) {
                    self.volley_rem -= 1;
                    self.volley_cd = 0.085;
                } else {
                    self.volley_rem = 0;
                }
            }
        }

        // Update active balls
        let st = StageRect::compute(self.w, self.h, 2);
        let mut landed: Vec<(usize, i64, usize)> = Vec::new();

        for b in &mut self.balls {
            b.seg_t += dt;
            let p = (b.seg_t / b.seg_dur).clamp(0.0, 1.0);
            let u0 = b.col as f32 - b.row as f32 * 0.5;
            let u1 = b.next_col as f32 - (b.row + 1) as f32 * 0.5;
            let v0 = b.row as f32;
            let v1 = (b.row + 1) as f32;

            // Smooth horizontal glide + parabolic gravity bounce hop
            let smooth_u = u0 + (u1 - u0) * (1.0 - (1.0 - p) * (1.0 - p));
            let bounce_hop = -(p * std::f32::consts::PI).sin() * 0.28;
            let grav_v = v0 + (v1 - v0) * (p * p * 0.65 + p * 0.35) + bounce_hop;

            b.u = smooth_u;
            b.v = grav_v;
            b.trail.push((b.u, b.v));
            if b.trail.len() > 7 {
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
                    let (px, py) = Self::pyramid_map(&st, b.col as f32 - b.row as f32 * 0.5, b.row as f32);
                    self.particles.burst(&mut self.rng, px as f32, py as f32, 3, 18.0, COL_GOLD_HI, COL_CYAN_HI, 16.0);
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
            let (bx, by) = Self::pyramid_map(&st, u, PEG_ROWS as f32 + 0.3);
            let bcol = self.bucket_color(bkt);
            if mult >= 2.0 {
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, bx as f32, by as f32, 26, 44.0, COL_GOLD_HI, bcol, 22.0);
                self.popups.push(
                    bx as f32,
                    ((by / 2) - 1).max(3) as f32,
                    format!("×{:.1} +{}", mult, fmt_rub(payout)),
                    self.th.bg,
                    bcol,
                );
            } else {
                sfx.play(SfxKind::Coin);
                self.particles.burst(&mut self.rng, bx as f32, by as f32, 8, 22.0, bcol, COL_GOLD_MID, 20.0);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.balls.is_empty() && self.bank < BET_STEPS[0];

        draw_top_stats(
            canvas,
            &self.th,
            "PLINKO PYRAMID",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Риск:", RISK_NAMES[self.risk_idx].to_string(), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("БРОСАЙ СЕРИИ ШАРОВ В ПИРАМИДУ — КРАЙНИЕ КОРЗИНЫ ДАЮТ ×16!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if !self.balls.is_empty() {
            ("ШАРЫ В ПОЛЁТЕ! ЖМИ [SPACE] ДЛЯ НОВОГО ШАРА ИЛИ [X] ДЛЯ ЗАЛПА ×5!", self.th.accent2)
        } else {
            ("ЖМИ [SPACE] ЧТОБЫ БРОСИТЬ ШАР · [↑/↓] РИСК · [←/→] СТАВКА", self.th.accent)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);

        // Clean calm arena frame
        let arena_bg = lerp_rgb(self.th.bg, rgb(14, 20, 34), 0.75);
        canvas.fill_rect_px(st.px0, st.py0, st.pw, st.ph, arena_bg);
        canvas.stroke_rect_px(st.px0, st.py0, st.pw, st.ph, self.th.border);

        // Recent multiplier pills in top-left & active ball counter top-right
        let top_r = st.y0 + 1;
        let mut hx = st.x0 + 2;
        for &m in self.recent_mults.iter().take(7) {
            let s = format!("×{:.1}", m);
            if hx + s.chars().count() + 4 >= st.x0 + st.w / 2 - 6 {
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
        let info_r = format!("Шаров: {} · Риск: {}", self.balls.len(), RISK_NAMES[self.risk_idx]);
        canvas.put_text(
            (st.x0 + st.w).saturating_sub(info_r.chars().count() + 2),
            top_r,
            &info_r,
            self.th.accent2,
            None,
            true,
        );

        // Top launcher funnel at apex
        let (apex_x, apex_y) = Self::pyramid_map(&st, 0.0, -0.65);
        canvas.fill_rect_px(apex_x - 4, apex_y - 2, 9, 2, self.th.border);
        canvas.fill_rect_px(apex_x - 2, apex_y, 5, 2, self.th.gold);

        // Draw diagonal subtle pyramid guide rails
        let (tl_x, tl_y) = Self::pyramid_map(&st, -0.9, 0.0);
        let (bl_x, bl_y) = Self::pyramid_map(&st, -(PEG_ROWS as f32) * 0.5 - 0.7, PEG_ROWS as f32);
        let (tr_x, tr_y) = Self::pyramid_map(&st, 0.9, 0.0);
        let (br_x, br_y) = Self::pyramid_map(&st, (PEG_ROWS as f32) * 0.5 + 0.7, PEG_ROWS as f32);
        let rail_c = scale_rgb(self.th.border, 0.55);
        canvas.line_px(tl_x, tl_y, bl_x, bl_y, rail_c);
        canvas.line_px(tr_x, tr_y, br_x, br_y, rail_c);

        // Draw GIANT triangular peg pyramid!
        let peg_r = if st.ph >= 78 && st.pw >= 140 { 2 } else { 1 };
        for r in 0..PEG_ROWS {
            for c in 0..=r {
                let u = c as f32 - r as f32 * 0.5;
                let (px, py) = Self::pyramid_map(&st, u, r as f32);
                let fl = self.peg_flash[r][c];
                let col = lerp_rgb(COL_SILVER_HI, COL_GOLD_HI, fl);
                if fl > 0.25 {
                    canvas.fill_circle_px(px, py, peg_r + 1, lerp_rgb(arena_bg, COL_GOLD_HI, fl * 0.55));
                }
                canvas.fill_circle_px(px, py, peg_r, col);
            }
        }

        // Draw 11 glowing bouncing multiplier buckets along the bottom!
        let (b0_x, base_by) = Self::pyramid_map(&st, -(PEG_ROWS as f32) * 0.5, PEG_ROWS as f32);
        let (b1_x, _) = Self::pyramid_map(&st, -(PEG_ROWS as f32) * 0.5 + 1.0, PEG_ROWS as f32);
        let slot_step = (b1_x - b0_x).max(4);
        let bw = (slot_step - 1).max(3);
        let bh = if st.ph >= 72 { 8 } else { 5 };
        let mults = RISK_MULTS[self.risk_idx];

        for i in 0..BUCKETS {
            let u = i as f32 - PEG_ROWS as f32 * 0.5;
            let (bx, _) = Self::pyramid_map(&st, u, PEG_ROWS as f32);
            let bounce_dy = (self.bucket_bounce[i] * 3.0).round() as i32;
            let glow = self.bucket_glow[i];
            let base_c = self.bucket_color(i);
            let fill = lerp_rgb(base_c, COL_GOLD_HI, glow * 0.55);
            let by = (base_by + 2 + bounce_dy).min(st.py0 + st.ph - bh - 1);

            canvas.fill_rect_px(bx - bw / 2, by, bw, bh, fill);
            canvas.stroke_rect_px(bx - bw / 2, by, bw, bh, OUTLINE_DARK);
            // Highlight top lip
            canvas.fill_rect_px(bx - bw / 2 + 1, by + 1, (bw - 2).max(1), 1, lerp_rgb(fill, COL_SILVER_HI, 0.35));

            let lbl = if mults[i] >= 10.0 {
                format!("{:.0}×", mults[i])
            } else {
                format!("{:.1}", mults[i])
            };
            let lr = ((by + bh / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
            let lx = (bx - lbl.chars().count() as i32 / 2).max(st.x0 as i32) as usize;
            canvas.put_text_clipped(lx, lr, bw as usize, &lbl, self.th.bg, Some(fill), true);
        }

        // Draw golden multi-balls with crisp comet trails!
        let ball_r = if st.ph >= 78 && st.pw >= 140 { 3 } else if st.ph >= 44 { 2 } else { 1 };
        for b in &self.balls {
            let tlen = b.trail.len();
            for (ti, &(tu, tv)) in b.trail.iter().enumerate() {
                let (tx, ty) = Self::pyramid_map(&st, tu, tv);
                let frac = (ti + 1) as f32 / (tlen + 1) as f32;
                let tc = lerp_rgb(arena_bg, COL_GOLD_MID, frac * 0.7);
                canvas.fill_circle_px(tx, ty, (ball_r - 1).max(1), tc);
            }
            let (px, py) = Self::pyramid_map(&st, b.u, b.v);
            canvas.fill_circle_px(px, py, ball_r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(px, py, ball_r, COL_GOLD_HI);
            canvas.set_px(px - 1, py - 1, rgb(255, 254, 244));
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            vec![
                ActionBtn::primary("Space", "БРОСИТЬ ШАР", self.th.gold),
                ActionBtn::normal("X", "Залп ×5 шаров", self.th.accent2),
                ActionBtn::normal("←/→", "Ставка", self.th.accent),
                ActionBtn::normal("↑/↓", "Риск", self.th.bad),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "PLINKO PYRAMID",
                "Запускай золотые шары в 10-рядную пирамиду и лови крайние корзины!",
                &[
                    ("×16", COL_RUBY_MID, "Крайние корзины на Высоком риске"),
                    ("ЗАЛП", self.th.accent2, "Можно бросать десятки шаров подряд!"),
                    ("РИСК", self.th.gold, "Низкий / Средний / Высокий меняют таблицу"),
                ],
                &[
                    ("Space", "Бросить золотой шар"),
                    ("X", "Залп из 5 шаров подряд!"),
                    ("← / →", "Изменить ставку на шар"),
                    ("↑ / ↓", "Переключить уровень риска"),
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
                    "• Нажимай [Space] сколько угодно раз — каждый клик запускает золотой шар.",
                    "• Нажми [X] для мгновенного залпа из 5 шаров подряд!",
                    "• Шар случайно отскакивает от каждого пина влево или вправо (50/50).",
                    "• Крайние корзины платят до ×16 на Высоком риске!",
                    "• [←/→] — ставка за шар, [↑/↓] — уровень риска, [R] — новые 1 000 ₽.",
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
