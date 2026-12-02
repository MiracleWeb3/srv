//! Dice // Limbo — Sleek 82%-width horizontal probability slider bar with animated needle,
//! HUGE BigFont rolled result, live half-block bankroll equity graph, and [X] Auto ×25 batch sim.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, pick_big_scale, step_bet, StageRect,
    BET_STEPS, COL_EMERALD_HI, COL_GOLD_HI, COL_RUBY_HI, START_BANK,
};
use crate::term::Key;

const CHANCE_PRESETS: &[i32] = &[10, 25, 50, 75];

pub struct DiceLimbo {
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
    chance: i32,     // 2..=95 (%)
    roll_under: bool, // true = < chance, false = > (100 - chance)

    // Roll visual state
    displayed_val: f64,
    start_val: f64,
    target_val: f64,
    anim_t: f32,
    anim_dur: f32,
    rolling: bool,
    last_won: Option<bool>,
    last_delta: i64,
    total_rolls: u32,

    // Auto ×25 batch simulator
    auto_rem: usize,
    auto_cd: f32,
    auto_wins: usize,
    auto_net: i64,

    // Equity history curve
    equity: Vec<i64>,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl DiceLimbo {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            th: THEMES[theme_index_by_key("arctic")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 50,
            chance: 50,
            roll_under: true,
            displayed_val: 50.0,
            start_val: 50.0,
            target_val: 50.0,
            anim_t: 0.0,
            anim_dur: 0.32,
            rolling: false,
            last_won: None,
            last_delta: 0,
            total_rolls: 0,
            auto_rem: 0,
            auto_cd: 0.0,
            auto_wins: 0,
            auto_net: 0,
            equity: vec![START_BANK],
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn multiplier(&self) -> f64 {
        let raw = 99.0 / (self.chance.clamp(2, 95) as f64);
        (raw * 100.0).round() / 100.0
    }

    fn cutoff(&self) -> f64 {
        if self.roll_under {
            self.chance as f64
        } else {
            (100 - self.chance) as f64
        }
    }

    fn resolve_single_roll(&mut self, instant: bool, sfx: &mut Sfx) -> bool {
        if self.bank < BET_STEPS[0] {
            self.auto_rem = 0;
            return false;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;

        let roll = ((self.rng.next_u64() % 10000) as f64) / 100.0; // 0.00..99.99
        let cutoff = self.cutoff();
        let won = if self.roll_under {
            roll < cutoff
        } else {
            roll >= cutoff
        };
        let payout = if won {
            (self.bet as f64 * self.multiplier()).round() as i64
        } else {
            0
        };
        self.bank += payout;
        if self.bank > self.best {
            self.best = self.bank;
        }
        let delta = payout - self.bet;

        self.start_val = self.displayed_val;
        self.target_val = roll;
        self.last_won = Some(won);
        self.last_delta = delta;
        self.total_rolls += 1;

        self.equity.push(self.bank);
        if self.equity.len() > 84 {
            self.equity.remove(0);
        }

        if instant {
            self.displayed_val = roll;
            self.rolling = false;
            self.auto_net += delta;
            if won {
                self.auto_wins += 1;
            }
            sfx.play(if won { SfxKind::Coin } else { SfxKind::Select });
        } else {
            self.rolling = true;
            self.anim_t = 0.0;
            self.anim_dur = 0.30;
            sfx.play(SfxKind::Card);
        }
        true
    }

    fn finish_roll_fx(&mut self, sfx: &mut Sfx) {
        let st = StageRect::compute(self.w, self.h, 2);
        if self.last_won == Some(true) {
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                st.cx_px() as f32,
                (st.py0 + st.ph / 3) as f32,
                26,
                42.0,
                COL_EMERALD_HI,
                COL_GOLD_HI,
                16.0,
            );
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (st.y0 + 5) as f32,
                format!("ПОБЕДА! {}", fmt_signed_rub(self.last_delta)),
                self.th.bg,
                self.th.good,
            );
        } else {
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 50;
        self.auto_rem = 0;
        self.equity.push(self.bank);
        sfx.play(SfxKind::Coin);
    }
}

impl Game for DiceLimbo {
    fn title(&self) -> &str {
        "Dice // Limbo"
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
                self.resolve_single_roll(false, sfx);
            }
            return;
        }

        let broke = self.bank < BET_STEPS[0] && self.auto_rem == 0;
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
                self.auto_rem = 0;
                self.resolve_single_roll(false, sfx);
            }
            Key::Alt => {
                // Start animated Auto ×25 batch!
                self.auto_rem = 25;
                self.auto_cd = 0.0;
                self.auto_wins = 0;
                self.auto_net = 0;
                sfx.play(SfxKind::Boost);
            }
            Key::Left => {
                self.chance = (self.chance - 2).clamp(2, 95);
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                self.chance = (self.chance + 2).clamp(2, 95);
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                self.bet = step_bet(self.bet, 1, self.bank);
                sfx.play(SfxKind::Chip);
            }
            Key::Down => {
                self.bet = step_bet(self.bet, -1, self.bank);
                sfx.play(SfxKind::Chip);
            }
            Key::Action => {
                self.roll_under = !self.roll_under;
                sfx.play(SfxKind::Select);
            }
            Key::Digit(d) if (1..=4).contains(&d) => {
                self.chance = CHANCE_PRESETS[(d - 1) as usize];
                sfx.play(SfxKind::Select);
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if self.rolling {
            self.anim_t += dt;
            let p = (self.anim_t / self.anim_dur).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - p) * (1.0 - p) * (1.0 - p);
            self.displayed_val = self.start_val + (self.target_val - self.start_val) * ease as f64;
            if p >= 1.0 {
                self.displayed_val = self.target_val;
                self.rolling = false;
                self.finish_roll_fx(sfx);
            }
        }

