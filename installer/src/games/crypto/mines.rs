//! Mines // Depth — Huge 5×5 armored vault grid filling 78% of screen height,
//! sparkling emerald pixel-art crystals vs spiked red naval mines, live next-multiplier strip.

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
    COL_EMERALD_HI, COL_EMERALD_LO, COL_EMERALD_MID, COL_GOLD_HI, COL_RUBY_LO, COL_RUBY_MID,
    COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const MINE_PRESETS: &[usize] = &[3, 5, 8, 12];

const GEM_SPRITE: &[&str] = &[
    "....EE....",
    "...EFFE...",
    "..EFWWFE..",
    ".EFWWWWFE.",
    "EFWEEEEWFE",
    "EEEMMMMEEE",
    ".EEMMMMEE.",
    "..EMMMME..",
    "...EMME...",
    "....LL....",
];

const GEM_PAL: &[(char, Rgb)] = &[
    ('W', rgb(236, 255, 246)),
    ('F', COL_EMERALD_HI),
    ('E', COL_EMERALD_MID),
    ('M', rgb(54, 165, 110)),
    ('L', COL_EMERALD_LO),
];

const MINE_SPRITE: &[&str] = &[
    "....SS....",
    ".S..RR..S.",
    "..SRRRRS..",
    "..RRRRRR..",
    "SSRRWWRRSS",
    "SSRRWWRRSS",
    "..RRRRRR..",
    "..SRDDDS..",
    ".S..DD..S.",
    "....SS....",
];

