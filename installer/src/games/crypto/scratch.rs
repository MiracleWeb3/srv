//! Scratch Ticket — 32/64-bit HD Metallic Silver-Gold Brushed Foil Lottery Ticket 3×3,
//! animated glowing 3D gold coin scraper cursor, `draw_hd_icon` ("diamond", "crown", "chest", "coin")
//! plus faceted Star & 4-leaf Clover prizes revealed with sparkle bursts and Match-3 jackpots!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, draw_star_glint_hd, fmt_rub, fmt_signed_rub,
    StageRect, BET_STEPS, COL_CYAN_HI, COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_LO,
    COL_GOLD_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const TICKET_PRICES: &[i64] = &[25, 50, 100, 250];

#[derive(Clone, Copy)]
struct PrizeInfo {
    name: &'static str,
    icon_kind: &'static str,
    mult: f64,
    color: Rgb,
}

const PRIZES: [PrizeInfo; 6] = [
    PrizeInfo { name: "АЛМАЗ", icon_kind: "diamond", mult: 50.0, color: COL_CYAN_HI },
    PrizeInfo { name: "КОРОНА", icon_kind: "crown", mult: 20.0, color: COL_GOLD_HI },
    PrizeInfo { name: "СУНДУК", icon_kind: "chest", mult: 10.0, color: rgb(246, 176, 86) },
    PrizeInfo { name: "ЗВЕЗДА", icon_kind: "star", mult: 5.0, color: rgb(252, 232, 118) },
    PrizeInfo { name: "КЛЕВЕР", icon_kind: "clover", mult: 2.5, color: COL_EMERALD_HI },
    PrizeInfo { name: "МОНЕТА", icon_kind: "coin", mult: 1.5, color: COL_GOLD_MID },
];

struct CardGeomHd {
    cx0: i32,
    cy0: i32,
    card_w: i32,
    card_h: i32,
    gx0: i32,
    gy0: i32,
    cell_w: i32,
    cell_h: i32,
    gap_x: i32,
    gap_y: i32,
}

pub struct ScratchTicket {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    started: bool,
    ever_played: bool,
    show_help: bool,

    bank: i64,
    best: i64,
    price: i64,

    symbols: [usize; 9],
    scratched: [bool; 9],
    foil_amt: [f32; 9],
    sparkle_t: [f32; 9],
    cursor: usize,
    ticket_bought: bool,
    settled: bool,
    win_sym: Option<usize>,
    last_payout: i64,

    reveal_all_active: bool,
    reveal_cd: f32,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl ScratchTicket {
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
            price: 100,
            symbols: [0; 9],
            scratched: [false; 9],
            foil_amt: [1.0; 9],
            sparkle_t: [0.0; 9],
            cursor: 4,
            ticket_bought: false,
            settled: false,
            win_sym: None,
            last_payout: 0,
            reveal_all_active: false,
            reveal_cd: 0.0,
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.generate_ticket(false);
        // Pre-scratch 2 demo cells behind Start Card so both foil & HD icons gleam
        g.scratched[0] = true;
        g.foil_amt[0] = 0.0;
        g.scratched[8] = true;
        g.foil_amt[8] = 0.0;
        g
    }

    /// Fair ~96.5% RTP scratch ticket generator with exciting Match-3 near-misses!
    fn generate_ticket(&mut self, charge: bool) {
        self.scratched = [false; 9];
        self.foil_amt = [1.0; 9];
        self.sparkle_t = [0.0; 9];
        self.settled = false;
        self.win_sym = None;
        self.last_payout = 0;
        self.reveal_all_active = false;
        self.reveal_cd = 0.0;
        self.price = clamp_bet(self.price, self.bank);

        if charge && self.bank >= BET_STEPS[0] {
            self.bank -= self.price;
            self.ticket_bought = true;
        } else {
            self.ticket_bought = false;
        }

        let r = self.rng.f32();
        let chosen_win = if r < 0.004 {
            Some(0)
        } else if r < 0.012 {
            Some(1)
        } else if r < 0.028 {
            Some(2)
        } else if r < 0.060 {
            Some(3)
        } else if r < 0.120 {
            Some(4)
        } else if r < 0.210 {
            Some(5)
        } else {
            None
        };

        let mut counts = [0usize; 6];
        let mut board = [0usize; 9];
        let mut idx = 0usize;

        if let Some(ws) = chosen_win {
            for _ in 0..3 {
                board[idx] = ws;
                idx += 1;
            }
            counts[ws] = 3;
        }
        while idx < 9 {
            let s = self.rng.range_usize(0, 6);
            if Some(s) == chosen_win || counts[s] >= 2 {
                continue;
            }
            board[idx] = s;
            counts[s] += 1;
            idx += 1;
        }
        self.rng.shuffle(&mut board);
        self.symbols = board;
    }

