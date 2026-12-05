//! Degen Tick — Razor-sharp 32/64-bit HD Japanese Candlestick Trading Terminal,
//! vertical-gradient candles with crisp 1px HD wicks, glowing EMA-9 / EMA-21 trendlines (`aa_line_hd`),
//! translucent volume histogram, pulsing liquidation danger zone & PnL glow,
//! Long/Short execution, and Leverage ×2 / ×5 / ×10 / ×25 / ×50.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::mesh_box;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, Camera3D, GlyphInstance, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, emit_bottom_dock, emit_hud_banner, emit_hud_modal,
    emit_world_line, fmt_money, fmt_rub, fmt_signed_money, fmt_signed_rub, handle_zoom_key,
    pick_big_scale, step_zoom, StageRect, BET_STEPS, COL_CYAN_HI, COL_EMERALD_HI, COL_EMERALD_LO,
    COL_EMERALD_MID, COL_GOLD_HI, COL_RUBY_HI, COL_RUBY_LO, COL_RUBY_MID, START_BANK,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
    lang: Lang,
    cam_zoom: f32,
    cam_target_zoom: f32,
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
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl DegenTick {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("obsidian")],
            lang: Lang::Ru,
            cam_zoom: 1.0,
            cam_target_zoom: 1.0,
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
            particles3d: ParticlePool3D::new(),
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(4.2, 2.4, 0.0), 30, COL_EMERALD_HI);
        } else {
            sfx.play(SfxKind::Hit);
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(4.2, 2.0, 0.0), 16, COL_RUBY_HI);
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
        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(3.8, 1.8, 0.0), 42, COL_RUBY_HI);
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                self.on_key(Key::Up, sfx);
            }
            HitAction::Custom(2) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                }
                self.on_key(Key::Down, sfx);
            }
            HitAction::Custom(3) => self.on_key(Key::Space, sfx),
            HitAction::Custom(4) => self.on_key(Key::Left, sfx),
            HitAction::Custom(5) => self.on_key(Key::Right, sfx),
            HitAction::Custom(6) => self.on_key(Key::Action, sfx),
            HitAction::Custom(id) if (10..15).contains(&id) => {
                if self.pos.is_none() {
                    self.lev_idx = (id - 10) as usize;
                    sfx.play(SfxKind::Select);
                }
            }
            HitAction::Custom(id) if (20..24).contains(&id) => {
                if self.pos.is_none() {
                    let cand = MARGIN_PRESETS[(id - 20) as usize];
                    self.margin = clamp_bet(cand, self.bank);
                    sfx.play(SfxKind::Chip);
                }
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
        step_zoom(&mut self.cam_zoom, self.cam_target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let lang = self.lang;
        let broke = self.pos.is_none() && self.bank < BET_STEPS[0];
        let pnl = self.current_pnl();

        // 1. Isometric Holographic Trading Terminal Camera & Lighting
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.34;
        cam.pitch = 0.38;
        cam.unit_px = 46.0;
        cam.target = Vec3::new(0.0, 2.0, 0.0);
        cam.zoom = self.cam_zoom;
        cam.target_zoom = self.cam_target_zoom;
        if self.shake_t > 0.0 {
            let amp = 9.0 * (self.shake_t / 0.38);
            cam.shake = Vec2::new((self.t * 78.0).sin() * amp, (self.t * 62.0).cos() * amp * 0.6);
        }
        scene.camera = cam;

        scene.light_rig.key_dir = Vec3::new(-0.55, 0.72, 0.42).normalize();
        scene.light_rig.key_color = rgb(198, 224, 248);
        scene.light_rig.key_intensity = 0.85;
        scene.light_rig.ambient_color = rgb(44, 58, 86);
        scene.light_rig.ambient_intensity = 0.28;

        // Visible 24-candle slice
        let vis_count = 24usize.min(self.candles.len());
        let vis = &self.candles[self.candles.len().saturating_sub(vis_count)..];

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
        let pad = ((hi_p - lo_p) * 0.14).max(160.0);
        lo_p -= pad;
        hi_p += pad;
        let span = (hi_p - lo_p).max(1.0);
        let price_to_y = |pr: f64| -> f32 {
            let f = ((pr - lo_p) / span).clamp(0.0, 1.0) as f32;
            0.35 + f * 4.6
        };

        let cur_y = price_to_y(self.price);
        let tip_x = -5.75 + (vis.len().saturating_sub(1) as f32) * 0.50;

        // Dynamic lights: live price beacon + PnL/liquidation glow
        let price_glow_col = if let Some(_) = self.pos {
            if pnl >= 0 { COL_EMERALD_HI } else { COL_RUBY_HI }
        } else {
            COL_GOLD_HI
        };
        scene.add_light(PointLight {
            pos: Vec3::new(tip_x, cur_y + 0.5, 0.6),
            color: price_glow_col,
            radius: 7.0,
            intensity: 1.75,
        });
        scene.emit_world_glow(Vec3::new(tip_x, cur_y, 0.0), 1.9, price_glow_col, 0.34);

        if let Some(pos) = self.pos {
            let ly = price_to_y(pos.liq);
            let pulse = 0.65 + 0.35 * (self.t * 8.0).sin().abs();
            scene.add_light(PointLight {
                pos: Vec3::new(0.0, ly, 0.4),
                color: COL_RUBY_HI,
                radius: 8.5,
                intensity: 1.45 * pulse,
            });
            scene.emit_world_glow(Vec3::new(0.0, ly, 0.0), 3.4, COL_RUBY_HI, 0.22 * pulse);
        }
        if self.liq_flash_t > 0.0 {
            scene.emit_world_glow(Vec3::new(0.0, 2.2, 0.0), 5.0, COL_RUBY_HI, self.liq_flash_t * 0.45);
        }

        // Cast floor shadows from recent candlestick pillars
        for (i, _) in vis.iter().enumerate().step_by(2) {
            let cx = -5.75 + i as f32 * 0.50;
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(cx, 0.0, 0.0),
                radius: 0.38,
                height: 2.0,
            });
        }

        // 2. Dark Cyber Grid Floor
        World3D::floor_grid(scene, 11, 5, 0.64, rgb(42, 56, 86), MaterialRamp::Stone);

        // 3. 3D Glowing Holographic Candlestick Pillars (`mesh_box` emerald / crimson) + Wicks!
        for (i, c) in vis.iter().enumerate() {
            let cx = -5.75 + i as f32 * 0.50;
            let bull = c.close >= c.open;
            let col = if bull { COL_EMERALD_HI } else { COL_RUBY_HI };
            let y_hi = price_to_y(c.high);
            let y_lo = price_to_y(c.low);
            let y_o = price_to_y(c.open);
            let y_c = price_to_y(c.close);
            let body_lo = y_o.min(y_c);
            let body_hi = y_o.max(y_c);
            let body_h = (body_hi - body_lo).max(0.22);
            let body_mid = (body_lo + body_hi) * 0.5;

            let pillar = mesh_box(0.32, body_h, 0.32, 2, col, MaterialRamp::Emissive, 0.62);
            scene.emit_mesh(&pillar, Vec3::new(cx, body_mid, 0.0), 0.0, 1.0, 0.62, None);

            // Crisp 3D wick
            if y_hi - y_lo > 0.15 {
                emit_world_line(
                    scene,
                    Vec3::new(cx, y_lo, 0.0),
                    Vec3::new(cx, y_hi, 0.0),
                    4,
                    lerp_rgb(col, rgb(255, 255, 255), 0.35),
                    b'|',
                    0.50,
                );
            }
        }

        // 4. Floating 3D Holographic EMA-9 & EMA-21 Trend Ribbons
        if vis.len() >= 2 {
            let k9 = 2.0 / 10.0;
            let k21 = 2.0 / 22.0;
            let mut ema9 = vis[0].close;
            let mut ema21 = vis[0].close;
            let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
            for (i, c) in vis.iter().enumerate() {
                ema9 = c.close * k9 + ema9 * (1.0 - k9);
                ema21 = c.close * k21 + ema21 * (1.0 - k21);
                let cx = -5.75 + i as f32 * 0.50;
                let p9 = Vec3::new(cx, price_to_y(ema9), 0.45);
                let (sx9, sy9, d9) = scene.camera.project(p9, scene.view_w, scene.view_h);
                scene.emit_glyph(GlyphInstance {
                    sx: sx9,
                    sy: sy9,
                    depth: d9 + 0.08,
                    scale: (unit * 0.28).clamp(6.0, 18.0),
                    rotation: 0.0,
                    ch: b'*',
                    color: COL_CYAN_HI,
                    alpha: 245,
                });
                let p21 = Vec3::new(cx, price_to_y(ema21), -0.45);
                let (sx21, sy21, d21) = scene.camera.project(p21, scene.view_w, scene.view_h);
                scene.emit_glyph(GlyphInstance {
                    sx: sx21,
                    sy: sy21,
                    depth: d21 + 0.04,
                    scale: (unit * 0.25).clamp(5.0, 16.0),
                    rotation: 0.0,
                    ch: b'~',
                    color: rgb(186, 134, 248),
                    alpha: 215,
                });
            }
        }

        // 5. Glowing Entry Plane & Pulsing Crimson Liquidation Laser Plane!
        emit_world_line(
            scene,
            Vec3::new(-6.0, cur_y, 0.0),
            Vec3::new(6.0, cur_y, 0.0),
            24,
            scale_rgb(COL_GOLD_HI, 0.8),
            b'.',
            0.52,
        );
        if let Some(pos) = self.pos {
            let ey = price_to_y(pos.entry);
            emit_world_line(scene, Vec3::new(-6.0, ey, 0.25), Vec3::new(6.0, ey, 0.25), 26, COL_CYAN_HI, b'-', 0.62);

            let ly = price_to_y(pos.liq);
            let pulse = 0.5 + 0.5 * (self.t * 8.0).sin();
            let liq_col = lerp_rgb(COL_RUBY_MID, COL_RUBY_HI, pulse);
            for gz in [-1, 0, 1] {
                for gx in -6..=6 {
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(gx as f32 * 0.96, ly, gz as f32 * 0.72),
                        normal: Vec3::UP,
                        base_color: liq_col,
                        ramp: MaterialRamp::Emissive,
                        emissive: 0.88,
                        glyph_override: Some(if gz == 0 { b'=' } else { b'-' }),
                        scale_mul: 0.80,
                    });
                }
            }
        }

        self.particles3d.render(scene);

        // 6. Crisp Bilingual Trading Terminal HUD
        CardHud::top_bar(
            scene,
            self.th,
            "DEGEN 100X // BTC/USDT 3D",
            format!(
                "{}: {}  │  {}: {}  │  {}: ×{}",
                tr(lang, "Банк", "Bank"),
                fmt_money(lang, self.bank),
                tr(lang, "Маржа", "Margin"),
                fmt_money(lang, self.margin),
                tr(lang, "Плечо", "Lev"),
                self.leverage(),
            ),
            format!("{}: {}", tr(lang, "Рекорд", "Best"), fmt_money(lang, self.best)),
        );

        let (banner_txt, banner_col) = if !self.started {
            (
                tr(
                    lang,
                    "ГОЛОГРАФИЧЕСКИЙ 3D-ГРАФИК СВЕЧЕЙ — ОТКРЫВАЙ LONG ▲ ИЛИ SHORT ▼!",
                    "HOLOGRAPHIC 3D CANDLESTICK CHART — OPEN LONG ▲ OR SHORT ▼!",
                ),
                self.th.accent,
            )
        } else if broke {
            (
                tr(
                    lang,
                    "ПОЛНАЯ ЛИКВИДАЦИЯ — ЖМИ ПОПОЛНИТЬ [R] ДЛЯ НОВЫХ 1 000 ₽!",
                    "ACCOUNT LIQUIDATED — CLICK REFILL [R] FOR FREE $1,000!",
                ),
                self.th.warn,
            )
        } else if let Some(pos) = self.pos {
            if pnl >= 0 {
                (
                    if pos.is_long {
                        tr(lang, "LONG ▲ В ПЛЮСЕ! ЖМИ ЗАКРЫТЬ [SPACE] ЧТОБЫ ЗАБРАТЬ ПРИБЫЛЬ!", "LONG ▲ IN PROFIT! CLICK CLOSE [SPACE] TO LOCK GAINS!")
                    } else {
                        tr(lang, "SHORT ▼ В ПЛЮСЕ! ЖМИ ЗАКРЫТЬ [SPACE] ЧТОБЫ ЗАБРАТЬ ПРИБЫЛЬ!", "SHORT ▼ IN PROFIT! CLICK CLOSE [SPACE] TO LOCK GAINS!")
                    },
                    self.th.good,
                )
            } else {
                (
                    tr(
                        lang,
                        "В ПРОСАДКЕ — СЛЕДИ ЗА КРАСНОЙ ЛАЗЕРНОЙ ПЛОСКОСТЬЮ ЛИКВИДАЦИИ!",
                        "UNDERWATER — WATCH THE PULSING CRIMSON LIQUIDATION LASER PLANE!",
                    ),
                    self.th.bad,
                )
            }
        } else {
            (
                tr(
                    lang,
                    "ВЫБЕРИ ПЛЕЧО (×2..×50), МАРЖУ И ОТКРЫВАЙ LONG ▲ ИЛИ SHORT ▼",
                    "PICK LEVERAGE (×2..×50) & MARGIN, THEN OPEN LONG ▲ OR SHORT ▼",
                ),
                self.th.accent2,
            )
        };
        emit_hud_banner(scene, self.th, lang, banner_txt, banner_col);

        // Live Price / Live PnL Center-Top Box
        let (big_txt, big_col, sub_txt) = if let Some(pos) = self.pos {
            let pct = if pos.is_long {
                (self.price - pos.entry) / pos.entry * pos.leverage as f64 * 100.0
            } else {
                (pos.entry - self.price) / pos.entry * pos.leverage as f64 * 100.0
            };
            (
                fmt_signed_money(lang, pnl),
                if pnl >= 0 { COL_EMERALD_HI } else { COL_RUBY_HI },
                format!(
                    "{} ×{} · ROE {:+.1}% · {}: ${} · {}: ${}",
                    if pos.is_long { "LONG ▲" } else { "SHORT ▼" },
                    pos.leverage,
                    pct,
                    tr(lang, "Вход", "Entry"),
                    fmt_num(pos.entry.round() as i64),
                    tr(lang, "Ликв", "Liq"),
                    fmt_num(pos.liq.round() as i64),
                ),
            )
        } else {
            (
                format!("${}", fmt_num(self.price.round() as i64)),
                COL_GOLD_HI,
                format!(
                    "BTC/USDT · {}: {} · {}: ×{}",
                    tr(lang, "Маржа", "Margin"),
                    fmt_money(lang, self.margin),
                    tr(lang, "Плечо", "Leverage"),
                    self.leverage(),
                ),
            )
        };
        scene.hud_box(HudBox {
            x: 0.30,
            y: 0.142,
            w: 0.40,
            h: 0.118,
            bg: self.th.panel,
            border: Some(big_col),
            alpha: 0.86,
            radius: 7.0,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.180,
            text: big_txt,
            color: big_col,
            size: 24.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.232,
            text: sub_txt,
            color: self.th.text,
            size: 11.8,
            bold: false,
            align: HudAlign::Center,
        });

        // Clickable Leverage Selector Pills (upper-left) & Margin Presets (upper-right)
        if self.pos.is_none() {
            for (i, &lv) in LEVERAGES.iter().enumerate() {
                scene.hud_button(
                    0.018 + i as f32 * 0.054,
                    0.146,
                    0.050,
                    0.042,
                    format!("×{}", lv),
                    HitAction::Custom(10 + i as u32),
                    self.th.accent,
                    i == self.lev_idx,
                );
            }
            for (i, &mp) in MARGIN_PRESETS.iter().enumerate() {
                scene.hud_button(
                    0.715 + i as f32 * 0.068,
                    0.146,
                    0.064,
                    0.042,
                    fmt_money(lang, mp),
                    HitAction::Custom(20 + i as u32),
                    self.th.accent2,
                    self.margin == mp,
                );
            }
        }

        // Bottom clickable action dock
        let dock: Vec<(String, HitAction, Rgb, bool)> = if broke {
            vec![(
                tr(lang, "Пополнить 1 000 ₽ [R]", "Refill $1,000 [R]").to_string(),
                HitAction::Key(Key::Restart),
                self.th.gold,
                true,
            )]
        } else if self.pos.is_some() {
            vec![
                (
                    format!("{} ({}) [Space]", tr(lang, "ЗАКРЫТЬ", "CLOSE"), fmt_signed_money(lang, pnl)),
                    HitAction::Custom(3),
                    if pnl >= 0 { self.th.good } else { self.th.warn },
                    true,
                ),
                (tr(lang, "Правила [?]", "Rules [?]").to_string(), HitAction::Key(Key::Help), self.th.muted, false),
            ]
        } else {
            vec![
                (tr(lang, "LONG ▲ [↑]", "LONG ▲ [↑]").to_string(), HitAction::Custom(1), self.th.good, true),
                (tr(lang, "SHORT ▼ [↓]", "SHORT ▼ [↓]").to_string(), HitAction::Custom(2), self.th.bad, true),
                (tr(lang, "Плечо -", "Lev -").to_string(), HitAction::Custom(4), self.th.accent, false),
                (tr(lang, "Плечо +", "Lev +").to_string(), HitAction::Custom(5), self.th.accent, false),
                (
                    format!("{}: {}", tr(lang, "Маржа", "Margin"), fmt_money(lang, self.margin)),
                    HitAction::Custom(6),
                    self.th.accent2,
                    false,
                ),
            ]
        };
        emit_bottom_dock(scene, &dock);

        if !self.started {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                "DEGEN 100X // 3D TERMINAL",
                tr(
                    lang,
                    "Фьючерсы BTC/USDT на 3D-свечах с плечом ×2..×50 и лазером ликвидации!",
                    "Leveraged BTC/USDT 3D candlestick trading (×2..×50) with live liquidation plane!",
                ),
                &[
                    tr(lang, "• [↑] / LONG ▲ — ставка на рост, [↓] / SHORT ▼ — на падение", "• [↑] / LONG ▲ — bet up, [↓] / SHORT ▼ — bet down"),
                    tr(lang, "• [Space] / ЗАКРЫТЬ — зафиксировать PnL в любой момент", "• [Space] / CLOSE — lock in profit or cut loss anytime"),
                    tr(lang, "• Красная лазерная плоскость — уровень ликвидации маржи!", "• Pulsing crimson laser plane marks instant liquidation!"),
                ],
                tr(lang, "НАЧАТЬ ТОРГИ [Space]", "START TRADING [Space]"),
                HitAction::Key(Key::Space),
                COL_GOLD_HI,
            );
        } else if broke {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПОЛНАЯ ЛИКВИДАЦИЯ", "LIQUIDATED"),
                tr(lang, "На депозите не осталось маржи.", "No margin remaining."),
                &[tr(lang, "• Бесплатное пополнение на 1 000 ₽ в один клик!", "• Instant free $1,000 deposit refill!")],
                tr(lang, "ПОПОЛНИТЬ [R]", "REFILL [R]"),
                HitAction::Key(Key::Restart),
                self.th.gold,
            );
        } else if self.show_help {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПРАВИЛА: DEGEN 100X", "RULES: DEGEN 100X"),
                tr(lang, "3D-свечи · EMA-9 / EMA-21 · Плечо ×2..×50", "3D Candles · EMA-9 / EMA-21 · Leverage ×2..×50"),
                &[
                    tr(lang, "• [↑] LONG ▲ · [↓] SHORT ▼ · [Space] ЗАКРЫТЬ позицию.", "• [↑] LONG ▲ · [↓] SHORT ▼ · [Space] CLOSE position."),
                    tr(lang, "• [←/→] — плечо, [1-4 / Z] — размер маржи.", "• [←/→] — leverage, [1-4 / Z] — margin size."),
                    tr(lang, "• [+/-] — зум 3D камеры.", "• [+/-] — zoom 3D camera."),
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

pub fn create_degen_tick(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DegenTick::new(w, h))
}