const MINE_PAL: &[(char, Rgb)] = &[
    ('S', COL_SILVER_MID),
    ('W', COL_GOLD_HI),
    ('R', COL_RUBY_MID),
    ('D', COL_RUBY_LO),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoundState {
    Active,
    CashedOut,
    Detonated,
    ClearedAll,
}

pub struct MinesDepth {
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
    mine_preset: usize,

    mines: [bool; 25],
    revealed: [bool; 25],
    cursor: usize,
    safe_opened: usize,
    detonated_idx: Option<usize>,
    state: RoundState,
    last_payout: i64,
    round_bet_locked: bool,

    t: f32,
    shake_t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl MinesDepth {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("arctic")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 100,
            mine_preset: 1, // 5 mines default
            mines: [false; 25],
            revealed: [false; 25],
            cursor: 12,
            safe_opened: 0,
            detonated_idx: None,
            state: RoundState::Active,
            last_payout: 0,
            round_bet_locked: false,
            t: 0.0,
            shake_t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.setup_board();
        g
    }

    fn mine_count(&self) -> usize {
        MINE_PRESETS[self.mine_preset]
    }

    fn mult_for(&self, opened: usize) -> f64 {
        if opened == 0 {
            return 1.0;
        }
        let m = self.mine_count();
        let safe_tot = 25 - m;
        let mut prob = 1.0f64;
        for i in 0..opened.min(safe_tot) {
            prob *= (safe_tot - i) as f64 / (25 - i) as f64;
        }
        let raw = (0.98 / prob.max(1e-9)).max(1.01);
        (raw * 100.0).round() / 100.0
    }

    fn setup_board(&mut self) {
        self.mines = [false; 25];
        self.revealed = [false; 25];
        self.safe_opened = 0;
        self.detonated_idx = None;
        self.state = RoundState::Active;
        self.last_payout = 0;
        self.round_bet_locked = false;
        self.bet = clamp_bet(self.bet, self.bank);

        let mut idxs: [usize; 25] = [0; 25];
        for (i, slot) in idxs.iter_mut().enumerate() {
            *slot = i;
        }
        self.rng.shuffle(&mut idxs);
        for &pos in idxs.iter().take(self.mine_count()) {
            self.mines[pos] = true;
        }
    }

    fn cell_center_px(&self, idx: usize, st: &StageRect) -> (i32, i32) {
        let (_, _, gx0, gy0, cw, ch, gap_x, gap_y) = self.grid_geometry(st);
        let col = idx % 5;
        let row = idx / 5;
        let x = (gx0 + col * (cw + gap_x)) as i32 + cw as i32 / 2;
        let y = ((gy0 + row * (ch + gap_y)) * 2) as i32 + ch as i32;
        (x, y)
    }

    fn grid_geometry(&self, st: &StageRect) -> (usize, usize, usize, usize, usize, usize, usize, usize) {
        let top_strip = if st.h >= 18 { 3 } else { 2 };
        let avail_h = st.h.saturating_sub(top_strip).max(5);
        let gap_y = if avail_h >= 24 { 1 } else { 0 };
        let ch = ((avail_h.saturating_sub(gap_y * 4)) / 5).clamp(2, 10);
        let gap_x = if st.w >= 70 { 2 } else { 1 };
        let max_cw_w = (st.w.saturating_sub(gap_x * 4 + 4)) / 5;
        // Keep cells nicely proportioned (~2:1 cells -> ~square in screen pixels!)
        let cw = (ch * 2 + 4).min(max_cw_w).clamp(5, 24);
        let tot_w = cw * 5 + gap_x * 4;
        let tot_h = ch * 5 + gap_y * 4;
        let gx0 = st.x0 + st.w.saturating_sub(tot_w) / 2;
        let gy0 = st.y0 + top_strip + avail_h.saturating_sub(tot_h) / 2;
        (tot_w, tot_h, gx0, gy0, cw, ch, gap_x, gap_y)
    }

    fn open_selected(&mut self, sfx: &mut Sfx) {
        if self.state != RoundState::Active {
            if self.bank >= BET_STEPS[0] {
                self.setup_board();
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if self.revealed[self.cursor] {
            return;
        }
        if !self.round_bet_locked {
            if self.bank < BET_STEPS[0] {
                return;
            }
            self.bet = clamp_bet(self.bet, self.bank);
            self.bank -= self.bet;
            self.round_bet_locked = true;
        }

        self.revealed[self.cursor] = true;
        let st = StageRect::compute(self.w, self.h, 2);
        let (cx, cy) = self.cell_center_px(self.cursor, &st);

        if self.mines[self.cursor] {
            self.detonated_idx = Some(self.cursor);
            self.state = RoundState::Detonated;
            self.shake_t = 0.34;
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 46, 56.0, COL_GOLD_HI, COL_RUBY_MID, 22.0);
            self.popups.push(
                cx as f32,
                (cy / 2) as f32,
                format!("МИНА! -{}", fmt_rub(self.bet)),
                self.th.bg,
                self.th.bad,
            );
            self.bet = clamp_bet(self.bet, self.bank);
        } else {
            self.safe_opened += 1;
            let m = self.mult_for(self.safe_opened);
            let pot = (self.bet as f64 * m).round() as i64;
            sfx.play(SfxKind::Coin);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 22, 36.0, COL_EMERALD_HI, COL_GOLD_HI, 16.0);
            self.popups.push(
                cx as f32,
                (cy / 2) as f32,
                format!("×{:.2} ({})", m, fmt_rub(pot)),
                self.th.bg,
                self.th.good,
            );
            if self.safe_opened >= 25 - self.mine_count() {
                // Cleared every single gem!
                self.bank += pot;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_payout = pot;
                self.state = RoundState::ClearedAll;
                sfx.play(SfxKind::Win);
            }
        }
    }

    fn cashout(&mut self, sfx: &mut Sfx) {
        if self.state != RoundState::Active || self.safe_opened == 0 {
            return;
        }
        let m = self.mult_for(self.safe_opened);
        let payout = (self.bet as f64 * m).round() as i64;
        self.bank += payout;
        if self.bank > self.best {
            self.best = self.bank;
        }
        self.last_payout = payout;
        self.state = RoundState::CashedOut;
        sfx.play(SfxKind::Win);
        let st = StageRect::compute(self.w, self.h, 2);
        self.particles.burst(
            &mut self.rng,
            st.cx_px() as f32,
            st.cy_px() as f32,
            34,
            46.0,
            COL_GOLD_HI,
            COL_EMERALD_HI,
            18.0,
        );
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + 4) as f32,
            format!("ЗАБРАНО {} ({})", fmt_rub(payout), fmt_signed_rub(payout - self.bet)),
            self.th.bg,
            self.th.good,
        );
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.setup_board();
        sfx.play(SfxKind::Coin);
    }
}