        if self.started && self.auto_rem > 0 {
            self.auto_cd -= dt;
            if self.auto_cd <= 0.0 {
                if self.resolve_single_roll(true, sfx) {
                    self.auto_rem -= 1;
                    self.auto_cd = 0.032;
                    if self.auto_rem == 0 {
                        let st = StageRect::compute(self.w, self.h, 2);
                        self.popups.push(
                            (st.x0 + st.w / 2) as f32,
                            (st.y0 + 5) as f32,
                            format!(
                                "АВТО ×25: {}/25 побед ({})",
                                self.auto_wins,
                                fmt_signed_rub(self.auto_net)
                            ),
                            self.th.bg,
                            if self.auto_net >= 0 { self.th.good } else { self.th.bad },
                        );
                    }
                } else {
                    self.auto_rem = 0;
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.bank < BET_STEPS[0] && self.auto_rem == 0;
        let mult = self.multiplier();
        let cutoff = self.cutoff();
        let pot_profit = (self.bet as f64 * mult).round() as i64 - self.bet;

        draw_top_stats(
            canvas,
            &self.th,
            "DICE // LIMBO · RTP 99%",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Шанс:", format!("{}%", self.chance), self.th.good),
                ("Рекорд:", fmt_rub(self.best), self.th.gold),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("ДВИГАЙ ПОЛЗУНОК ШАНСА [←/→], БРОСАЙ [SPACE] ИЛИ АВТО ×25 [X]!", self.th.accent)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if self.auto_rem > 0 {
            ("АВТО-СЕРИЯ ×25 В ПРОЦЕССЕ — СЛЕДИ ЗА КРИВОЙ КАПИТАЛА!", self.th.gold)
        } else if let Some(w) = self.last_won {
            if w {
                ("ПОПАДАНИЕ В ЗЕЛЁНУЮ ЗОНУ! ЖМИ [SPACE] ИЛИ [X] АВТО ×25!", self.th.good)
            } else {
                ("МИМО ЗОНЫ ПОБЕДЫ — МЕНЯЙ ШАНС [←/→] ИЛИ БРОСАЙ СНОВА!", self.th.bad)
            }
        } else {
            ("НАСТРОЙ ШАНС [←/→], СТАВКУ [↑/↓] И ЖМИ [SPACE]!", self.th.accent2)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);

        // Outer sleek panel
        let bg_card = lerp_rgb(self.th.bg, self.th.bg2, 0.8);
        canvas.fill_rect_px(st.px0, st.py0, st.pw, st.ph, bg_card);
        canvas.stroke_rect_px(st.px0, st.py0, st.pw, st.ph, self.th.border);

        // 1. UPPER SECTION: HUGE BigFont Rolled Number + Left/Right Metric Cards
        let big_str = format!("{:05.2}", self.displayed_val);
        let (sx, sy) = pick_big_scale(st.pw / 2, st.ph / 3, &big_str, 3, 3);
        let (tc, bc) = if self.rolling {
            (COL_GOLD_HI, self.th.accent)
        } else {
            match self.last_won {
                Some(true) => (COL_EMERALD_HI, self.th.good),
                Some(false) => (COL_RUBY_HI, self.th.bad),
                None => (self.th.text, self.th.accent2),
            }
        };
        let big_y = st.py0 + 4;
        draw_big_centered(canvas, st.cx_px(), big_y, &big_str, sx, sy, tc, bc, true);

        // Side summary cards on wider terminals
        if st.w >= 76 {
            let side_w = ((st.w - 36) / 2).clamp(18, 34);
            let card_h = if st.h >= 24 { 5 } else { 3 };
            let card_y = st.y0 + 2;
            let lx = st.x0 + 3;
            let rx = (st.x0 + st.w).saturating_sub(side_w + 3);

            canvas.draw_panel(lx, card_y, side_w, card_h, self.th.panel, self.th.border, Some(("УСЛОВИЕ", self.th.accent2)), false);
            let cond = if self.roll_under {
                format!("МЕНЬШЕ < {:.0}.00", cutoff)
            } else {
                format!("БОЛЬШЕ ≥ {:.0}.00", cutoff)
            };
            canvas.put_text_centered(lx + 1, side_w - 2, card_y + 1, &cond, self.th.good, Some(self.th.panel), true);
            if card_h >= 5 {
                canvas.put_text_centered(
                    lx + 1,
                    side_w - 2,
                    card_y + 3,
                    &format!("Шанс: {}% · [Z] Инверт", self.chance),
                    self.th.muted,
                    Some(self.th.panel),
                    false,
                );
            }

            canvas.draw_panel(rx, card_y, side_w, card_h, self.th.panel, self.th.border, Some(("ВЫПЛАТА", self.th.gold)), false);
            canvas.put_text_centered(
                rx + 1,
                side_w - 2,
                card_y + 1,
                &format!("×{:.2} (+{})", mult, fmt_rub(pot_profit)),
                self.th.gold,
                Some(self.th.panel),
                true,
            );
            if card_h >= 5 {
                canvas.put_text_centered(
                    rx + 1,
                    side_w - 2,
                    card_y + 3,
                    &format!("Бросков: {} · [1-4] Пресет", self.total_rolls),
                    self.th.muted,
                    Some(self.th.panel),
                    false,
                );
            }
        }

        // 2. MIDDLE SECTION: HUGE 82%-width Horizontal Probability Slider Bar!
        let bar_w = ((st.pw as f32) * 0.84).round().max(30.0) as i32;
        let bar_x0 = st.cx_px() - bar_w / 2;
        let bar_h = if st.ph >= 72 { 10 } else if st.ph >= 44 { 6 } else { 4 };
        let lo_by = st.py0 + 6;
        let hi_by = (st.py0 + (st.ph * 55 / 100)).max(lo_by);
        let bar_y = (big_y + 7 * sy + 6).clamp(lo_by, hi_by);

        // Outer metallic slider bezel
        canvas.fill_rect_px(bar_x0 - 2, bar_y - 2, bar_w + 4, bar_h + 4, self.th.panel);
        canvas.stroke_rect_px(bar_x0 - 2, bar_y - 2, bar_w + 4, bar_h + 4, self.th.border);

        let cut_px = bar_x0 + ((cutoff / 100.0) * bar_w as f64).round() as i32;
        let win_c_top = COL_EMERALD_HI;
        let win_c_bot = self.th.good;
        let lose_c_top = lerp_rgb(self.th.panel, self.th.bad, 0.42);
        let lose_c_bot = lerp_rgb(self.th.bg2, self.th.bad, 0.28);

        if self.roll_under {
            canvas.fill_rect_grad_v(bar_x0, bar_y, (cut_px - bar_x0).max(1), bar_h, win_c_top, win_c_bot);
            canvas.fill_rect_grad_v(cut_px, bar_y, (bar_x0 + bar_w - cut_px).max(1), bar_h, lose_c_top, lose_c_bot);
        } else {
            canvas.fill_rect_grad_v(bar_x0, bar_y, (cut_px - bar_x0).max(1), bar_h, lose_c_top, lose_c_bot);
            canvas.fill_rect_grad_v(cut_px, bar_y, (bar_x0 + bar_w - cut_px).max(1), bar_h, win_c_top, win_c_bot);
        }

        // Crisp threshold divider bar
        canvas.fill_rect_px(cut_px - 1, bar_y - 2, 3, bar_h + 4, self.th.gold);

        // Animated gliding roll indicator needle!
        let ind_x = bar_x0 + ((self.displayed_val / 100.0) * (bar_w - 1) as f64).round() as i32;
        let ind_col = if self.rolling {
            COL_GOLD_HI
        } else if self.last_won == Some(true) {
            rgb(248, 255, 248)
        } else {
            COL_RUBY_HI
        };
        canvas.fill_rect_px(ind_x - 2, bar_y - 3, 5, bar_h + 6, rgb(10, 12, 18));
        canvas.fill_rect_px(ind_x - 1, bar_y - 2, 3, bar_h + 4, ind_col);

        // Ruler ticks 0, 25, 50, 75, 100 directly below slider
        let tick_r = ((bar_y + bar_h + 3) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 2).max(st.y0) as i32) as usize;
        for tick in [0, 25, 50, 75, 100] {
            let tx = bar_x0 + (bar_w * tick / 100);
            let s = format!("{}", tick);
            let col = (tx - s.len() as i32 / 2).clamp(st.x0 as i32 + 1, (st.x0 + st.w - s.len() - 1) as i32) as usize;
            canvas.put_text(col, tick_r, &s, self.th.muted, None, false);
        }

        // 3. LOWER SECTION: Live Half-Block Bankroll Equity Graph!
        let eq_y0 = (bar_y + bar_h + 8).min(st.py0 + st.ph - 6);
        let eq_h = (st.py0 + st.ph - 3 - eq_y0).max(0);
        if eq_h >= 6 {
            let eq_bg = rgb(10, 14, 21);
            canvas.fill_rect_px(bar_x0, eq_y0, bar_w, eq_h, eq_bg);
            canvas.stroke_rect_px(bar_x0, eq_y0, bar_w, eq_h, scale_rgb(self.th.border, 0.7));

            let mut lo_b = START_BANK.min(self.bank);
            let mut hi_b = START_BANK.max(self.bank);
            for &v in &self.equity {
                lo_b = lo_b.min(v);
                hi_b = hi_b.max(v);
            }
            let span_b = (hi_b - lo_b).max(200) as f64;
            let lo_f = lo_b as f64 - span_b * 0.1;
            let hi_f = hi_b as f64 + span_b * 0.1;
            let rng_f = (hi_f - lo_f).max(1.0);

            let val_y = |v: i64| -> i32 {
                let f = ((v as f64 - lo_f) / rng_f).clamp(0.0, 1.0);
                eq_y0 + eq_h - 2 - (f * (eq_h - 4) as f64).round() as i32
            };

            // Baseline 1 000 ₽ dashed line
            let base_y = val_y(START_BANK);
            for gx in (bar_x0 + 2..bar_x0 + bar_w - 2).step_by(3) {
                canvas.set_px(gx, base_y, scale_rgb(self.th.border, 0.8));
            }

            // Plot equity curve + soft area tint
            let n = self.equity.len();
            if n >= 2 {
                let line_col = if self.bank >= START_BANK { self.th.good } else { self.th.bad };
                let fill_col = lerp_rgb(eq_bg, line_col, 0.22);
                let mut prev = (bar_x0 + 2, val_y(self.equity[0]));
                for (i, &val) in self.equity.iter().enumerate().skip(1) {
                    let nx = bar_x0 + 2 + ((i as f32 / (n - 1) as f32) * (bar_w - 4) as f32).round() as i32;
                    let ny = val_y(val);
                    // Vertical fill toward baseline
                    let y_lo = ny.min(base_y);
                    let y_hi = ny.max(base_y);
                    for fx in prev.0.min(nx)..=prev.0.max(nx) {
                        canvas.fill_rect_px(fx, y_lo, 1, (y_hi - y_lo).max(1), fill_col);
                    }
                    prev = (nx, ny);
                }
                // Crisp line over fill
                prev = (bar_x0 + 2, val_y(self.equity[0]));
                for (i, &val) in self.equity.iter().enumerate().skip(1) {
                    let nx = bar_x0 + 2 + ((i as f32 / (n - 1) as f32) * (bar_w - 4) as f32).round() as i32;
                    let ny = val_y(val);
                    canvas.thick_line_px(prev.0, prev.1, nx, ny, 2, line_col);
                    prev = (nx, ny);
                }
                canvas.fill_circle_px(prev.0, prev.1, 2, COL_GOLD_HI);
            }

            let eq_lbl_r = ((eq_y0 + 1) / 2).max(0) as usize;
            let eq_lbl = format!(" График банка · Пик: {} ", fmt_rub(self.best));
            canvas.put_text(
                (bar_x0 + 2).max(0) as usize,
                eq_lbl_r,
                &eq_lbl,
                self.th.muted,
                Some(eq_bg),
                false,
            );
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            vec![
                ActionBtn::primary("Space", "БРОСОК", self.th.good),
                ActionBtn::primary("X", "АВТО ×25", self.th.gold),
                ActionBtn::normal("←/→", "Шанс", self.th.accent2),
                ActionBtn::normal("↑/↓", "Ставка", self.th.accent),
                ActionBtn::normal("Z", "Меньше/Больше", self.th.muted),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "DICE // LIMBO",
                "Настрой свой шанс победы 2%–95% и испытай удачу с 99% возврата!",
                &[
                    ("ЗЕЛ.", self.th.good, "Зона выигрыша — двигай её клавишами [←/→]"),
                    ("×25", self.th.gold, "Кнопка [X] — мгновенная авто-серия 25 ставок"),
                    ("ГРАФ", self.th.accent2, "Живой график баланса под полосой шанса"),
                ],
                &[
                    ("Space", "Сделать бросок"),
                    ("X", "Авто-серия ×25 ставок"),
                    ("← / →", "Изменить шанс (или [1-4] пресеты)"),
                    ("↑ / ↓ / Z", "Ставка и режим Меньше/Больше"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На счету меньше минимальной ставки (10 ₽).",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽!",
                &format!("Лучший банк: {} · Всего бросков: {}", fmt_rub(self.best), self.total_rolls),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: DICE // LIMBO",
                &[
                    "• Выбери шанс победы от 2% до 95% клавишами [←/→] или пресетами [1-4].",
                    "• Чем меньше шанс, тем выше множитель (до ×49.5 при 2% шанса, RTP 99%).",
                    "• [Space] — один анимированный бросок от 0.00 до 99.99.",
                    "• [X] — мгновенная серия АВТО ×25 для проверки стратегии на графике банка.",
                    "• [Z] — переключить зону победы (Меньше / Больше), [↑/↓] — ставка.",
                    "• Закончился банк? Нажми [R] для мгновенных 1 000 ₽.",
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

pub fn create_dice_limbo(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DiceLimbo::new(w, h))
}
