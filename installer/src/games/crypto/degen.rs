//! Degen Tick ×100 — Full-screen crisp half-block Japanese candlestick terminal,
//! entry & pulsing soft-coral liquidation lines, HUGE BigFont live PnL & price,
//! leverage ×10 / ×25 / ×50 / ×100, and instant LONG / SHORT / CLOSE execution.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, pick_big_scale, StageRect, BET_STEPS,
    COL_EMERALD_HI, COL_GOLD_HI, COL_RUBY_HI, START_BANK,
};
use crate::term::Key;

const LEVERAGES: &[i64] = &[10, 25, 50, 100];
const MARGIN_PRESETS: &[i64] = &[50, 100, 250, 500];

#[derive(Clone, Copy)]
struct Candle {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

#[derive(Clone, Copy)]
struct Position {
    is_long: bool,
    entry: f64,
    liq: f64,
    margin: i64,
    leverage: i64,
}

pub struct DegenTick {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    started: bool,
    ever_played: bool,
    show_help: bool,

    bank: i64,
    best: i64,
    margin: i64,
    lev_idx: usize,

    candles: Vec<Candle>,
    price: f64,
    drift: f64,
    candle_elapsed: f32,
    tick_accum: f32,

    pos: Option<Position>,
    last_trades: Vec<i64>,
    liq_flash_t: f32,
    shake_t: f32,
    t: f32,

    particles: ParticlePool,
    popups: PopupManager,
}

impl DegenTick {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("obsidian")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            margin: 100,
            lev_idx: 2, // ×50 default
            candles: Vec::with_capacity(80),
            price: 94_200.0,
            drift: 0.0,
            candle_elapsed: 0.0,
            tick_accum: 0.0,
            pos: None,
            last_trades: Vec::new(),
            liq_flash_t: 0.0,
            shake_t: 0.0,
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.seed_history();
        g
    }

    fn seed_history(&mut self) {
        self.candles.clear();
        let mut p = 94_200.0f64;
        for _ in 0..64 {
            let open = p;
            let mut hi = open;
            let mut lo = open;
            for _ in 0..6 {
                let step = (self.rng.f32() as f64 - 0.5) * 2.0 * 95.0 + self.drift * 18.0;
                p = (p + step).clamp(62_000.0, 145_000.0);
                hi = hi.max(p);
                lo = lo.min(p);
            }
            if self.rng.f32() < 0.2 {
                self.drift = (self.rng.f32() as f64 - 0.5) * 2.2;
            }
            self.candles.push(Candle { open, high: hi, low: lo, close: p });
        }
        self.price = p;
    }

    fn leverage(&self) -> i64 {
        LEVERAGES[self.lev_idx]
    }

    fn current_pnl(&self) -> i64 {
        let Some(pos) = self.pos else { return 0 };
        let pct = if pos.is_long {
            (self.price - pos.entry) / pos.entry
        } else {
            (pos.entry - self.price) / pos.entry
        };
        (pos.margin as f64 * pct * pos.leverage as f64).round() as i64
    }

