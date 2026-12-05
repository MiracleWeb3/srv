//! Scratch Ticket — 32/64-bit HD Metallic Silver-Gold Brushed Foil Lottery Ticket 3×3,
//! animated glowing 3D gold coin scraper cursor, `draw_hd_icon` ("diamond", "crown", "chest", "coin")
//! plus faceted Star & 4-leaf Clover prizes revealed with sparkle bursts and Match-3 jackpots!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_sphere};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, draw_bevel_tile_hd, draw_star_glint_hd, emit_3d_ring,
    emit_bottom_dock, emit_hud_banner, emit_hud_modal, fmt_money, fmt_rub, fmt_signed_money,
    fmt_signed_rub, handle_zoom_key, push_world_hit, step_zoom, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_LO, COL_GOLD_MID, COL_SILVER_HI,
    COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;

const TICKET_PRICES: &[i64] = &[25, 50, 100, 250];

#[derive(Clone, Copy)]
struct PrizeInfo {
    name: &'static str,
    name_en: &'static str,
    icon_kind: &'static str,
    mult: f64,
    color: Rgb,
}

const PRIZES: [PrizeInfo; 6] = [
    PrizeInfo { name: "АЛМАЗ", name_en: "DIAMOND", icon_kind: "diamond", mult: 50.0, color: COL_CYAN_HI },
    PrizeInfo { name: "КОРОНА", name_en: "CROWN", icon_kind: "crown", mult: 20.0, color: COL_GOLD_HI },
    PrizeInfo { name: "СУНДУК", name_en: "CHEST", icon_kind: "chest", mult: 10.0, color: rgb(246, 176, 86) },
    PrizeInfo { name: "ЗВЕЗДА", name_en: "STAR", icon_kind: "star", mult: 5.0, color: rgb(252, 232, 118) },
    PrizeInfo { name: "КЛЕВЕР", name_en: "CLOVER", icon_kind: "clover", mult: 2.5, color: COL_EMERALD_HI },
    PrizeInfo { name: "МОНЕТА", name_en: "COIN", icon_kind: "coin", mult: 1.5, color: COL_GOLD_MID },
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
    lang: Lang,
    cam_zoom: f32,
    cam_target_zoom: f32,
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
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl ScratchTicket {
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
            particles3d: ParticlePool3D::new(),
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
        self.particles3d.clear();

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
        let p3 = Self::cell_pos_3d(idx).add(Vec3::new(0.0, 0.45, 0.0));
        self.particles3d.spawn_sparks(&mut self.rng, p3, 20, COL_GOLD_HI);
        self.particles3d.spawn_sparks(&mut self.rng, p3, 12, PRIZES[self.symbols[idx]].color);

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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.0, 0.0), 42, COL_GOLD_HI);
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.0, 0.0), 22, p.color);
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

    fn cell_pos_3d(idx: usize) -> Vec3 {
        let c = (idx % 3) as f32 - 1.0;
        let r = (idx / 3) as f32 - 1.0;
        Vec3::new(c * 2.05, 0.16, r * 1.62)
    }

    fn prize_name(&self, idx: usize) -> &'static str {
        match self.lang {
            Lang::Ru => PRIZES[idx].name,
            Lang::En => PRIZES[idx].name_en,
        }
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Cell(col, row) if (0..3).contains(&col) && (0..3).contains(&row) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                    self.generate_ticket(true);
                }
                let broke = (self.settled || !self.ticket_bought) && self.bank < BET_STEPS[0];
                if broke {
                    self.refill(sfx);
                    return;
                }
                if self.settled {
                    self.generate_ticket(true);
                    sfx.play(SfxKind::Confirm);
                    return;
                }
                self.cursor = (row as usize) * 3 + (col as usize);
                self.scratch_cell(self.cursor, sfx);
            }
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => {
                if !self.started {
                    self.started = true;
                    self.ever_played = true;
                    self.generate_ticket(true);
                }
                self.on_key(Key::Alt, sfx);
            }
            HitAction::Custom(3) => self.on_key(Key::Action, sfx),
            HitAction::Custom(id) if (10..14).contains(&id) => {
                self.on_key(Key::Digit((id - 9) as u8), sfx);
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
        step_zoom(&mut self.cam_zoom, self.cam_target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let lang = self.lang;
        let broke = (self.settled || !self.ticket_bought) && self.bank < BET_STEPS[0];

        // 1. 3D Tilted Metallic Gold/Holographic Scratch Ticket Table
        Table3D::setup(
            scene,
            self.th,
            rgb(30, 34, 52),
            COL_GOLD_MID,
            COL_GOLD_HI,
            7,
            6,
        );
        scene.camera.pitch = 0.84;
        scene.camera.yaw = 0.08 * (self.t * 0.5).sin();
        scene.camera.target = Vec3::new(0.0, 0.12, 0.0);
        scene.camera.unit_px = 52.0;
        scene.camera.zoom = self.cam_zoom;
        scene.camera.target_zoom = self.cam_target_zoom;

        // Sweeping holographic sheen light gliding diagonally across the foil ticket!
        let sheen_x = (self.t * 1.4).sin() * 4.2;
        let sheen_z = (self.t * 0.9).cos() * 2.8;
        scene.add_light(PointLight {
            pos: Vec3::new(sheen_x, 2.2, sheen_z),
            color: COL_CYAN_HI,
            radius: 6.5,
            intensity: 1.35,
        });
        scene.emit_world_glow(Vec3::new(sheen_x, 0.35, sheen_z), 2.1, COL_CYAN_HI, 0.22);

        // Cursor coin dynamic glow + tile shadows
        let cur_p = Self::cell_pos_3d(self.cursor);
        if !self.settled {
            scene.add_light(PointLight {
                pos: cur_p.add(Vec3::new(0.0, 1.35, 0.0)),
                color: COL_GOLD_HI,
                radius: 3.8,
                intensity: 1.65,
            });
        }
        for idx in 0..9 {
            let p = Self::cell_pos_3d(idx);
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(p.x, 0.0, p.z),
                radius: 0.85,
                height: if self.foil_amt[idx] > 0.2 { 0.80 } else { 0.45 },
            });
            if self.win_sym == Some(self.symbols[idx]) {
                scene.add_light(PointLight {
                    pos: p.add(Vec3::new(0.0, 1.1, 0.0)),
                    color: COL_GOLD_HI,
                    radius: 3.4,
                    intensity: 1.5,
                });
            }
        }

        // Gilded ornamental ticket corner pillars
        let corner_gem = mesh_box(0.36, 0.45, 0.36, 2, COL_GOLD_HI, MaterialRamp::Metal, 0.45);
        for &(cx, cz) in &[(-4.0f32, -3.4f32), (4.0, -3.4), (-4.0, 3.4), (4.0, 3.4)] {
            scene.emit_mesh(&corner_gem, Vec3::new(cx, 0.28, cz), self.t * 0.8, 1.0, 0.68, None);
            scene.emit_world_glow(Vec3::new(cx, 0.45, cz), 0.85, COL_GOLD_HI, 0.22);
        }

        // 2. 3×3 Raised Metallic Foil Tiles (`mesh_box`) & Revealed 3D Prize Sculptures!
        for idx in 0..9 {
            let col = idx % 3;
            let row = idx / 3;
            let p = Self::cell_pos_3d(idx);
            let is_cur = idx == self.cursor && !self.settled;
            let sym = self.symbols[idx];
            let pinfo = PRIZES[sym];
            let is_win = self.win_sym == Some(sym);
            let foil = self.foil_amt[idx];

            if foil > 0.08 {
                let lift = if is_cur { 0.14 } else { 0.0 };
                let foil_h = (0.38 * foil).max(0.08);
                let shimmer = 0.5 + 0.5 * (self.t * 3.8 + idx as f32 * 0.9).sin();
                let foil_col = if is_cur {
                    lerp_rgb(COL_SILVER_HI, COL_GOLD_HI, 0.45 + 0.35 * shimmer)
                } else {
                    lerp_rgb(COL_SILVER_MID, rgb(228, 212, 162), 0.35 + 0.35 * shimmer)
                };
                let tile = mesh_box(1.56, foil_h, 1.24, 3, foil_col, MaterialRamp::Metal, if is_cur { 0.40 } else { 0.24 });
                scene.emit_mesh(&tile, p.add(Vec3::new(0.0, foil_h * 0.5 + lift, 0.0)), 0.0, 1.0, 0.72, None);
                if is_cur {
                    scene.emit_world_glow(p.add(Vec3::new(0.0, 0.42, 0.0)), 1.35, COL_GOLD_HI, 0.32);
                }
            } else {
                // Revealed glowing prize chamber + 3D prize sculpture!
                let pad_col = if is_win { rgb(118, 92, 34) } else { rgb(44, 52, 74) };
                let pad = mesh_box(1.50, 0.12, 1.20, 2, pad_col, MaterialRamp::Stone, if is_win { 0.45 } else { 0.16 });
                scene.emit_mesh(&pad, p.add(Vec3::new(0.0, 0.06, 0.0)), 0.0, 1.0, 0.68, None);

                let bob = if is_win { (self.t * 5.2 + idx as f32).sin() * 0.14 } else { (self.t * 2.4 + idx as f32).sin() * 0.05 };
                let spin = self.t * if is_win { 2.6 } else { 1.1 } + idx as f32 * 0.6;
                let prize_p = p.add(Vec3::new(0.0, 0.52 + bob, 0.0));
                if sym == 0 || sym == 2 {
                    let sculpt = mesh_box(0.64, 0.64, 0.64, 2, pinfo.color, MaterialRamp::Emissive, 0.85);
                    scene.emit_mesh(&sculpt, prize_p, spin, 1.0, 0.72, None);
                } else {
                    let sculpt = mesh_sphere(0.40, 26, pinfo.color, MaterialRamp::Emissive, 0.85);
                    scene.emit_mesh(&sculpt, prize_p, spin, 1.0, 0.74, None);
                }
                let sp = self.sparkle_t[idx];
                let glow_a = if is_win { 0.45 } else { 0.22 + sp * 0.35 };
                scene.emit_world_glow(prize_p, if is_win { 1.55 } else { 1.05 }, pinfo.color, glow_a);
                if is_win {
                    emit_3d_ring(scene, p.add(Vec3::new(0.0, 0.14, 0.0)), 0.78, 12, COL_GOLD_HI, b'*', 0.95);
                }

                // Crisp projected prize name & multiplier label below the revealed 3D sculpture
                let (sx, sy, _) = scene.camera.project(p.add(Vec3::new(0.0, 0.08, 0.56)), scene.view_w, scene.view_h);
                let nx = (sx / scene.view_w.max(1.0)).clamp(0.06, 0.94);
                let ny = (sy / scene.view_h.max(1.0)).clamp(0.16, 0.87);
                scene.hud_text(HudText {
                    x: nx,
                    y: ny,
                    text: format!("{} ×{:.1}", self.prize_name(sym), pinfo.mult),
                    color: pinfo.color,
                    size: 11.5,
                    bold: is_win,
                    align: HudAlign::Center,
                });
            }

            // Register normalized clickable HitRegion on every 3D scratch tile!
            push_world_hit(
                scene,
                p.add(Vec3::new(0.0, 0.28, 0.0)),
                0.86,
                0.62,
                HitAction::Cell(col as i32, row as i32),
                format!("{} #{}", tr(lang, "Стереть", "Scratch"), idx + 1),
            );
        }

        // Animated 3D Golden Scraper Coin hovering over selected tile!
        if !self.settled {
            let rub_x = (self.t * 5.2).sin() * 0.45;
            let rub_z = (self.t * 10.4).cos() * 0.18;
            let coin_p = cur_p.add(Vec3::new(rub_x, 0.88, rub_z));
            let coin = mesh_sphere(0.30, 22, COL_GOLD_HI, MaterialRamp::Metal, 0.78);
            scene.emit_mesh(&coin, coin_p, self.t * 4.5, 1.0, 0.74, None);
            scene.emit_world_glow(coin_p, 1.0, COL_GOLD_HI, 0.42);
        }

        self.particles3d.render(scene);

        // 3. Crisp Bilingual Luxury Lottery HUD
        CardHud::top_bar(
            scene,
            self.th,
            "SCRATCH LOTTO // FOIL 3D",
            format!(
                "{}: {}  │  {}: {}  │  {}: {}",
                tr(lang, "Банк", "Bank"),
                fmt_money(lang, self.bank),
                tr(lang, "Билет", "Ticket"),
                fmt_money(lang, self.price),
                tr(lang, "Джекпот", "Jackpot"),
                fmt_money(lang, self.price * 50),
            ),
            format!("{}: {}", tr(lang, "Рекорд", "Best"), fmt_money(lang, self.best)),
        );

        let (b_txt, b_col) = if !self.started {
            (
                tr(
                    lang,
                    "СТИРАЙ 3D-ФОЛЬГУ МОНЕТОЙ И СОБЕРИ 3 ОДИНАКОВЫХ ПРИЗА ДО ×50!",
                    "SCRATCH 3D METALLIC FOIL PANELS — MATCH 3 PRIZES UP TO ×50!",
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
        } else if self.settled {
            if let Some(ws) = self.win_sym {
                (
                    if lang == Lang::Ru {
                        "ВЫИГРЫШНЫЙ БИЛЕТ! 3 ПРИЗА СОВПАЛИ — ЖМИ КУПИТЬ БИЛЕТ [SPACE]!"
                    } else {
                        "WINNING TICKET! MATCH-3 JACKPOT — CLICK BUY TICKET [SPACE]!"
                    },
                    PRIZES[ws].color,
                )
            } else {
                (
                    tr(
                        lang,
                        "НЕТ 3 ОДИНАКОВЫХ — КУПИ НОВЫЙ БИЛЕТ [SPACE]!",
                        "NO MATCH-3 THIS TICKET — CLICK BUY NEW TICKET [SPACE]!",
                    ),
                    self.th.bad,
                )
            }
        } else {
            (
                tr(
                    lang,
                    "КЛИКАЙ ПО ПЛИТАМ ФОЛЬГИ ИЛИ ЖМИ ОТКРЫТЬ ВСЁ [X]!",
                    "CLICK ANY 3D FOIL TILE TO SCRATCH OR CLICK REVEAL ALL [X]!",
                ),
                self.th.accent2,
            )
        };
        emit_hud_banner(scene, self.th, lang, b_txt, b_col);

        // Prize legend strip (upper-left) & clickable Ticket Price buttons (upper-right)
        scene.hud_box(HudBox {
            x: 0.018,
            y: 0.145,
            w: 0.56,
            h: 0.044,
            bg: self.th.panel,
            border: Some(COL_GOLD_LO),
            alpha: 0.86,
            radius: 5.0,
        });
        let legend_s = if let Some(ws) = self.win_sym {
            format!(
                "★ 3× {} · {} ({}) ★",
                self.prize_name(ws),
                fmt_money(lang, self.last_payout),
                fmt_signed_money(lang, self.last_payout - self.price)
            )
        } else {
            tr(
                lang,
                "Алмаз ×50 · Корона ×20 · Сундук ×10 · Звезда ×5 · Клевер ×2.5 · Монета ×1.5",
                "Diamond ×50 · Crown ×20 · Chest ×10 · Star ×5 · Clover ×2.5 · Coin ×1.5",
            )
            .to_string()
        };
        scene.hud_text(HudText {
            x: 0.298,
            y: 0.167,
            text: legend_s,
            color: if self.win_sym.is_some() { COL_GOLD_HI } else { self.th.muted },
            size: 11.2,
            bold: self.win_sym.is_some(),
            align: HudAlign::Center,
        });

        for (i, &tp) in TICKET_PRICES.iter().enumerate() {
            scene.hud_button(
                0.70 + i as f32 * 0.072,
                0.145,
                0.066,
                0.044,
                fmt_money(lang, tp),
                HitAction::Custom(10 + i as u32),
                COL_GOLD_HI,
                self.price == tp,
            );
        }

        // Bottom clickable action dock (Scratch / Buy Ticket / Reveal All / Price / Help)
        let dock: Vec<(String, HitAction, Rgb, bool)> = if broke {
            vec![(
                tr(lang, "Пополнить 1 000 ₽ [R]", "Refill $1,000 [R]").to_string(),
                HitAction::Key(Key::Restart),
                self.th.gold,
                true,
            )]
        } else if self.settled {
            vec![
                (
                    format!("{} ({}) [Space]", tr(lang, "КУПИТЬ БИЛЕТ", "BUY TICKET"), fmt_money(lang, self.price)),
                    HitAction::Custom(1),
                    self.th.gold,
                    true,
                ),
                (tr(lang, "Цена билета [Z]", "Ticket Price [Z]").to_string(), HitAction::Custom(3), self.th.accent2, false),
                (tr(lang, "Правила [?]", "Rules [?]").to_string(), HitAction::Key(Key::Help), self.th.muted, false),
            ]
        } else {
            vec![
                (tr(lang, "СТЕРЕТЬ [Space]", "SCRATCH [Space]").to_string(), HitAction::Custom(1), self.th.gold, true),
                (tr(lang, "ОТКРЫТЬ ВСЁ [X]", "REVEAL ALL [X]").to_string(), HitAction::Custom(2), self.th.accent2, true),
                (tr(lang, "Цена [Z]", "Price [Z]").to_string(), HitAction::Custom(3), self.th.accent, false),
                (tr(lang, "Правила [?]", "Rules [?]").to_string(), HitAction::Key(Key::Help), self.th.muted, false),
            ]
        };
        emit_bottom_dock(scene, &dock);

        if !self.started {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                "SCRATCH LOTTO 3D",
                tr(
                    lang,
                    "Наклонный 3D золотой билет: стирай выпуклую фольгу и собирай 3 приза!",
                    "3D tilted holographic gold scratch ticket: peel raised foil tiles to match 3!",
                ),
                &[
                    tr(lang, "• Кликай прямо по 3D-плиткам фольги или [←→↑↓ + Space]", "• Click 3D foil tiles directly or use [Arrows + Space]"),
                    tr(lang, "• [X] / ОТКРЫТЬ ВСЁ — каскадное стирание всего билета!", "• [X] / REVEAL ALL — cascade scratch the entire ticket!"),
                    tr(lang, "• 3 Алмаза дают мгновенный джекпот ×50!", "• Match 3 Diamonds for an instant ×50 jackpot!"),
                ],
                tr(lang, "КУПИТЬ БИЛЕТ [Space]", "BUY TICKET [Space]"),
                HitAction::Key(Key::Space),
                COL_GOLD_HI,
            );
        } else if broke {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "БАНК ИСЧЕРПАН", "BANKROLL EMPTY"),
                tr(lang, "Недостаточно средств на новый билет.", "No balance left for a new ticket."),
                &[tr(lang, "• Бесплатное пополнение на 1 000 ₽!", "• Instant free $1,000 refill!")],
                tr(lang, "ПОПОЛНИТЬ [R]", "REFILL [R]"),
                HitAction::Key(Key::Restart),
                self.th.gold,
            );
        } else if self.show_help {
            emit_hud_modal(
                scene,
                self.th,
                lang,
                tr(lang, "ПРАВИЛА: SCRATCH LOTTO", "RULES: SCRATCH LOTTO"),
                tr(lang, "3×3 билет · 96.5% RTP · Match-3 до ×50", "3×3 Ticket · 96.5% RTP · Match-3 up to ×50"),
                &[
                    tr(lang, "• Кликай по плитам фольги или [←→↑↓ + Space] чтобы стереть.", "• Click foil tiles or use [Arrows + Space] to scratch."),
                    tr(lang, "• [X] — мгновенно открыть весь билет каскадом.", "• [X] — reveal all remaining panels in a cascade."),
                    tr(lang, "• [1-4 / Z] — цена следующего билета, [+/-] — зум 3D камеры.", "• [1-4 / Z] — next ticket price, [+/-] — 3D camera zoom."),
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

pub fn create_scratch_tty(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(ScratchTicket::new(w, h))
}
