//! Mines // Depth — 32-bit HD 5×5 armored vault grid with crisp 3D beveled tiles,
//! `draw_hd_icon("emerald")` gems with green radial glow, `draw_hd_icon("bomb")` mines with blast halo,
//! selectable mine count ([1-5] / [Tab]), and live next-tile multiplier preview.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, draw_star_glint_hd, fmt_rub, fmt_signed_rub,
    step_bet, StageRect, BET_STEPS, COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI,
    COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const MINE_PRESETS: &[usize] = &[3, 5, 8, 12, 16];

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
    reveal_t: [f32; 25],
    cursor: usize,
    safe_opened: usize,
    detonated_idx: Option<usize>,
    blast_t: f32,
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
            reveal_t: [0.0; 25],
            cursor: 12,
            safe_opened: 0,
            detonated_idx: None,
            blast_t: 0.0,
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
        self.reveal_t = [0.0; 25];
        self.safe_opened = 0;
        self.detonated_idx = None;
        self.blast_t = 0.0;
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
        self.reveal_t[self.cursor] = 0.01;
        let st = StageRect::compute(self.w, self.h, 2);
        let (cx, cy) = self.cell_center_px(self.cursor, &st);

        if self.mines[self.cursor] {
            self.detonated_idx = Some(self.cursor);
            self.blast_t = 0.01;
            self.state = RoundState::Detonated;
            self.shake_t = 0.36;
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 48, 58.0, COL_GOLD_HI, COL_RUBY_MID, 22.0);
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
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 24, 38.0, COL_EMERALD_HI, COL_GOLD_HI, 16.0);
            self.popups.push(
                cx as f32,
                (cy / 2) as f32,
                format!("×{:.2} ({})", m, fmt_rub(pot)),
                self.th.bg,
                self.th.good,
            );
            if self.safe_opened >= 25 - self.mine_count() {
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
            36,
            48.0,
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

        let can_cfg = !self.round_bet_locked || self.state != RoundState::Active;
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
            Key::Action | Key::PgUp => {
                if can_cfg {
                    let next = step_bet(self.bet, 1, self.bank);
                    self.bet = if next == self.bet { BET_STEPS[0].min(self.bank) } else { next };
                    if self.state != RoundState::Active {
                        self.setup_board();
                    }
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::PgDn => {
                if can_cfg {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    if self.state != RoundState::Active {
                        self.setup_board();
                    }
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Tab => {
                if can_cfg {
                    self.mine_preset = (self.mine_preset + 1) % MINE_PRESETS.len();
                    self.setup_board();
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=5).contains(&d) => {
                if can_cfg {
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
        if self.blast_t > 0.0 {
            self.blast_t = (self.blast_t + dt * 2.2).min(2.0);
        }
        for rt in &mut self.reveal_t {
            if *rt > 0.0 && *rt < 1.0 {
                *rt = (*rt + dt * 5.2).min(1.0);
            }
        }
        self.particles.step(dt);
        self.popups.step(dt);
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let cur_mult = self.mult_for(self.safe_opened);
        let cur_pot = (self.bet as f64 * cur_mult).round() as i64;
        let next_mult = self.mult_for(self.safe_opened + 1);
        let next_pot = (self.bet as f64 * next_mult).round() as i64;
        let safe_left = (25 - self.mine_count()).saturating_sub(self.safe_opened);
        let broke = !self.round_bet_locked && self.bank < BET_STEPS[0];

        draw_top_stats(
            canvas,
            &self.th,
            "MINES // DEPTH · HD VAULT",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Мины:", format!("{}/25", self.mine_count()), self.th.bad),
                ("Изумрудов:", format!("ост. {}", safe_left), self.th.good),
                ("Рекорд:", fmt_rub(self.best), self.th.gold),
            ],
            None,
        );

        let (banner_txt, banner_col) = if !self.started {
            ("ОТКРЫВАЙ ИЗУМРУДНЫЕ САМОЦВЕТЫ В БРОНЕ-ХРАНИЛИЩЕ И ОБХОДИ МИНЫ!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else {
            match self.state {
                RoundState::Active if self.safe_opened == 0 => (
                    "ВЫБЕРИ ПЛИТУ [←→↑↓] И ОТКРОЙ [SPACE] · [1-5 / TAB] ЧИСЛО МИН · [Z] СТАВКА",
                    self.th.accent2,
                ),
                RoundState::Active => (
                    "ИЗУМРУД НАЙДЕН! ОТКРЫВАЙ ЕЩЁ [SPACE] ИЛИ ЗАБИРАЙ КУШ [X]!",
                    self.th.good,
                ),
                RoundState::CashedOut => (
                    "ВЫИГРЫШ В БАНКЕ! ЖМИ [SPACE] ДЛЯ НОВОГО ХРАНИЛИЩА",
                    self.th.good,
                ),
                RoundState::ClearedAll => (
                    "ВСЕ ИЗУМРУДЫ СОБРАНЫ! АБСОЛЮТНЫЙ ДЖЕКПОТ ХРАНИЛИЩА!",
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

        // Live next-multiplier progression & mine count strip directly above the 5×5 vault!
        let strip_r = st.y0 + 1;
        let mine_bar = if matches!(self.state, RoundState::CashedOut | RoundState::ClearedAll) {
            format!(
                "ВЫИГРЫШ ЗАБРАН: {} (×{:.2}) · Жми [Space] для нового хранилища!",
                fmt_rub(self.last_payout),
                cur_mult
            )
        } else {
            let mut presets = String::new();
            for (pi, &mc) in MINE_PRESETS.iter().enumerate() {
                if pi == self.mine_preset {
                    presets.push_str(&format!("★[{}]{} ", pi + 1, mc));
                } else {
                    presets.push_str(&format!("[{}]{} ", pi + 1, mc));
                }
            }
            format!(
                "{}│ Сейчас: ×{:.2} ({}) → След.: ×{:.2} ({})",
                presets,
                cur_mult,
                fmt_rub(if self.safe_opened > 0 { cur_pot } else { self.bet }),
                next_mult,
                fmt_rub(next_pot),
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

        let shake_hx = if self.shake_t > 0.0 {
            ((self.t * 72.0).sin() * 4.0 * (self.shake_t / 0.36)).round() as i32
        } else {
            0
        };

        // 32-bit HD Vault Outer Armored Housing
        let back_hx = ((gx0 as i32) * 2 - 6 + shake_hx).max(0);
        let back_hy = ((gy0 * 2) as i32 - 3).max(2);
        let back_hdw = (tot_w as i32) * 2 + 12;
        let back_hdh = (tot_h * 2) as i32 + 6;
        draw_bevel_tile_hd(
            canvas,
            back_hx,
            back_hy,
            back_hdw,
            back_hdh,
            rgb(26, 32, 46),
            rgb(14, 17, 26),
            rgb(52, 64, 88),
            rgb(8, 10, 16),
            Some(self.th.border),
        );

        // Ambient emerald aura around vault when on a winning streak
        if self.safe_opened > 0 && self.state == RoundState::Active {
            canvas.radial_glow_hd(
                back_hx + back_hdw / 2,
                back_hy + back_hdh / 2,
                back_hdw / 2,
                back_hdh / 2,
                COL_EMERALD_MID,
                (0.06 + self.safe_opened as f32 * 0.015).min(0.20),
            );
        }

        let reveal_all = self.state != RoundState::Active;
        let icon_r_base = ((ch as f32 * 0.78).min(cw as f32 * 0.36)).clamp(3.0, 9.0);

        for idx in 0..25 {
            let col = idx % 5;
            let row = idx / 5;
            let tx_hd = ((gx0 + col * (cw + gap_x)) as i32) * 2 + shake_hx;
            let ty_hd = ((gy0 + row * (ch + gap_y)) * 2) as i32;
            let tw_hd = (cw as i32) * 2;
            let th_hd = (ch * 2) as i32;
            let hcx = tx_hd + tw_hd / 2;
            let hcy = ty_hd + th_hd / 2;

            let is_cur = idx == self.cursor && self.state == RoundState::Active;
            let is_rev = self.revealed[idx];
            let is_mine = self.mines[idx];
            let is_boom = self.detonated_idx == Some(idx);

            if is_rev || reveal_all {
                let dim = !is_rev;
                let (top_c, bot_c, bdr) = if is_boom {
                    (rgb(112, 28, 38), rgb(52, 14, 22), COL_RUBY_HI)
                } else if is_mine {
                    if dim {
                        (rgb(36, 20, 28), rgb(22, 14, 20), scale_rgb(self.th.bad, 0.55))
                    } else {
                        (rgb(82, 24, 34), rgb(38, 14, 22), self.th.bad)
                    }
                } else if dim {
                    (rgb(20, 34, 32), rgb(14, 24, 24), scale_rgb(self.th.good, 0.45))
                } else {
                    (rgb(24, 62, 48), rgb(14, 34, 28), COL_EMERALD_HI)
                };

                // Recessed revealed vault chamber
                draw_bevel_tile_hd(
                    canvas,
                    tx_hd,
                    ty_hd,
                    tw_hd,
                    th_hd,
                    top_c,
                    bot_c,
                    rgb(10, 12, 18),
                    lerp_rgb(top_c, COL_SILVER_HI, 0.18),
                    Some(bdr),
                );

                let pop_s = if is_rev && self.reveal_t[idx] > 0.0 && self.reveal_t[idx] < 1.0 {
                    0.55 + 0.45 * self.reveal_t[idx]
                } else {
                    1.0
                };
                let ir = (icon_r_base * if dim { 0.78 } else { pop_s }).clamp(3.0, 9.5);

                if is_mine {
                    // Dramatic crimson blast radial halo on mines!
                    let glow_s = if is_boom {
                        0.72
                    } else if dim {
                        0.16
                    } else {
                        0.45
                    };
                    canvas.radial_glow_hd(
                        hcx,
                        hcy,
                        (tw_hd * 48) / 100,
                        (th_hd * 48) / 100,
                        if is_boom { rgb(252, 118, 56) } else { COL_RUBY_MID },
                        glow_s,
                    );
                    draw_hd_icon(canvas, hcx, hcy, ir, "bomb", self.t);
                    if is_boom && self.blast_t < 1.2 {
                        let ring_r = (ir + self.blast_t * 14.0).min(tw_hd as f32 * 0.45) as i32;
                        canvas.stroke_ellipse_hd(hcx, hcy, ring_r * 2, ring_r, COL_GOLD_HI);
                    }
                } else {
                    // Radiant green emerald halo + animated glint!
                    let glow_s = if dim { 0.14 } else { 0.42 };
                    canvas.radial_glow_hd(
                        hcx,
                        hcy,
                        (tw_hd * 46) / 100,
                        (th_hd * 46) / 100,
                        COL_EMERALD_HI,
                        glow_s,
                    );
                    let bob = if !dim {
                        ((self.t * 3.4 + idx as f32 * 0.7).sin() * 0.8).round() as i32
                    } else {
                        0
                    };
                    draw_hd_icon(canvas, hcx, hcy + bob, ir, "emerald", self.t);
                    if !dim {
                        let gl = (self.t * 4.2 + idx as f32 * 1.1).sin();
                        if gl > 0.35 {
                            draw_star_glint_hd(
                                canvas,
                                hcx - (ir * 0.8) as i32,
                                hcy - (ir * 0.6) as i32,
                                2,
                                rgb(236, 255, 244),
                                (gl - 0.35) * 1.3,
                            );
                        }
                    }
                }
            } else {
                // Crisp 32-bit 3D Beveled Armored Steel Vault Tile!
                let (top_c, bot_c, hi_c, lo_c) = if is_cur {
                    (
                        lerp_rgb(rgb(54, 72, 98), self.th.accent, 0.32),
                        lerp_rgb(rgb(28, 38, 56), self.th.accent, 0.18),
                        lerp_rgb(COL_SILVER_HI, COL_GOLD_HI, 0.45),
                        rgb(12, 16, 26),
                    )
                } else {
                    (
                        rgb(52, 62, 82),
                        rgb(28, 34, 48),
                        rgb(96, 110, 138),
                        rgb(12, 14, 22),
                    )
                };
                let bdr = if is_cur {
                    let pulse = 0.5 + 0.5 * (self.t * 6.5).sin();
                    lerp_rgb(self.th.accent, COL_GOLD_HI, pulse)
                } else {
                    HD_OUTLINE
                };
                draw_bevel_tile_hd(canvas, tx_hd, ty_hd, tw_hd, th_hd, top_c, bot_c, hi_c, lo_c, Some(bdr));

                // Inner embossed vault armor plate + 4 metallic corner rivets
                if tw_hd >= 14 && th_hd >= 6 {
                    canvas.stroke_rect_hd(
                        tx_hd + 3,
                        ty_hd + 2,
                        tw_hd - 6,
                        th_hd - 4,
                        scale_rgb(hi_c, 0.48),
                    );
                    let rivet = if is_cur { COL_GOLD_HI } else { COL_SILVER_MID };
                    canvas.fill_rect_hd(tx_hd + 4, ty_hd + 2, 2, 1, rivet);
                    canvas.fill_rect_hd(tx_hd + tw_hd - 6, ty_hd + 2, 2, 1, rivet);
                    canvas.fill_rect_hd(tx_hd + 4, ty_hd + th_hd - 3, 2, 1, rivet);
                    canvas.fill_rect_hd(tx_hd + tw_hd - 6, ty_hd + th_hd - 3, 2, 1, rivet);
                }

                // Active hover highlight glow + live next-tile multiplier preview right inside hovered tile!
                if is_cur {
                    canvas.radial_glow_hd(hcx, hcy, tw_hd / 2, th_hd / 2, COL_GOLD_HI, 0.22);
                    canvas.stroke_rect_hd(tx_hd - 1, ty_hd - 1, tw_hd + 2, th_hd + 2, bdr);
                    let mid_r = (hcy / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
                    let preview = format!("×{:.2}", next_mult);
                    canvas.put_text_centered(
                        (tx_hd / 2).max(0) as usize,
                        cw,
                        mid_r,
                        &preview,
                        COL_GOLD_HI,
                        None,
                        true,
                    );
                } else if tw_hd >= 12 && th_hd >= 6 {
                    // Subtle engraved vault diamond center
                    canvas.fill_rect_hd(hcx - 1, hcy, 3, 1, scale_rgb(COL_SILVER_LO, 0.7));
                    canvas.set_hd(hcx, hcy - 1, scale_rgb(COL_SILVER_LO, 0.7));
                    canvas.set_hd(hcx, hcy + 1, scale_rgb(COL_SILVER_LO, 0.7));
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
                ActionBtn::normal("1-5/Tab", "Мины (3..16)", self.th.accent),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else if self.safe_opened > 0 {
            vec![
                ActionBtn::primary("X", &cash_lbl, self.th.good),
                ActionBtn::normal("Space", "Открыть плиту", self.th.accent),
                ActionBtn::normal("←→↑↓", "Курсор", self.th.accent2),
            ]
        } else {
            vec![
                ActionBtn::primary("Space", "ОТКРЫТЬ ПЛИТУ", self.th.accent),
                ActionBtn::normal("←→↑↓", "Выбор", self.th.accent2),
                ActionBtn::normal("1-5/Tab", "Мины (3..16)", self.th.bad),
                ActionBtn::normal("Z", "Ставка", self.th.gold),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "MINES // DEPTH",
                "Открывай 32-битные изумруды под бронеплитами 5×5 и забирай куш!",
                &[
                    ("◆", COL_EMERALD_MID, "Изумруд — умножает твой текущий выигрыш"),
                    ("✕", COL_RUBY_MID, "Морская мина — детонация, раунд проигран"),
                    ("1-5", self.th.gold, "Больше мин (3/5/8/12/16) — выше множитель"),
                ],
                &[
                    ("←→↑↓", "Выбрать бронеплиту (виден след. множитель)"),
                    ("Space", "Открыть плиту"),
                    ("X", "ЗАБРАТЬ накопленный выигрыш"),
                    ("1-5 / Tab / Z", "Количество мин и ставка"),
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
                    "• На бронированном поле 5×5 спрятаны изумруды и скрытые мины.",
                    "• Двигай курсор [←→↑↓] — на плите сразу виден следующий множитель!",
                    "• Открывай плиты [Space] и забирай накопленный куш клавишей [X].",
                    "• До первого хода: [1-5] или [Tab] выбирают мины (3/5/8/12/16), [Z] — ставку.",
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