    fn open_pos(&mut self, is_long: bool, sfx: &mut Sfx) {
        if self.pos.is_some() || self.bank < BET_STEPS[0] {
            return;
        }
        let m = clamp_bet(self.margin, self.bank);
        self.margin = m;
        self.bank -= m;
        let lev = self.leverage();
        let liq_dist = 0.92 / lev as f64;
        let liq = if is_long {
            self.price * (1.0 - liq_dist)
        } else {
            self.price * (1.0 + liq_dist)
        };
        self.pos = Some(Position {
            is_long,
            entry: self.price,
            liq,
            margin: m,
            leverage: lev,
        });
        sfx.play(SfxKind::Confirm);
        let st = StageRect::compute(self.w, self.h, 2);
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + st.h / 2) as f32,
            format!(
                "{} ×{} · {}",
                if is_long { "LONG ▲" } else { "SHORT ▼" },
                lev,
                fmt_rub(m)
            ),
            self.th.bg,
            if is_long { self.th.good } else { self.th.bad },
        );
    }

    fn close_pos(&mut self, sfx: &mut Sfx) {
        let Some(pos) = self.pos.take() else { return };
        let pct = if pos.is_long {
            (self.price - pos.entry) / pos.entry
        } else {
            (pos.entry - self.price) / pos.entry
        };
        let pnl = (pos.margin as f64 * pct * pos.leverage as f64).round() as i64;
        let ret = (pos.margin + pnl).max(0);
        self.bank += ret;
        if self.bank > self.best {
            self.best = self.bank;
        }
        self.last_trades.insert(0, pnl);
        if self.last_trades.len() > 6 {
            self.last_trades.pop();
        }
        self.margin = clamp_bet(self.margin, self.bank);

        let st = StageRect::compute(self.w, self.h, 2);
        if pnl >= 0 {
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                st.cx_px() as f32,
                st.cy_px() as f32,
                30,
                46.0,
                COL_GOLD_HI,
                COL_EMERALD_HI,
                16.0,
            );
        } else {
            sfx.play(SfxKind::Hit);
        }
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + 6) as f32,
            format!("ЗАКРЫТО: {}", fmt_signed_rub(pnl)),
            self.th.bg,
            if pnl >= 0 { self.th.good } else { self.th.bad },
        );
    }

    fn liquidate(&mut self, sfx: &mut Sfx) {
        let Some(pos) = self.pos.take() else { return };
        self.last_trades.insert(0, -pos.margin);
        if self.last_trades.len() > 6 {
            self.last_trades.pop();
        }
        self.liq_flash_t = 0.85;
        self.shake_t = 0.36;
        self.margin = clamp_bet(self.margin, self.bank);
        sfx.play(SfxKind::Crash);
        let st = StageRect::compute(self.w, self.h, 2);
        self.particles.burst(
            &mut self.rng,
            st.cx_px() as f32,
            st.cy_px() as f32,
            48,
            60.0,
            COL_RUBY_HI,
            COL_GOLD_HI,
            24.0,
        );
        self.popups.push(
            (st.x0 + st.w / 2) as f32,
            (st.y0 + st.h / 2) as f32,
            format!("ЛИКВИДАЦИЯ! -{}", fmt_rub(pos.margin)),
            self.th.bg,
            self.th.bad,
        );
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.margin = 100;
        self.pos = None;
        sfx.play(SfxKind::Coin);
    }
}