    fn card_geometry_hd(st: &StageRect) -> CardGeomHd {
        let card_h = ((st.hdh() as f32) * 0.90).round().max(20.0) as i32;
        let card_w = (((st.hdw() as f32) * 0.72).min(card_h as f32 * 3.6)).round().max(76.0) as i32;
        let cx0 = st.hcx() - card_w / 2;
        let cy0 = st.hcy() - card_h / 2;

        let hdr_px = if card_h >= 60 { 10 } else { 6 };
        let ftr_px = if card_h >= 60 { 6 } else { 4 };
        let inner_h = (card_h - hdr_px - ftr_px - 2).max(14);
        let inner_w = (card_w - 22).max(48);
        let gap_x = if card_w >= 160 { 8 } else { 4 };
        let gap_y = if inner_h >= 34 { 3 } else { 2 };
        let cell_w = ((inner_w - gap_x * 2) / 3).max(14);
        let cell_h = ((inner_h - gap_y * 2) / 3).max(5);
        let gx0 = st.hcx() - (cell_w * 3 + gap_x * 2) / 2;
        let gy0 = cy0 + hdr_px + (inner_h - (cell_h * 3 + gap_y * 2)) / 2;

        CardGeomHd {
            cx0,
            cy0,
            card_w,
            card_h,
            gx0,
            gy0,
            cell_w,
            cell_h,
            gap_x,
            gap_y,
        }
    }

    fn scratch_cell(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.settled {
            if self.bank >= BET_STEPS[0] {
                self.generate_ticket(true);
                sfx.play(SfxKind::Confirm);
            }
            return;
        }
        if !self.ticket_bought {
            if self.bank < BET_STEPS[0] {
                return;
            }
            self.price = clamp_bet(self.price, self.bank);
            self.bank -= self.price;
            self.ticket_bought = true;
        }
        if idx >= 9 || self.scratched[idx] {
            return;
        }
        self.scratched[idx] = true;
        self.sparkle_t[idx] = 1.0;
        sfx.play(SfxKind::Card);

        let st = StageRect::compute(self.w, self.h, 2);
        let g = Self::card_geometry_hd(&st);
        let c = idx % 3;
        let r = idx / 3;
        let hx = (g.gx0 + c as i32 * (g.cell_w + g.gap_x) + g.cell_w / 2) as f32;
        let hy = (g.gy0 + r as i32 * (g.cell_h + g.gap_y) + g.cell_h / 2) as f32;
        self.particles.burst(&mut self.rng, hx * 0.5, hy, 20, 38.0, COL_GOLD_HI, COL_SILVER_HI, 18.0);
        self.particles.burst(&mut self.rng, hx * 0.5, hy, 8, 28.0, PRIZES[self.symbols[idx]].color, COL_SILVER_HI, 12.0);

        self.check_settlement(sfx);
    }

