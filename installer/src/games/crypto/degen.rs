//! Degen Tick — Razor-sharp 32/64-bit HD Japanese Candlestick Trading Terminal,
//! vertical-gradient candles with crisp 1px HD wicks, glowing EMA-9 / EMA-21 trendlines (`aa_line_hd`),
//! translucent volume histogram, pulsing liquidation danger zone & PnL glow,
//! Long/Short execution, and Leverage ×2 / ×5 / ×10 / ×25 / ×50.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, pick_big_scale, StageRect, BET_STEPS,
    COL_CYAN_HI, COL_EMERALD_HI, COL_EMERALD_LO, COL_EMERALD_MID, COL_GOLD_HI, COL_RUBY_HI,
    COL_RUBY_LO, COL_RUBY_MID, START_BANK,
};
use crate::term::Key;

const LEVERAGES: &[i64] = &[2, 5, 10, 25, 50];
const MARGIN_PRESETS: &[i64] = &[50, 100, 250, 500];

#[derive(Clone, Copy)]
struct Candle {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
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
            lev_idx: 2, // ×10 default
            candles: Vec::with_capacity(96),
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
        for _ in 0..76 {
            let open = p;
            let mut hi = open;
            let mut lo = open;
            let mut vol = 30.0f64;
            for _ in 0..6 {
                let step = (self.rng.f32() as f64 - 0.5) * 2.0 * 115.0 + self.drift * 22.0;
                p = (p + step).clamp(62_000.0, 145_000.0);
                hi = hi.max(p);
                lo = lo.min(p);
                vol += step.abs() * 0.45 + self.rng.range_f32(4.0, 22.0) as f64;
            }
            if self.rng.f32() < 0.22 {
                self.drift = (self.rng.f32() as f64 - 0.5) * 2.4;
            }
            self.candles.push(Candle {
                open,
                high: hi,
                low: lo,
                close: p,
                volume: vol,
            });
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
                32,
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
        self.liq_flash_t = 0.90;
        self.shake_t = 0.38;
        self.margin = clamp_bet(self.margin, self.bank);
        sfx.play(SfxKind::Crash);
        let st = StageRect::compute(self.w, self.h, 2);
        self.particles.burst(
            &mut self.rng,
            st.cx_px() as f32,
            st.cy_px() as f32,
            52,
            62.0,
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
        "Degen Tick"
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

        self.tick_accum += dt;
        self.candle_elapsed += dt;
        while self.tick_accum >= 0.08 {
            self.tick_accum -= 0.08;
            if self.rng.f32() < 0.055 {
                self.drift = (self.rng.f32() as f64 - 0.5) * 3.0;
            }
            let spike = self.rng.f32() < 0.065;
            let vol = if spike { 215.0 } else { 72.0 };
            let mean_pull = (94_200.0 - self.price) * 0.0004;
            let delta = (self.rng.f32() as f64 - 0.5) * 2.0 * vol + self.drift * 16.0 + mean_pull;
            self.price = (self.price + delta).clamp(62_000.0, 145_000.0);

            if let Some(last) = self.candles.last_mut() {
                last.close = self.price;
                last.high = last.high.max(self.price);
                last.low = last.low.min(self.price);
                last.volume += delta.abs() * 0.55 + if spike { 45.0 } else { 8.0 };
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

        if self.candle_elapsed >= 0.72 {
            self.candle_elapsed = 0.0;
            self.candles.push(Candle {
                open: self.price,
                high: self.price,
                low: self.price,
                close: self.price,
                volume: 12.0,
            });
            if self.candles.len() > 86 {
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
            "DEGEN TICK · BTC/USDT PRO HD",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Маржа:", fmt_rub(self.margin), self.th.accent2),
                ("Плечо:", format!("×{}", self.leverage()), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let (banner_txt, banner_col) = if !self.started {
            ("ЛОНГ [↑] ИЛИ ШОРТ [↓] С ПЛЕЧОМ ×2..×50 — СЛЕДИ ЗА EMA И ЛИКВИДАЦИЕЙ!", self.th.accent)
        } else if broke {
            ("БАНК ЛИКВИДИРОВАН — ЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if let Some(pos) = self.pos {
            if pnl >= 0 {
                (
                    if pos.is_long {
                        "LONG ▲ В ПЛЮСЕ! ЖМИ [SPACE] ЧТОБЫ ЗАФИКСИРОВАТЬ ПРИБЫЛЬ!"
                    } else {
                        "SHORT ▼ В ПЛЮСЕ! ЖМИ [SPACE] ЧТОБЫ ЗАФИКСИРОВАТЬ ПРИБЫЛЬ!"
                    },
                    self.th.good,
                )
            } else {
                (
                    if pos.is_long {
                        "LONG ▲ В ПРОСАДКЕ — ОПАСНОСТЬ КАСАНИЯ КРАСНОЙ ЛИНИИ ЛИКВИДАЦИИ!"
                    } else {
                        "SHORT ▼ В ПРОСАДКЕ — ОПАСНОСТЬ КАСАНИЯ КРАСНОЙ ЛИНИИ ЛИКВИДАЦИИ!"
                    },
                    self.th.bad,
                )
            }
        } else {
            ("ПЛЕЧО [←/→] (×2..×50) · МАРЖА [1-4] · [↑] LONG ▲ · [↓] SHORT ▼", self.th.accent2)
        };
        draw_turn_banner(canvas, &self.th, 1, banner_txt, banner_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_hx = if self.shake_t > 0.0 {
            ((self.t * 78.0).sin() * 5.0 * (self.shake_t / 0.38)).round() as i32
        } else {
            0
        };

        // 1. DEEP PRO TRADING TERMINAL CONTAINER IN HD
        let chart_top = rgb(9, 13, 21);
        let chart_bot = rgb(13, 18, 29);
        canvas.fill_rect_grad_v_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), chart_top, chart_bot);

        // Ambient PnL glow in upper chart when holding a position!
        if self.pos.is_some() {
            let glow_c = if pnl >= 0 { COL_EMERALD_MID } else { COL_RUBY_MID };
            canvas.radial_glow_hd(
                st.hcx(),
                st.hy0() + st.hdh() / 4,
                st.hdw() / 3,
                st.hdh() / 3,
                glow_c,
                0.18,
            );
        }
        if self.liq_flash_t > 0.0 {
            canvas.radial_glow_hd(
                st.hcx(),
                st.hcy(),
                st.hdw() / 2,
                st.hdh() / 2,
                COL_RUBY_HI,
                self.liq_flash_t * 0.38,
            );
        }

        let border_col = if self.liq_flash_t > 0.0 {
            self.th.bad
        } else if self.pos.is_some() {
            if pnl >= 0 {
                self.th.good
            } else {
                self.th.bad
            }
        } else {
            self.th.border
        };
        canvas.stroke_rect_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), border_col);

        // 2. TOP INFO BAR: LEVERAGE PILLS (×2 ×5 ×10 ×25 ×50) + EMA LEGEND + RECENT TRADES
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
        let ema_lbl = "EMA9 · EMA21";
        if lx + ema_lbl.chars().count() + 4 < st.x0 + st.w - 16 {
            canvas.put_text(lx + 1, bar_r, ema_lbl, COL_CYAN_HI, None, false);
            lx += ema_lbl.chars().count() + 3;
        }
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

        // 3. INNER HD PLOT REGION
        let axis_cells = 11usize;
        let p_hx0 = st.hx0() + 4 + shake_hx;
        let p_hy0 = st.hy0() + 6;
        let p_hdw = (st.hdw() - (axis_cells as i32) * 2 - 8).max(32);
        let p_hdh = (st.hdh() - 9).max(12);

        let step_hd = if p_hdw >= 340 {
            9
        } else if p_hdw >= 200 {
            7
        } else {
            5
        };
        let body_hdw = (step_hd - 3).max(3);
        let max_vis = ((p_hdw / step_hd) as usize).clamp(1, self.candles.len().max(1));
        let start_idx = self.candles.len().saturating_sub(max_vis);
        let vis = &self.candles[start_idx..];

        let mut lo_p = f64::MAX;
        let mut hi_p = f64::MIN;
        let mut max_vol = 1.0f64;
        for c in vis {
            lo_p = lo_p.min(c.low);
            hi_p = hi_p.max(c.high);
            max_vol = max_vol.max(c.volume);
        }
        if let Some(pos) = self.pos {
            lo_p = lo_p.min(pos.entry).min(pos.liq);
            hi_p = hi_p.max(pos.entry).max(pos.liq);
        }
        let pad = ((hi_p - lo_p) * 0.14).max(160.0);
        lo_p -= pad;
        hi_p += pad;
        let span = (hi_p - lo_p).max(1.0);

        let price_to_hy = |pr: f64| -> f32 {
            let f = ((pr - lo_p) / span).clamp(0.0, 1.0) as f32;
            (p_hy0 + p_hdh) as f32 - f * p_hdh as f32
        };

        // Subtle horizontal & vertical price grid
        let grid_c = rgb(36, 46, 68);
        for i in 0..=4 {
            let f = i as f64 / 4.0;
            let pr = lo_p + span * f;
            let gy = price_to_hy(pr).round() as i32;
            for gx in (p_hx0..=(p_hx0 + p_hdw)).step_by(6) {
                canvas.blend_hd(gx, gy, grid_c, 0.55);
            }
            let gr_hi = ((st.y0 + st.h) as i32 - 1).max(bar_r as i32 + 1);
            let gr = (gy / 2).clamp(bar_r as i32 + 1, gr_hi) as usize;
            let ax_x = (st.x0 + st.w).saturating_sub(axis_cells);
            canvas.put_text_clipped(
                ax_x,
                gr,
                axis_cells - 1,
                &format!("${}", fmt_num(pr.round() as i64)),
                self.th.muted,
                None,
                false,
            );
        }

        // 4. TRANSLUCENT VOLUME HISTOGRAM AT BOTTOM 22% OF CHART!
        let vol_max_h = ((p_hdh as f32) * 0.22).max(4.0);
        for (i, c) in vis.iter().enumerate() {
            let cx = p_hx0 + (i as i32) * step_hd + step_hd / 2;
            if cx >= p_hx0 + p_hdw {
                break;
            }
            let bull = c.close >= c.open;
            let v_col = if bull { COL_EMERALD_MID } else { COL_RUBY_MID };
            let vh = ((c.volume / max_vol) as f32 * vol_max_h).round().max(1.0) as i32;
            canvas.fill_rect_alpha_hd(
                cx - body_hdw / 2,
                p_hy0 + p_hdh - vh,
                body_hdw,
                vh,
                v_col,
                0.24,
            );
        }

        // 5. SHADED ENTRY-TO-CURRENT PNL ZONE (WHEN IN POSITION)
        if let Some(pos) = self.pos {
            let ey = price_to_hy(pos.entry).round() as i32;
            let cy = price_to_hy(self.price).round() as i32;
            let z_top = ey.min(cy);
            let z_h = (ey - cy).abs().max(1);
            let z_col = if pnl >= 0 { COL_EMERALD_MID } else { COL_RUBY_MID };
            canvas.fill_rect_alpha_hd(p_hx0, z_top, p_hdw, z_h, z_col, 0.12);
        }

        // 6. RAZOR-SHARP 32-BIT HD JAPANESE CANDLESTICKS (`fill_rect_grad_v_hd` + 1px HD WICKS)!
        for (i, c) in vis.iter().enumerate() {
            let cx = p_hx0 + (i as i32) * step_hd + step_hd / 2;
            if cx >= p_hx0 + p_hdw {
                break;
            }
            let bull = c.close >= c.open;
            let (b_hi, b_lo, wick_c) = if bull {
                (COL_EMERALD_HI, COL_EMERALD_LO, rgb(104, 214, 152))
            } else {
                (COL_RUBY_HI, COL_RUBY_LO, rgb(228, 92, 108))
            };

            let y_hi = price_to_hy(c.high).round() as i32;
            let y_lo = price_to_hy(c.low).round() as i32;
            let y_o = price_to_hy(c.open).round() as i32;
            let y_c = price_to_hy(c.close).round() as i32;

            // Razor-sharp 1px HD wick
            canvas.fill_rect_hd(cx, y_hi, 1, (y_lo - y_hi + 1).max(1), wick_c);

            // 3D gradient candle body
            let top = y_o.min(y_c);
            let bh = (y_o - y_c).abs().max(2);
            let bx = cx - body_hdw / 2;
            canvas.fill_rect_grad_v_hd(bx, top, body_hdw, bh, b_hi, b_lo);
            if body_hdw >= 4 && bh >= 3 {
                canvas.fill_rect_hd(bx, top, body_hdw, 1, lerp_rgb(b_hi, rgb(255, 255, 255), 0.35));
                canvas.stroke_rect_hd(bx, top, body_hdw, bh, HD_OUTLINE);
            }
        }

        // 7. GLOWING EMA-9 & EMA-21 TRENDLINES VIA `aa_line_hd`!
        if vis.len() >= 2 {
            let k9 = 2.0 / (9.0 + 1.0);
            let k21 = 2.0 / (21.0 + 1.0);
            let mut ema9 = vis[0].close;
            let mut ema21 = vis[0].close;
            let mut prev9 = ((p_hx0 + step_hd / 2) as f32, price_to_hy(ema9));
            let mut prev21 = ((p_hx0 + step_hd / 2) as f32, price_to_hy(ema21));

            for (i, c) in vis.iter().enumerate().skip(1) {
                let cx = (p_hx0 + (i as i32) * step_hd + step_hd / 2) as f32;
                if cx as i32 >= p_hx0 + p_hdw {
                    break;
                }
                ema9 = c.close * k9 + ema9 * (1.0 - k9);
                ema21 = c.close * k21 + ema21 * (1.0 - k21);
                let pt9 = (cx, price_to_hy(ema9));
                let pt21 = (cx, price_to_hy(ema21));

                // Soft violet EMA-21
                canvas.aa_line_hd(prev21.0, prev21.1, pt21.0, pt21.1, rgb(176, 128, 242), 0.65);
                // Glowing cyan-gold EMA-9 with subtle bloom
                canvas.aa_line_hd(prev9.0, prev9.1 + 0.8, pt9.0, pt9.1 + 0.8, COL_CYAN_HI, 0.35);
                canvas.aa_line_hd(prev9.0, prev9.1, pt9.0, pt9.1, COL_CYAN_HI, 0.92);

                prev9 = pt9;
                prev21 = pt21;
            }
        }

        // 8. LIVE PRICE LINE + RIGHT AXIS PILL
        let cur_hy = price_to_hy(self.price).round() as i32;
        for gx in (p_hx0..=(p_hx0 + p_hdw)).step_by(4) {
            canvas.fill_rect_hd(gx, cur_hy, 2, 1, scale_rgb(COL_GOLD_HI, 0.78));
        }
        let ax_x = (st.x0 + st.w).saturating_sub(axis_cells);
        let cur_r = (cur_hy / 2).clamp(st.y0 as i32 + 1, (st.y0 + st.h) as i32 - 1) as usize;
        canvas.put_pill(
            ax_x.saturating_sub(1),
            cur_r,
            &format!("${}", fmt_num(self.price.round() as i64)),
            self.th.bg,
            COL_GOLD_HI,
            true,
        );

        // 9. POSITION ENTRY LINE + PULSING LIVE LIQUIDATION DANGER LINE!
        if let Some(pos) = self.pos {
            let ey = price_to_hy(pos.entry).round() as i32;
            for gx in (p_hx0..p_hx0 + p_hdw).step_by(6) {
                canvas.fill_rect_hd(gx, ey, 4, 1, COL_CYAN_HI);
            }
            let r_hi = ((st.y0 + st.h) as i32 - 1).max(bar_r as i32 + 1);
            let er = (ey / 2).clamp(bar_r as i32 + 1, r_hi) as usize;
            canvas.put_pill(
                st.x0 + 2,
                er,
                &format!("ВХОД ${}", fmt_num(pos.entry.round() as i64)),
                self.th.bg,
                self.th.accent2,
                true,
            );

            let ly = price_to_hy(pos.liq).round() as i32;
            let pulse = 0.5 + 0.5 * (self.t * 8.0).sin();
            let liq_col = lerp_rgb(COL_RUBY_MID, COL_RUBY_HI, pulse);
            // Red danger wash ribbon on the liquidation side!
            let danger_y = if pos.is_long { ly } else { (ly - 4).max(p_hy0) };
            canvas.fill_rect_alpha_hd(p_hx0, danger_y, p_hdw, 4, COL_RUBY_MID, 0.22 + pulse * 0.14);
            canvas.aa_line_hd(p_hx0 as f32, ly as f32, (p_hx0 + p_hdw) as f32, ly as f32, liq_col, 0.95);
            let lr = (ly / 2).clamp(bar_r as i32 + 1, r_hi) as usize;
            canvas.put_pill(
                st.x0 + 2,
                lr,
                &format!("ЛИКВ. ${}", fmt_num(pos.liq.round() as i64)),
                self.th.bg,
                liq_col,
                true,
            );
        }

        // 10. HUGE BigFont LIVE PNL OR PRICE WITH SUBTLE BACKING!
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
                "Маржа: {} ([1-4]) · Плечо: ×{} ([←/→]) · [↑] LONG · [↓] SHORT",
                fmt_rub(self.margin),
                self.leverage()
            );
            (s, COL_GOLD_HI, self.th.accent, sub)
        };

        let p_w_cells = (p_hdw / 2).max(16);
        let (sx, sy) = pick_big_scale(p_w_cells - 14, p_hdh / 3, &big_txt, 3, 2);
        let big_y = p_hy0 + 3;
        draw_big_centered(canvas, (p_hx0 + p_hdw / 2) / 2, big_y, &big_txt, sx, sy, top_c, bot_c, true);
        let sub_r = ((big_y + 7 * sy + 3) / 2)
            .clamp(st.y0 as i32 + 1, ((st.y0 + st.h).saturating_sub(2) as i32).max(st.y0 as i32 + 1))
            as usize;
        canvas.put_text_centered(
            (p_hx0 / 2).max(0) as usize,
            p_w_cells as usize,
            sub_r,
            &sub_txt,
            self.th.text,
            Some(lerp_rgb(chart_top, self.th.panel, 0.7)),
            true,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.pos.is_some() {
            vec![
                ActionBtn::primary(
                    "Space",
                    "ЗАКРЫТЬ ПОЗИЦИЮ",
                    if pnl >= 0 { self.th.good } else { self.th.warn },
                ),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else {
            vec![
                ActionBtn::primary("↑", "LONG ▲", self.th.good),
                ActionBtn::primary("↓", "SHORT ▼", self.th.bad),
                ActionBtn::normal("←/→", "Плечо ×2..50", self.th.accent),
                ActionBtn::normal("1-4", "Маржа", self.th.accent2),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "DEGEN TICK · PRO HD",
                "Торгуй фьючерсами с плечом ×2–×50 на HD-графике свечей с EMA и объёмами!",
                &[
                    ("LONG ▲", self.th.good, "Ставка на рост цены ([↑])"),
                    ("SHORT ▼", self.th.bad, "Ставка на падение цены ([↓])"),
                    ("EMA/ЛИКВ", COL_CYAN_HI, "Трендовые EMA9/21, объёмы и линия ликвидации"),
                ],
                &[
                    ("↑ / ↓", "Открыть LONG или SHORT"),
                    ("Space", "ЗАКРЫТЬ позицию и зафиксировать PnL"),
                    ("← / →", "Выбор плеча (×2 / ×5 / ×10 / ×25 / ×50)"),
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
                "ПРАВИЛА: DEGEN TICK",
                &[
                    "• Наблюдай за HD-свечами, объёмами и линиями EMA-9 (бирюз.) / EMA-21 (фиол.).",
                    "• Выбирай плечо [←/→] (×2..×50) и маржу [1-4], затем [↑] LONG или [↓] SHORT.",
                    "• Крупные цифры показывают живой PnL; нажми [Space], чтобы зафиксировать прибыль.",
                    "• Если цена коснётся пульсирующей красной линии ЛИКВ. — маржа сгорит!",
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