impl Game for DegenTick {
    fn title(&self) -> &str {
        "Degen Tick ×100"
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

        let broke = self.pos.is_none() && self.bank < BET_STEPS[0];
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
            Key::Up => self.open_pos(true, sfx),
            Key::Down => self.open_pos(false, sfx),
            Key::Space | Key::Enter | Key::Alt => self.close_pos(sfx),
            Key::Left => {
                if self.pos.is_none() {
                    self.lev_idx = self.lev_idx.saturating_sub(1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if self.pos.is_none() {
                    self.lev_idx = (self.lev_idx + 1).min(LEVERAGES.len() - 1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=4).contains(&d) => {
                if self.pos.is_none() {
                    let cand = MARGIN_PRESETS[(d - 1) as usize];
                    self.margin = clamp_bet(cand, self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Action => {
                if self.pos.is_none() {
                    let cur_i = MARGIN_PRESETS.iter().position(|&m| m >= self.margin).unwrap_or(0);
                    let next = MARGIN_PRESETS[(cur_i + 1) % MARGIN_PRESETS.len()];
                    self.margin = clamp_bet(next, self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        if self.liq_flash_t > 0.0 {
            self.liq_flash_t = (self.liq_flash_t - dt).max(0.0);
        }
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }

        // Smooth live market ticks (12 ticks/sec)
        self.tick_accum += dt;
        self.candle_elapsed += dt;
        while self.tick_accum >= 0.08 {
            self.tick_accum -= 0.08;
            // Trend regime shifts + occasional volatility spikes
            if self.rng.f32() < 0.05 {
                self.drift = (self.rng.f32() as f64 - 0.5) * 2.8;
            }
            let vol = if self.rng.f32() < 0.06 { 185.0 } else { 58.0 };
            let mean_pull = (94_200.0 - self.price) * 0.0004;
            let delta = (self.rng.f32() as f64 - 0.5) * 2.0 * vol + self.drift * 14.0 + mean_pull;
            self.price = (self.price + delta).clamp(62_000.0, 145_000.0);

            if let Some(last) = self.candles.last_mut() {
                last.close = self.price;
                last.high = last.high.max(self.price);
                last.low = last.low.min(self.price);
            }

            if self.started {
                if let Some(pos) = self.pos {
                    let hit_liq = (pos.is_long && self.price <= pos.liq)
                        || (!pos.is_long && self.price >= pos.liq);
                    if hit_liq {
                        self.liquidate(sfx);
                    }
                }
            }
        }

        // Open new Japanese candle every 0.72s
        if self.candle_elapsed >= 0.72 {
            self.candle_elapsed = 0.0;
            self.candles.push(Candle {
                open: self.price,
                high: self.price,
                low: self.price,
                close: self.price,
            });
            if self.candles.len() > 75 {
                self.candles.remove(0);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.pos.is_none() && self.bank < BET_STEPS[0];
        let pnl = self.current_pnl();

        draw_top_stats(
            canvas,
            &self.th,
            "DEGEN TICK ×100 · BTC/USDT",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Маржа:", fmt_rub(self.margin), self.th.accent2),
                ("Плечо:", format!("×{}", self.leverage()), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (banner_txt, banner_col) = if !self.started {
            ("ЛОНГ [↑] ИЛИ ШОРТ [↓] С ПЛЕЧОМ ДО ×100 — ЗАКРЫВАЙ В ПЛЮС!", self.th.accent)
        } else if broke {
            ("БАНК ЛИКВИДИРОВАН — ЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if let Some(pos) = self.pos {
            let side = if pos.is_long { "LONG ▲" } else { "SHORT ▼" };
            if pnl >= 0 {
                (
                    if pos.is_long {
                        "ПОЗИЦИЯ LONG В ПЛЮСЕ! ЖМИ [SPACE] ЧТОБЫ ЗАФИКСИРОВАТЬ ПРИБЫЛЬ!"
                    } else {
                        "ПОЗИЦИЯ SHORT В ПЛЮСЕ! ЖМИ [SPACE] ЧТОБЫ ЗАФИКСИРОВАТЬ ПРИБЫЛЬ!"
                    },
                    self.th.good,
                )
            } else {
                (
                    if side.starts_with('L') {
                        "ПОЗИЦИЯ LONG В ПРОСАДКЕ — СЛЕДИ ЗА КРАСНОЙ ЛИНИЕЙ ЛИКВИДАЦИИ!"
                    } else {
                        "ПОЗИЦИЯ SHORT В ПРОСАДКЕ — СЛЕДИ ЗА КРАСНОЙ ЛИНИЕЙ ЛИКВИДАЦИИ!"
                    },
                    self.th.bad,
                )
            }
        } else {
            ("ВЫБЕРИ ПЛЕЧО [←/→], МАРЖУ [1-4] И ОТКРОЙ [↑] LONG ИЛИ [↓] SHORT!", self.th.accent2)
        };
        draw_turn_banner(canvas, &self.th, 1, banner_txt, banner_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_x = if self.shake_t > 0.0 {
            ((self.t * 78.0).sin() * 2.5 * (self.shake_t / 0.36)).round() as i32
        } else {
            0
        };

        // Full-screen chart container
        let chart_bg = rgb(11, 14, 20);
        canvas.fill_rect_px(st.px0, st.py0, st.pw, st.ph, chart_bg);
        let border_col = if self.liq_flash_t > 0.0 {
            self.th.bad
        } else if self.pos.is_some() {
            if pnl >= 0 { self.th.good } else { self.th.bad }
        } else {
            self.th.border
        };
        canvas.stroke_rect_px(st.px0, st.py0, st.pw, st.ph, border_col);

        // Top chart info bar: leverage selector pills + recent trades
        let bar_r = st.y0 + 1;
        let mut lx = st.x0 + 2;
        for (i, &lv) in LEVERAGES.iter().enumerate() {
            let lbl = format!("×{}", lv);
            let sel = i == self.lev_idx;
            let (fg, bg) = if sel {
                (self.th.bg, self.th.accent)
            } else {
                (self.th.muted, self.th.panel)
            };
            let used = canvas.put_pill(lx, bar_r, &lbl, fg, bg, sel);
            lx += used + 1;
        }
        lx += 2;
        for &tr in self.last_trades.iter().take(4) {
            let s = fmt_signed_rub(tr);
            if lx + s.chars().count() + 4 >= st.x0 + st.w - 12 {
                break;
            }
            let used = canvas.put_pill(
                lx,
                bar_r,
                &s,
                self.th.bg,
                if tr >= 0 { self.th.good } else { self.th.bad },
                true,
            );
            lx += used + 1;
        }

        // Inner candlestick plot region
        let axis_w = 11i32;
        let p_x0 = st.px0 + 2 + shake_x;
        let p_y0 = st.py0 + 6;
        let p_w = (st.pw - axis_w - 4).max(16);
        let p_h = (st.ph - 9).max(10);

        // Candle width scales cleanly with terminal width!
        let step_px = if p_w >= 180 { 5 } else if p_w >= 100 { 4 } else { 3 };
        let body_w = (step_px - 2).max(1);
        let max_vis = ((p_w / step_px) as usize).clamp(10, self.candles.len().max(1));
        let start_idx = self.candles.len().saturating_sub(max_vis);
        let vis = &self.candles[start_idx..];

        let mut lo_p = f64::MAX;
        let mut hi_p = f64::MIN;
        for c in vis {
            lo_p = lo_p.min(c.low);
            hi_p = hi_p.max(c.high);
        }
        if let Some(pos) = self.pos {
            lo_p = lo_p.min(pos.entry).min(pos.liq);
            hi_p = hi_p.max(pos.entry).max(pos.liq);
        }
        let pad = ((hi_p - lo_p) * 0.14).max(140.0);
        lo_p -= pad;
        hi_p += pad;
        let span = (hi_p - lo_p).max(1.0);

        let price_to_y = |pr: f64| -> i32 {
            let f = ((pr - lo_p) / span).clamp(0.0, 1.0);
            p_y0 + p_h - (f * p_h as f64).round() as i32
        };

        // Subtle horizontal price grid + right-side price labels
        let grid_c = lerp_rgb(chart_bg, self.th.border, 0.35);
        for i in 0..=4 {
            let f = i as f64 / 4.0;
            let pr = lo_p + span * f;
            let gy = price_to_y(pr);
            for gx in (p_x0..=(p_x0 + p_w)).step_by(3) {
                canvas.set_px(gx, gy, grid_c);
            }
            let gr = (gy / 2).clamp(bar_r as i32 + 1, (st.y0 + st.h) as i32 - 1) as usize;
            let ax_x = (st.x0 + st.w).saturating_sub(axis_w as usize);
            canvas.put_text_clipped(
                ax_x,
                gr,
                axis_w as usize - 1,
                &format!("${}", fmt_num(pr.round() as i64)),
                self.th.muted,
                None,
                false,
            );
        }

        // Draw crisp half-block Japanese candlesticks!
        for (i, c) in vis.iter().enumerate() {
            let cx = p_x0 + (i as i32) * step_px + step_px / 2;
            if cx >= p_x0 + p_w {
                break;
            }
            let bull = c.close >= c.open;
            let col = if bull { self.th.good } else { self.th.bad };
            let wick_col = scale_rgb(col, 0.80);

            let y_hi = price_to_y(c.high);
            let y_lo = price_to_y(c.low);
            let y_o = price_to_y(c.open);
            let y_c = price_to_y(c.close);

            // Thin vertical wick
            canvas.fill_rect_px(cx, y_hi, 1, (y_lo - y_hi + 1).max(1), wick_col);
            // Solid candle body
            let top = y_o.min(y_c);
            let bh = (y_o - y_c).abs().max(2);
            canvas.fill_rect_px(cx - body_w / 2, top, body_w, bh, col);
        }

        // Live current price dashed line across chart
        let cur_y = price_to_y(self.price);
        let cur_col = self.th.gold;
        for gx in (p_x0..=(p_x0 + p_w)).step_by(2) {
            canvas.set_px(gx, cur_y, scale_rgb(cur_col, 0.65));
        }
        let ax_x = (st.x0 + st.w).saturating_sub(axis_w as usize);
        let cur_r = (cur_y / 2).clamp(st.y0 as i32 + 1, (st.y0 + st.h) as i32 - 1) as usize;
        canvas.put_pill(
            ax_x.saturating_sub(1),
            cur_r,
            &format!("${}", fmt_num(self.price.round() as i64)),
            self.th.bg,
            self.th.gold,
            true,
        );

        // Position Entry line + Pulsing Soft-Coral Liquidation line!
        if let Some(pos) = self.pos {
            let ey = price_to_y(pos.entry);
            for gx in p_x0..(p_x0 + p_w) {
                if gx % 4 < 2 {
                    canvas.set_px(gx, ey, self.th.accent2);
                }
            }
            let er = (ey / 2).clamp(bar_r as i32 + 1, (st.y0 + st.h) as i32 - 1) as usize;
            canvas.put_pill(
                st.x0 + 2,
                er,
                &format!("ВХОД ${}", fmt_num(pos.entry.round() as i64)),
                self.th.bg,
                self.th.accent2,
                true,
            );

            let ly = price_to_y(pos.liq);
            let pulse = 0.5 + 0.5 * (self.t * 7.0).sin();
            let liq_col = lerp_rgb(self.th.bad, COL_RUBY_HI, pulse);
            for gx in p_x0..(p_x0 + p_w) {
                if gx % 3 < 2 {
                    canvas.set_px(gx, ly, liq_col);
                    if st.ph >= 60 {
                        canvas.set_px(gx, ly + 1, scale_rgb(liq_col, 0.6));
                    }
                }
            }
            let lr = (ly / 2).clamp(bar_r as i32 + 1, (st.y0 + st.h) as i32 - 1) as usize;
            canvas.put_pill(
                st.x0 + 2,
                lr,
                &format!("ЛИКВ. ${}", fmt_num(pos.liq.round() as i64)),
                self.th.bg,
                liq_col,
                true,
            );
        }

        // HUGE BigFont live PnL (when in position) OR Live Price (when flat) cleanly framed at upper-center!
        let (big_txt, top_c, bot_c, sub_txt) = if let Some(pos) = self.pos {
            let pct = if pos.is_long {
                (self.price - pos.entry) / pos.entry * pos.leverage as f64 * 100.0
            } else {
                (pos.entry - self.price) / pos.entry * pos.leverage as f64 * 100.0
            };
            let s = fmt_signed_rub(pnl);
            let (tc, bc) = if pnl >= 0 {
                (COL_EMERALD_HI, self.th.good)
            } else {
                (COL_RUBY_HI, self.th.bad)
            };
            let sub = format!(
                "{} ×{} · Маржа {} · ROE {:+.1}% · Цена ${}",
                if pos.is_long { "LONG ▲" } else { "SHORT ▼" },
                pos.leverage,
                fmt_rub(pos.margin),
                pct,
                fmt_num(self.price.round() as i64)
            );
            (s, tc, bc, sub)
        } else {
            let s = format!("${}", fmt_num(self.price.round() as i64));
            let sub = format!(
                "Маржа: {} ([1-4]) · Плечо: ×{} ([←/→])",
                fmt_rub(self.margin),
                self.leverage()
            );
            (s, COL_GOLD_HI, self.th.accent, sub)
        };

        let (sx, sy) = pick_big_scale(p_w - 16, p_h / 3, &big_txt, 3, 2);
        let big_y = p_y0 + 3;
        draw_big_centered(canvas, p_x0 + p_w / 2, big_y, &big_txt, sx, sy, top_c, bot_c, true);
        let sub_r = ((big_y + 7 * sy + 3) / 2).clamp(st.y0 as i32 + 1, (st.y0 + st.h).saturating_sub(2) as i32) as usize;
        canvas.put_text_centered(
            p_x0.max(0) as usize,
            p_w.max(1) as usize,
            sub_r,
            &sub_txt,
            self.th.text,
            Some(lerp_rgb(chart_bg, self.th.panel, 0.7)),
            true,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.pos.is_some() {
            vec![
                ActionBtn::primary("Space", "ЗАКРЫТЬ ПОЗИЦИЮ", if pnl >= 0 { self.th.good } else { self.th.warn }),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else {
            vec![
                ActionBtn::primary("↑", "LONG ▲", self.th.good),
                ActionBtn::primary("↓", "SHORT ▼", self.th.bad),
                ActionBtn::normal("←/→", "Плечо", self.th.accent),
                ActionBtn::normal("1-4", "Маржа", self.th.accent2),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "DEGEN TICK ×100",
                "Торгуй фьючерсами с плечом до ×100 на живом графике свечей!",
                &[
                    ("LONG", self.th.good, "Ставка на рост цены ([↑])"),
                    ("SHORT", self.th.bad, "Ставка на падение цены ([↓])"),
                    ("ЛИКВ.", COL_RUBY_HI, "Касание красной линии сжигает маржу"),
                ],
                &[
                    ("↑ / ↓", "Открыть LONG или SHORT"),
                    ("Space", "ЗАКРЫТЬ позицию и забрать PnL"),
                    ("← / →", "Выбор плеча (×10 / ×25 / ×50 / ×100)"),
                    ("1-4", "Размер маржи (50 / 100 / 250 / 500 ₽)"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "ПОЛНАЯ ЛИКВИДАЦИЯ",
                "На счёте не осталось маржи для новой сделки.",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽ на депозит!",
                &format!("Лучший баланс: {}", fmt_rub(self.best)),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: DEGEN TICK ×100",
                &[
                    "• Наблюдай за живыми японскими свечами и выбирай плечо [←/→] (×10..×100).",
                    "• Нажми [↑] чтобы открыть LONG (ставка на рост) или [↓] для SHORT (на падение).",
                    "• Крупные цифры вверху показывают живую прибыль или убыток (PnL) в рублях.",
                    "• Нажми [Space] чтобы мгновенно закрыть позицию и забрать прибыль в банк.",
                    "• Если цена дойдёт до пульсирующей красной линии ЛИКВ. — маржа сгорит!",
                    "• Опустел счёт? Жми [R] — новые 1 000 ₽ придут мгновенно.",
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

pub fn create_degen_tick(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DegenTick::new(w, h))
}