    fn check_settlement(&mut self, sfx: &mut Sfx) {
        if self.settled {
            return;
        }
        let mut counts = [0usize; 6];
        for i in 0..9 {
            if self.scratched[i] {
                counts[self.symbols[i]] += 1;
            }
        }
        let matched = counts.iter().position(|&c| c >= 3);
        let all_open = self.scratched.iter().all(|&s| s);

        if let Some(ws) = matched {
            self.win_sym = Some(ws);
            self.settled = true;
            self.reveal_all_active = false;
            self.scratched = [true; 9];
            for i in 0..9 {
                if self.symbols[i] == ws {
                    self.sparkle_t[i] = 1.5;
                }
            }
            let p = PRIZES[ws];
            let payout = (self.price as f64 * p.mult).round() as i64;
            self.last_payout = payout;
            self.bank += payout;
            if self.bank > self.best {
                self.best = self.bank;
            }
            sfx.play(SfxKind::Win);
            let st = StageRect::compute(self.w, self.h, 2);
            self.particles.burst(&mut self.rng, st.cx_px() as f32, st.cy_px() as f32, 62, 68.0, COL_GOLD_HI, p.color, 20.0);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (st.y0 + 5) as f32,
                format!("3× {}! +{} (×{:.1})", p.name, fmt_rub(payout), p.mult),
                self.th.bg,
                COL_GOLD_HI,
            );
        } else if all_open {
            self.settled = true;
            self.reveal_all_active = false;
            self.last_payout = 0;
            self.price = clamp_bet(self.price, self.bank);
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.price = 100;
        self.generate_ticket(false);
        sfx.play(SfxKind::Coin);
    }

    /// Renders each of the 6 distinct 32-bit HD lottery prize symbols!
    fn draw_prize_hd(&self, canvas: &mut PixelCanvas, kind: &str, hcx: i32, hcy: i32, r_y: f32) {
        match kind {
            "diamond" | "crown" | "chest" | "coin" => {
                draw_hd_icon(canvas, hcx, hcy, r_y, kind, self.t);
            }
            "star" => {
                // Radiant 5-point 32-bit faceted Gold Star!
                let r = r_y.clamp(3.0, 10.0);
                let rx = r * 2.0;
                let cx = hcx as f32;
                let cy = hcy as f32;
                canvas.radial_glow_hd(hcx, hcy, (rx * 1.35) as i32, (r * 1.35) as i32, COL_GOLD_HI, 0.36);
                let mut pts = [(0.0f32, 0.0f32); 10];
                for i in 0..10 {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * (std::f32::consts::TAU / 10.0);
                    let rad = if i % 2 == 0 { 1.0 } else { 0.44 };
                    pts[i] = (cx + a.cos() * rx * rad, cy + a.sin() * r * rad);
                }
                canvas.fill_poly_grad_hd(&pts, rgb(255, 248, 178), rgb(212, 146, 36), Some(HD_OUTLINE));
                canvas.fill_sphere_hd(hcx, hcy, (r * 0.28).max(1.2), rgb(255, 254, 232), rgb(255, 255, 255), COL_GOLD_HI, None);
            }
            _ => {
                // Lucky 4-leaf 32-bit Phong-shaded Emerald Clover!
                let r = r_y.clamp(3.0, 10.0);
                let rx = r * 2.0;
                let cx = hcx as f32;
                let cy = hcy as f32;
                canvas.radial_glow_hd(hcx, hcy, (rx * 1.3) as i32, (r * 1.3) as i32, COL_EMERALD_HI, 0.34);
                canvas.fill_capsule_hd(cx, cy + r * 0.15, cx - rx * 0.16, cy + r * 0.92, (r * 0.14).max(1.0), COL_EMERALD_MID, rgb(24, 92, 52), Some(HD_OUTLINE));
                let leaf_r = (r * 0.44).max(1.6);
                let offs = [
                    (-rx * 0.32, -r * 0.32),
                    (rx * 0.32, -r * 0.32),
                    (-rx * 0.32, r * 0.24),
                    (rx * 0.32, r * 0.24),
                ];
                for &(ox, oy) in &offs {
                    canvas.fill_sphere_hd(
                        (cx + ox) as i32,
                        (cy + oy) as i32,
                        leaf_r,
                        rgb(68, 206, 126),
                        rgb(220, 255, 232),
                        rgb(28, 112, 68),
                        Some(HD_OUTLINE),
                    );
                }
                canvas.fill_sphere_hd(hcx, hcy, (r * 0.18).max(1.0), COL_GOLD_HI, rgb(255, 255, 240), COL_EMERALD_MID, None);
            }
        }
    }
}