impl Game for MinesDepth {
    fn title(&self) -> &str {
        "Mines // Depth"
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
                self.setup_board();
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        let broke = !self.round_bet_locked && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            } else if self.state != RoundState::Active {
                self.setup_board();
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

        match key {
            Key::Left => {
                let c = self.cursor % 5;
                let r = self.cursor / 5;
                self.cursor = r * 5 + (c + 4) % 5;
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                let c = self.cursor % 5;
                let r = self.cursor / 5;
                self.cursor = r * 5 + (c + 1) % 5;
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                let c = self.cursor % 5;
                let r = self.cursor / 5;
                self.cursor = ((r + 4) % 5) * 5 + c;
                sfx.play(SfxKind::Select);
            }
            Key::Down => {
                let c = self.cursor % 5;
                let r = self.cursor / 5;
                self.cursor = ((r + 1) % 5) * 5 + c;
                sfx.play(SfxKind::Select);
            }
            Key::Space | Key::Enter => self.open_selected(sfx),
            Key::Alt => self.cashout(sfx),
            Key::Action => {
                if !self.round_bet_locked || self.state != RoundState::Active {
                    let next = step_bet(self.bet, 1, self.bank);
                    self.bet = if next == self.bet { BET_STEPS[0].min(self.bank) } else { next };
                    if self.state != RoundState::Active {
                        self.setup_board();
                    }
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Digit(d) if (1..=4).contains(&d) => {
                if !self.round_bet_locked || self.state != RoundState::Active {
                    self.mine_preset = (d - 1) as usize;
                    self.setup_board();
                    sfx.play(SfxKind::Select);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }
        self.particles.step(dt);
        self.popups.step(dt);
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let cur_mult = self.mult_for(self.safe_opened);
        let cur_pot = (self.bet as f64 * cur_mult).round() as i64;
        let next_mult = self.mult_for(self.safe_opened + 1);
        let broke = !self.round_bet_locked && self.bank < BET_STEPS[0];

        draw_top_stats(
            canvas,
            &self.th,
            "MINES // DEPTH",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Мины:", format!("{}/25", self.mine_count()), self.th.bad),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (banner_txt, banner_col) = if !self.started {
            ("ОТКРЫВАЙ ИЗУМРУДНЫЕ КРИСТАЛЛЫ И ОБХОДИ МОРСКИЕ МИНЫ!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.state {
                RoundState::Active if self.safe_opened == 0 => (
                    "ВЫБЕРИ ЯЧЕЙКУ [←→↑↓] И ОТКРОЙ [SPACE] · [1-4] МИНЫ · [Z] СТАВКА",
                    self.th.accent2,
                ),
                RoundState::Active => (
                    "КРИСТАЛЛ НАЙДЕН! ОТКРЫВАЙ ЕЩЁ [SPACE] ИЛИ ЗАБИРАЙ КУШ [X]!",
                    self.th.good,
                ),
                RoundState::CashedOut => (
                    "ВЫИГРЫШ В БАНКЕ! ЖМИ [SPACE] ДЛЯ НОВОГО ХРАНИЛИЩА",
                    self.th.good,
                ),
                RoundState::ClearedAll => (
                    "ВСЕ КРИСТАЛЛЫ СОБРАНЫ! АБСОЛЮТНЫЙ ДЖЕКПОТ!",
                    self.th.gold,
                ),
                RoundState::Detonated => (
                    "ПОДРЫВ НА МИНЕ! ЖМИ [SPACE] ЧТОБЫ ПОПРОБОВАТЬ СНОВА",
                    self.th.bad,
                ),
            }
        };
        draw_turn_banner(canvas, &self.th, 1, banner_txt, banner_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let (tot_w, tot_h, gx0, gy0, cw, ch, gap_x, gap_y) = self.grid_geometry(&st);

        // Live next-multiplier progression strip directly above the 5×5 vault!
        let strip_r = st.y0 + 1;
        let mine_bar = if matches!(self.state, RoundState::CashedOut | RoundState::ClearedAll) {
            format!(
                "ВЫИГРЫШ ЗАБРАН: {} (×{:.2}) · Жми [Space] для нового хранилища!",
                fmt_rub(self.last_payout),
                cur_mult
            )
        } else {
            format!(
                "[1]3  [2]5  [3]8  [4]12   │   Сейчас: ×{:.2} ({})   →   След.: ×{:.2}",
                cur_mult,
                fmt_rub(if self.safe_opened > 0 { cur_pot } else { self.bet }),
                next_mult
            )
        };
        canvas.put_text_centered(
            st.x0,
            st.w,
            strip_r,
            &mine_bar,
            if self.safe_opened > 0 { self.th.gold } else { self.th.text },
            None,
            true,
        );

        // Vault outer backing plate
        let shake_x = if self.shake_t > 0.0 {
            ((self.t * 72.0).sin() * 2.0 * (self.shake_t / 0.34)).round() as i32
        } else {
            0
        };
        let back_x = (gx0 as i32 - 2 + shake_x).max(0);
        let back_y = ((gy0 * 2) as i32 - 2).max(2);
        canvas.fill_rect_px(
            back_x,
            back_y,
            tot_w as i32 + 4,
            (tot_h * 2) as i32 + 4,
            scale_rgb(self.th.bg2, 0.85),
        );
        canvas.stroke_rect_px(
            back_x,
            back_y,
            tot_w as i32 + 4,
            (tot_h * 2) as i32 + 4,
            self.th.border,
        );

        let reveal_all = self.state != RoundState::Active;
        let sprite_sc = ((ch as f32 * 2.0 - 3.0) / 10.0)
            .min((cw as f32 - 3.0) / 10.0)
            .clamp(0.55, 1.85);

        for idx in 0..25 {
            let col = idx % 5;
            let row = idx / 5;
            let tx = (gx0 + col * (cw + gap_x)) as i32 + shake_x;
            let ty_cell = gy0 + row * (ch + gap_y);
            let ty = (ty_cell * 2) as i32;
            let pw = cw as i32;
            let ph = (ch * 2) as i32;

            let is_cur = idx == self.cursor && self.state == RoundState::Active;
            let is_rev = self.revealed[idx];
            let is_mine = self.mines[idx];
            let is_boom = self.detonated_idx == Some(idx);

            if is_rev || reveal_all {
                let dim = !is_rev;
                let bg = if is_boom {
                    lerp_rgb(self.th.panel, self.th.bad, 0.45)
                } else if is_mine {
                    if dim {
                        lerp_rgb(self.th.bg2, self.th.bad, 0.14)
                    } else {
                        lerp_rgb(self.th.panel, self.th.bad, 0.30)
                    }
                } else if dim {
                    lerp_rgb(self.th.bg2, self.th.good, 0.10)
                } else {
                    lerp_rgb(self.th.panel, self.th.good, 0.22)
                };
                let bdr = if is_boom {
                    self.th.bad
                } else if is_mine {
                    if dim { scale_rgb(self.th.bad, 0.55) } else { self.th.bad }
                } else if dim {
                    scale_rgb(self.th.good, 0.50)
                } else {
                    self.th.good
                };

                canvas.fill_rect_px(tx, ty, pw, ph, bg);
                canvas.stroke_rect_px(tx, ty, pw, ph, bdr);

                let cx = tx + pw / 2;
                let cy = ty + ph / 2;
                let flash = if dim {
                    Some(if is_mine { scale_rgb(COL_RUBY_MID, 0.55) } else { scale_rgb(COL_EMERALD_MID, 0.55) })
                } else {
                    None
                };

                if is_mine {
                    blit_sprite_centered(
                        canvas,
                        MINE_SPRITE,
                        MINE_PAL,
                        cx,
                        cy,
                        sprite_sc,
                        sprite_sc,
                        false,
                        Some(OUTLINE_DARK),
                        flash,
                    );
                } else {
                    let shimmer_y = if !dim && ((self.t * 4.0 + idx as f32 * 0.6).sin() > 0.7) { -1 } else { 0 };
                    blit_sprite_centered(
                        canvas,
                        GEM_SPRITE,
                        GEM_PAL,
                        cx,
                        cy + shimmer_y,
                        sprite_sc,
                        sprite_sc,
                        false,
                        Some(OUTLINE_DARK),
                        flash,
                    );
                }
            } else {
                // Unopened armored steel vault tile
                let steel_top = if is_cur {
                    lerp_rgb(self.th.panel, self.th.accent, 0.22)
                } else {
                    lerp_rgb(self.th.panel, COL_SILVER_LO, 0.25)
                };
                let steel_bot = if is_cur {
                    lerp_rgb(self.th.bg2, self.th.accent, 0.12)
                } else {
                    self.th.bg2
                };
                canvas.fill_rect_grad_v(tx, ty, pw, ph, steel_top, steel_bot);

                // Inner embossed vault plate + 4 corner rivets
                if pw >= 8 && ph >= 6 {
                    canvas.stroke_rect_px(tx + 2, ty + 2, pw - 4, ph - 4, scale_rgb(self.th.border, 0.75));
                    let rivet = if is_cur { self.th.gold } else { COL_SILVER_MID };
                    canvas.set_px(tx + 2, ty + 2, rivet);
                    canvas.set_px(tx + pw - 3, ty + 2, rivet);
                    canvas.set_px(tx + 2, ty + ph - 3, rivet);
                    canvas.set_px(tx + pw - 3, ty + ph - 3, rivet);
                    // Subtle center keyhole / emblem
                    canvas.fill_rect_px(tx + pw / 2 - 1, ty + ph / 2 - 1, 2, 2, scale_rgb(self.th.border, 0.9));
                }

                let border = if is_cur {
                    let pulse = 0.5 + 0.5 * (self.t * 6.0).sin();
                    lerp_rgb(self.th.accent, self.th.gold, pulse)
                } else {
                    self.th.border
                };
                canvas.stroke_rect_px(tx, ty, pw, ph, border);
                if is_cur {
                    canvas.stroke_rect_px(tx - 1, ty - 1, pw + 2, ph + 2, border);
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let cash_lbl = format!("ЗАБРАТЬ {}", fmt_rub(cur_pot));
        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.state != RoundState::Active {
            vec![
                ActionBtn::primary("Space", "НОВОЕ ПОЛЕ", self.th.gold),
                ActionBtn::normal("Z", "Ставка", self.th.accent2),
                ActionBtn::normal("1-4", "Мины (3/5/8/12)", self.th.accent),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else if self.safe_opened > 0 {
            vec![
                ActionBtn::primary("X", &cash_lbl, self.th.good),
                ActionBtn::normal("Space", "Открыть ячейку", self.th.accent),
                ActionBtn::normal("←→↑↓", "Курсор", self.th.accent2),
            ]
        } else {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ЯЧЕЙКУ", self.th.accent),
                ActionBtn::normal("←→↑↓", "Выбор", self.th.accent2),
                ActionBtn::normal("1-4", "Мины (3/5/8/12)", self.th.bad),
                ActionBtn::normal("Z", "Ставка", self.th.gold),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "MINES // DEPTH",
                "Открывай изумрудные кристаллы в хранилище 5×5 и забирай куш!",
                &[
                    ("◆", COL_EMERALD_MID, "Кристалл — умножает твой выигрыш"),
                    ("✕", COL_RUBY_MID, "Морская мина — взрыв, раунд проигран"),
                    ("1-4", self.th.gold, "Больше мин (3/5/8/12) — выше множитель"),
                ],
                &[
                    ("←→↑↓", "Выбрать ячейку хранилища"),
                    ("Space", "Открыть ячейку"),
                    ("X", "ЗАБРАТЬ накопленный выигрыш"),
                    ("Z / 1-4", "Ставка и количество мин"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На счёте не осталось средств для следующей ставки.",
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
                "ПРАВИЛА: MINES // DEPTH",
                &[
                    "• На поле 5×5 спрятаны изумрудные кристаллы и скрытые мины.",
                    "• Двигай фокус [←→↑↓] и открывай бронированные плиты клавишей [Space].",
                    "• Каждый найденный кристалл повышает множитель по честной вероятности.",
                    "• Жми [X] в любой момент после 1-го кристалла, чтобы ЗАБРАТЬ выигрыш!",
                    "• До первого открытия: [1-4] меняет число мин (3/5/8/12), [Z] — ставку.",
                    "• Закончился банк? Нажми [R] для мгновенного пополнения на 1 000 ₽.",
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

pub fn create_mines_depth(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(MinesDepth::new(w, h))
}