impl Game for ScratchTicket {
    fn title(&self) -> &str {
        "Scratch Ticket"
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
                self.generate_ticket(true);
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        let broke = (self.settled || !self.ticket_bought) && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            } else if self.settled {
                self.generate_ticket(true);
                sfx.play(SfxKind::Confirm);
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
                let c = self.cursor % 3;
                let r = self.cursor / 3;
                self.cursor = r * 3 + (c + 2) % 3;
                sfx.play(SfxKind::Select);
            }
            Key::Right => {
                let c = self.cursor % 3;
                let r = self.cursor / 3;
                self.cursor = r * 3 + (c + 1) % 3;
                sfx.play(SfxKind::Select);
            }
            Key::Up => {
                let c = self.cursor % 3;
                let r = self.cursor / 3;
                self.cursor = ((r + 2) % 3) * 3 + c;
                sfx.play(SfxKind::Select);
            }
            Key::Down => {
                let c = self.cursor % 3;
                let r = self.cursor / 3;
                self.cursor = ((r + 1) % 3) * 3 + c;
                sfx.play(SfxKind::Select);
            }
            Key::Space | Key::Enter => {
                if self.settled {
                    self.generate_ticket(true);
                    sfx.play(SfxKind::Confirm);
                } else {
                    self.scratch_cell(self.cursor, sfx);
                }
            }
            Key::Alt => {
                if self.settled {
                    self.generate_ticket(true);
                    sfx.play(SfxKind::Confirm);
                } else {
                    self.reveal_all_active = true;
                    self.reveal_cd = 0.0;
                }
            }
            Key::Digit(d) if (1..=4).contains(&d) => {
                if self.settled || !self.ticket_bought {
                    self.price = clamp_bet(TICKET_PRICES[(d - 1) as usize], self.bank);
                    sfx.play(SfxKind::Chip);
                }
            }
            Key::Action => {
                if self.settled || !self.ticket_bought {
                    let cur = TICKET_PRICES.iter().position(|&p| p >= self.price).unwrap_or(0);
                    let next = TICKET_PRICES[(cur + 1) % TICKET_PRICES.len()];
                    self.price = clamp_bet(next, self.bank);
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

        for i in 0..9 {
            if self.scratched[i] && self.foil_amt[i] > 0.0 {
                self.foil_amt[i] = (self.foil_amt[i] - dt * 4.4).max(0.0);
            }
            if self.sparkle_t[i] > 0.0 {
                self.sparkle_t[i] = (self.sparkle_t[i] - dt * 1.4).max(0.0);
            }
        }

        if self.started && self.reveal_all_active && !self.settled {
            self.reveal_cd -= dt;
            if self.reveal_cd <= 0.0 {
                if let Some(next_i) = (0..9).find(|&i| !self.scratched[i]) {
                    self.cursor = next_i;
                    self.scratch_cell(next_i, sfx);
                    self.reveal_cd = 0.068;
                } else {
                    self.reveal_all_active = false;
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = (self.settled || !self.ticket_bought) && self.bank < BET_STEPS[0];

        draw_top_stats(
            canvas,
            &self.th,
            "SCRATCH TICKET · ЗОЛОТОЙ БИЛЕТ HD",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Билет:", fmt_rub(self.price), self.th.accent2),
                ("Джекпот:", fmt_rub(self.price * 50), self.th.good),
                ("Рекорд:", fmt_rub(self.best), self.th.gold),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("СТИРАЙ МОНЕТОЙ СЕРЕБРИСТО-ЗОЛОТУЮ ФОЛЬГУ — НАЙДИ 3 ОДИНАКОВЫХ ПРИЗА!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if self.settled {
            if self.win_sym.is_some() {
                ("ВЫИГРЫШНЫЙ БИЛЕТ! 3 СИМВОЛА СОВПАЛИ — ЖМИ [SPACE] ДЛЯ НОВОГО!", self.th.good)
            } else {
                ("В ЭТОМ БИЛЕТЕ НЕТ 3 ОДИНАКОВЫХ — ЖМИ [SPACE] ДЛЯ НОВОГО БИЛЕТА!", self.th.bad)
            }
        } else {
            ("СТИРАЙ МОНЕТОЙ [SPACE] ИЛИ ОТКРОЙ ВЕСЬ БИЛЕТ КАСКАДОМ [X]!", self.th.accent)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let g = Self::card_geometry_hd(&st);

        // Soft studio ambient glow behind metallic luxury scratch card
        let bg_halo = if self.win_sym.is_some() { COL_GOLD_HI } else { rgb(66, 86, 134) };
        canvas.radial_glow_hd(st.hcx(), st.hcy(), g.card_w * 7 / 10, g.card_h * 7 / 10, bg_halo, 0.22);

        // Crisp drop shadow behind ticket
        canvas.fill_rect_hd(g.cx0 + 5, g.cy0 + 3, g.card_w, g.card_h, rgb(7, 8, 12));

        // 1. LUXURY METALLIC CHAMPAGNE-GOLD & OBSIDIAN TICKET BODY!
        let outer_bdr = if self.win_sym.is_some() {
            let p = 0.5 + 0.5 * (self.t * 7.0).sin();
            lerp_rgb(COL_GOLD_MID, COL_GOLD_HI, p)
        } else {
            COL_GOLD_MID
        };
        draw_bevel_tile_hd(
            canvas,
            g.cx0,
            g.cy0,
            g.card_w,
            g.card_h,
            rgb(38, 42, 58),
            rgb(20, 22, 34),
            rgb(112, 102, 74),
            rgb(10, 11, 16),
            Some(outer_bdr),
        );
        // Inner gilded ornamental hairline frame
        canvas.stroke_rect_hd(g.cx0 + 4, g.cy0 + 2, g.card_w - 8, g.card_h - 4, COL_GOLD_LO);

        // Scalloped ticket stub notches on left & right middle edges!
        let mid_hy = g.cy0 + g.card_h / 2;
        canvas.fill_ellipse_hd(g.cx0, mid_hy, 4, 3, self.th.bg);
        canvas.fill_ellipse_hd(g.cx0 + g.card_w, mid_hy, 4, 3, self.th.bg);

        // Sweeping holographic sheen gleam along top & bottom gilded rims
        let sheen = ((self.t * 74.0) as i32) % (g.card_w + 20).max(1);
        for d in -4..=4 {
            let sx = g.cx0 + sheen + d;
            if sx > g.cx0 + 2 && sx < g.cx0 + g.card_w - 2 {
                canvas.blend_hd(sx, g.cy0 + 1, COL_CYAN_HI, 0.85);
                canvas.blend_hd(sx, g.cy0 + g.card_h - 2, COL_GOLD_HI, 0.85);
            }
        }

        // Engraved ticket header & footer legend
        let hdr_r = ((g.cy0 + 2) / 2).max(st.y0 as i32) as usize;
        let hdr_title = if let Some(ws) = self.win_sym {
            format!(
                "★ ПОБЕДА! 3× {} · ВЫИГРЫШ {} ({}) ★",
                PRIZES[ws].name,
                fmt_rub(self.last_payout),
                fmt_signed_rub(self.last_payout - self.price)
            )
        } else {
            format!("★ ЗОЛОТОЙ БИЛЕТ ({}) · СОБЕРИ 3 ОДИНАКОВЫХ ★", fmt_rub(self.price))
        };
        canvas.put_text_centered(
            ((g.cx0 + 6) / 2).max(0) as usize,
            ((g.card_w - 12) / 2).max(6) as usize,
            hdr_r,
            &hdr_title,
            if self.win_sym.is_some() { self.th.good } else { COL_GOLD_HI },
            None,
            true,
        );

        let ftr_r = ((g.cy0 + g.card_h - 4) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
        let legend = "Алмаз ×50 · Корона ×20 · Сундук ×10 · Звезда ×5 · Клевер ×2.5 · Монета ×1.5";
        canvas.put_text_centered(
            ((g.cx0 + 6) / 2).max(0) as usize,
            ((g.card_w - 12) / 2).max(6) as usize,
            ftr_r,
            legend,
            self.th.muted,
            None,
            false,
        );

        // 2. DRAW 3×3 SCRATCH CELLS: HD PRIZES + METALLIC SILVER-GOLD BRUSHED FOIL + COIN SCRAPER!
        let icon_r = ((g.cell_h as f32 * 0.38).min(g.cell_w as f32 * 0.22)).clamp(3.0, 9.0);
        for idx in 0..9 {
            let c = idx % 3;
            let r = idx / 3;
            let tx = g.gx0 + (c as i32) * (g.cell_w + g.gap_x);
            let ty = g.gy0 + (r as i32) * (g.cell_h + g.gap_y);
            let icx = tx + g.cell_w / 2;
            let icy = ty + g.cell_h / 2 - if g.cell_h >= 12 { 1 } else { 0 };
            let is_cur = idx == self.cursor && !self.settled;
            let sym = self.symbols[idx];
            let pinfo = PRIZES[sym];
            let is_win_cell = self.win_sym == Some(sym);
            let foil = self.foil_amt[idx];

            // Revealed prize backing chamber
            let (rev_top, rev_bot) = if is_win_cell {
                (rgb(72, 58, 28), rgb(34, 28, 16))
            } else {
                (rgb(26, 30, 44), rgb(16, 19, 28))
            };
            canvas.fill_rect_grad_v_hd(tx, ty, g.cell_w, g.cell_h, rev_top, rev_bot);

            // Render crisp 32-bit HD prize icon underneath foil!
            if foil < 0.85 {
                let win_bob = if is_win_cell {
                    ((self.t * 6.0 + idx as f32).sin() * 1.2).round() as i32
                } else {
                    0
                };
                if is_win_cell {
                    canvas.radial_glow_hd(icx, icy, g.cell_w / 2, g.cell_h / 2, COL_GOLD_HI, 0.36);
                }
                self.draw_prize_hd(canvas, pinfo.icon_kind, icx, icy + win_bob, icon_r);

                // Sparkle bursts on freshly revealed or winning cells!
                let sp = self.sparkle_t[idx];
                if sp > 0.05 || is_win_cell {
                    let pulse = if is_win_cell {
                        0.55 + 0.45 * (self.t * 7.0 + idx as f32 * 1.4).sin().abs()
                    } else {
                        sp.min(1.0)
                    };
                    draw_star_glint_hd(canvas, tx + 6, ty + 3, 2, rgb(255, 254, 232), pulse);
                    draw_star_glint_hd(canvas, tx + g.cell_w - 7, ty + g.cell_h - 4, 2, pinfo.color, pulse * 0.9);
                }

                if g.cell_h >= 10 && foil <= 0.12 {
                    let lbl_r = ((ty + g.cell_h - 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
                    let lbl = format!("{} ×{:.1}", pinfo.name, pinfo.mult);
                    canvas.put_text_centered(
                        (tx / 2).max(0) as usize,
                        (g.cell_w / 2).max(4) as usize,
                        lbl_r,
                        &lbl,
                        pinfo.color,
                        Some(rev_bot),
                        is_win_cell,
                    );
                }
            }

            // 3. METALLIC SILVER-GOLD BRUSHED FOIL TEXTURE LAYER PEELING SMOOTHLY AWAY!
            if foil > 0.02 {
                let foil_h = ((g.cell_h as f32) * foil).round().max(1.0) as i32;
                let fy0 = ty + (g.cell_h - foil_h);
                let shimmer_phase = (self.t * 36.0) as i32;
                for dy in 0..foil_h {
                    let py = fy0 + dy;
                    // Subtle brushed horizontal metallic grain per scanline
                    let brush = ((dy * 13 + idx as i32 * 7) % 5) as f32 * 0.04;
                    let row_tint = lerp_rgb(COL_SILVER_MID, rgb(214, 196, 146), (dy as f32 / g.cell_h.max(1) as f32) * 0.45 + brush);
                    for dx in 0..g.cell_w {
                        let px = tx + dx;
                        let diag = ((dx + dy * 3 - shimmer_phase).rem_euclid(30)) as f32;
                        let shine = (1.0 - (diag - 5.0).abs() / 5.0).clamp(0.0, 1.0);
                        let micro = if ((dx * 3 + dy * 7) & 3) == 0 { 0.08 } else { 0.0 };
                        let holo = lerp_rgb(COL_GOLD_HI, COL_SILVER_HI, 0.52);
                        let col = lerp_rgb(row_tint, holo, (shine * 0.72 + micro).min(1.0));
                        canvas.set_hd(px, py, col);
                    }
                }
                // Crisp metallic curl edge when actively peeling!
                if foil < 0.98 {
                    canvas.fill_rect_hd(tx, fy0, g.cell_w, 1, COL_GOLD_HI);
                }
                if foil >= 0.94 {
                    let mid_r = ((ty + g.cell_h / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
                    canvas.put_text_centered(
                        (tx / 2).max(0) as usize,
                        (g.cell_w / 2).max(4) as usize,
                        mid_r,
                        if is_cur { "◆ СТЕРЕТЬ ◆" } else { "★ ? ★" },
                        rgb(26, 28, 40),
                        None,
                        true,
                    );
                }
            }

            // Cell border (pulsing gold on cursor or winning Match-3)
            let bdr = if is_win_cell {
                let p = 0.5 + 0.5 * (self.t * 8.0).sin();
                lerp_rgb(COL_GOLD_MID, COL_GOLD_HI, p)
            } else if is_cur {
                let p = 0.5 + 0.5 * (self.t * 6.0).sin();
                lerp_rgb(COL_CYAN_HI, COL_GOLD_HI, p)
            } else {
                scale_rgb(COL_SILVER_LO, 0.9)
            };
            canvas.stroke_rect_hd(tx, ty, g.cell_w, g.cell_h, bdr);
            if is_cur || is_win_cell {
                canvas.stroke_rect_hd(tx - 1, ty - 1, g.cell_w + 2, g.cell_h + 2, bdr);
            }

            // 4. ANIMATED GLOWING 3D GOLD COIN SCRAPER CURSOR!
            if is_cur {
                let rub_x = (self.t * 5.2).sin() * (g.cell_w as f32 * 0.24);
                let rub_y = (self.t * 10.4).cos() * 1.2;
                let coin_hx = (tx + g.cell_w - 8) as f32 + rub_x * 0.45;
                let coin_hy = (ty + 3) as f32 + rub_y;
                canvas.radial_glow_hd(coin_hx as i32, coin_hy as i32, 12, 6, COL_GOLD_HI, 0.52);
                canvas.fill_sphere_hd(
                    coin_hx as i32,
                    coin_hy as i32,
                    2.6,
                    COL_GOLD_HI,
                    rgb(255, 255, 232),
                    COL_GOLD_LO,
                    Some(HD_OUTLINE),
                );
                draw_star_glint_hd(canvas, coin_hx as i32 - 3, coin_hy as i32 - 1, 2, rgb(255, 254, 240), 0.85);
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else if self.settled {
            vec![
                ActionBtn::primary("Space", "НОВЫЙ БИЛЕТ", self.th.gold),
                ActionBtn::normal("1-4 / Z", "Цена билета", self.th.accent2),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        } else {
            vec![
                ActionBtn::primary("Space", "СТЕРЕТЬ", self.th.gold),
                ActionBtn::primary("X", "ОТКРЫТЬ ВСЁ", self.th.accent2),
                ActionBtn::normal("←→↑↓", "Монета-скребок", self.th.accent),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "SCRATCH TICKET",
                "Стирай золотой монетой серебристую фольгу и собирай 3 одинаковых приза!",
                &[
                    ("×50", COL_CYAN_HI, "3 Алмаза — моментальный джекпот ×50!"),
                    ("×20", COL_GOLD_HI, "3 Короны — ×20 · 3 Сундука — ×10 · 3 Звезды — ×5"),
                    ("X", self.th.accent2, "Стирай по одной [Space] или весь билет [X]"),
                ],
                &[
                    ("←→↑↓", "Двигать монету-скребок по клеткам"),
                    ("Space", "Стереть защитную фольгу / Новый билет"),
                    ("X", "Открыть весь билет каскадом"),
                    ("1-4 / Z", "Цена следующего билета (25..250 ₽)"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "БАНК ИСЧЕРПАН",
                "На счёте не осталось средств на новый билет.",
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
                "ПРАВИЛА: SCRATCH TICKET",
                &[
                    "• Под металлизированной серебристо-золотой фольгой скрыты 9 HD-призов.",
                    "• Двигай сияющую монету [←→↑↓] и стирай клетки по одной клавишей [Space].",
                    "• Или жми [X], чтобы эффектно стереть весь билет каскадом!",
                    "• Собери 3 одинаковых приза: Монета ×1.5, Клевер ×2.5, Звезда ×5, Сундук ×10, Корона ×20, Алмаз ×50!",
                    "• Между билетами [1-4] или [Z] выбирают цену билета (25 / 50 / 100 / 250 ₽).",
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

pub fn create_scratch_tty(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(ScratchTicket::new(w, h))
}
