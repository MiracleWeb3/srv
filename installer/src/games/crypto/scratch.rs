//! Scratch Ticket — Giant centered metallic holographic 3×3 lottery card filling 75% of screen,
//! animated shimmering silver foil scratching away to reveal huge scaled pixel-art prizes
//! (Алмаз, Корона, 777, Золото, Рубин, Монета) and Match-3 jackpot celebration!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, StageRect, BET_STEPS, COL_CYAN_HI,
    COL_CYAN_LO, COL_CYAN_MID, COL_GOLD_HI, COL_GOLD_LO, COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID,
    COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

const TICKET_PRICES: &[i64] = &[25, 50, 100, 250];

// 10×8 Pixel-art Lottery Prize Icons!
const PRIZE_DIAMOND: &[&str] = &[
    "..CCCCCC..",
    ".CWWWWWWC.",
    "CWCCCCWWWC",
    "CCCCCCCCCC",
    ".CCMMMMCC.",
    "..CMMMMC..",
    "...CMMC...",
    "....LL....",
];

const PRIZE_CROWN: &[&str] = &[
    "G...GG...G",
    "GG..GG..GG",
    "GYGGYYGGYG",
    "GGRGYYGRGG",
    "GYYYYYYYYG",
    "GGGGGGGGGG",
    ".GDDDDDDG.",
    ".GGGGGGGG.",
];

const PRIZE_SEVEN: &[&str] = &[
    "YYYYYYYYYY",
    "YRRRRRRRRY",
    "YYYY..RRY.",
    ".....RRY..",
    "....RRY...",
    "...RRY....",
    "...RRY....",
    "...YYY....",
];

const PRIZE_GOLD: &[&str] = &[
    "...GGGG...",
    "..GYYYYG..",
    ".GYYYYYYG.",
    ".GGGGGGGG.",
    "GGGG..GGGG",
    "GYYG..GYYG",
    "GDDG..GDDG",
    "GGGG..GGGG",
];

const PRIZE_RUBY: &[&str] = &[
    "...RRRR...",
    "..RHHHHR..",
    ".RHHWWWHR.",
    "RRHRRRRRRR",
    "RRRRDDDRRR",
    ".RRRDDDRR.",
    "..RRDDRR..",
    "...RRRR...",
];

const PRIZE_COIN: &[&str] = &[
    "..GGGGGG..",
    ".GYYYYYYG.",
    "GYGGGGGGYG",
    "GYGYYYYGYG",
    "GYGYYYYGYG",
    "GYGGGGGGYG",
    ".GDDDDDDG.",
    "..GGGGGG..",
];

const PRIZE_PAL: &[(char, Rgb)] = &[
    ('W', rgb(248, 254, 255)),
    ('C', COL_CYAN_HI),
    ('M', COL_CYAN_MID),
    ('L', COL_CYAN_LO),
    ('Y', COL_GOLD_HI),
    ('G', COL_GOLD_MID),
    ('D', COL_GOLD_LO),
    ('H', COL_RUBY_HI),
    ('R', COL_RUBY_MID),
];

#[derive(Clone, Copy)]
struct PrizeInfo {
    name: &'static str,
    mult: f64,
    color: Rgb,
    sprite: &'static [&'static str],
}

const PRIZES: [PrizeInfo; 6] = [
    PrizeInfo { name: "АЛМАЗ", mult: 50.0, color: COL_CYAN_HI, sprite: PRIZE_DIAMOND },
    PrizeInfo { name: "КОРОНА", mult: 20.0, color: COL_GOLD_HI, sprite: PRIZE_CROWN },
    PrizeInfo { name: "777", mult: 10.0, color: COL_RUBY_HI, sprite: PRIZE_SEVEN },
    PrizeInfo { name: "ЗОЛОТО", mult: 5.0, color: COL_GOLD_MID, sprite: PRIZE_GOLD },
    PrizeInfo { name: "РУБИН", mult: 2.5, color: COL_RUBY_MID, sprite: PRIZE_RUBY },
    PrizeInfo { name: "МОНЕТА", mult: 1.5, color: COL_SILVER_HI, sprite: PRIZE_COIN },
];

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

    // 3×3 ticket cells
    symbols: [usize; 9],
    scratched: [bool; 9],
    foil_amt: [f32; 9], // 1.0 = full silver foil, animates smoothly to 0.0
    cursor: usize,
    ticket_bought: bool,
    settled: bool,
    win_sym: Option<usize>,
    last_payout: i64,

    // Cascade reveal queue for [X] Открыть всё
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
        // Pre-scratch 2 demo tiles behind the Start Card so both foil & prizes shine in preview
        g.scratched[0] = true;
        g.foil_amt[0] = 0.0;
        g.scratched[8] = true;
        g.foil_amt[8] = 0.0;
        g
    }

    /// Fair ~96% RTP scratch ticket generator with exciting Match-3 near-misses!
    fn generate_ticket(&mut self, charge: bool) {
        self.scratched = [false; 9];
        self.foil_amt = [1.0; 9];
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

        // Weighted win tier selection (~96% EV):
        // Diamond x50: 0.4% (0.20)
        // Crown x20:   0.8% (0.16)
        // 777 x10:     1.6% (0.16)
        // Gold x5:     3.2% (0.16)
        // Ruby x2.5:   6.0% (0.15)
        // Coin x1.5:   9.0% (0.135) -> total win ~21%, EV ~0.965!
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
            // Place exactly 3 of the winning symbol
            for _ in 0..3 {
                board[idx] = ws;
                idx += 1;
            }
            counts[ws] = 3;
        }
        // Fill remaining slots ensuring NO other symbol reaches 3!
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

    fn card_geometry(st: &StageRect) -> (i32, i32, i32, i32, i32, i32, i32, i32, i32, i32) {
        let card_h = ((st.ph as f32) * 0.90).round().max(18.0) as i32;
        let card_w = (((st.pw as f32) * 0.72).min(card_h as f32 * 1.85)).round().max(38.0) as i32;
        let cx0 = st.cx_px() - card_w / 2;
        let cy0 = st.cy_px() - card_h / 2;

        let hdr_px = if card_h >= 60 { 10 } else { 6 };
        let ftr_px = if card_h >= 60 { 6 } else { 4 };
        let inner_h = (card_h - hdr_px - ftr_px - 2).max(12);
        let inner_w = (card_w - 10).max(24);
        let gap_x = if card_w >= 80 { 4 } else { 2 };
        let gap_y = if inner_h >= 34 { 3 } else { 2 };
        let cell_w = ((inner_w - gap_x * 2) / 3).max(6);
        let cell_h = ((inner_h - gap_y * 2) / 3).max(4);
        let gx0 = st.cx_px() - (cell_w * 3 + gap_x * 2) / 2;
        let gy0 = cy0 + hdr_px + (inner_h - (cell_h * 3 + gap_y * 2)) / 2;

        (cx0, cy0, card_w, card_h, gx0, gy0, cell_w, cell_h, gap_x, gap_y)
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
        sfx.play(SfxKind::Card);

        let st = StageRect::compute(self.w, self.h, 2);
        let (_, _, _, _, gx0, gy0, cw, ch, gx, gy) = Self::card_geometry(&st);
        let c = idx % 3;
        let r = idx / 3;
        let px = (gx0 + c as i32 * (cw + gx) + cw / 2) as f32;
        let py = (gy0 + r as i32 * (ch + gy) + ch / 2) as f32;
        self.particles.burst(&mut self.rng, px, py, 16, 36.0, COL_SILVER_HI, COL_CYAN_HI, 18.0);

        self.check_settlement(sfx);
    }

    fn check_settlement(&mut self, sfx: &mut Sfx) {
        if self.settled {
            return;
        }
        // Check if 3 scratched cells match!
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
            // Reveal remaining foil cleanly
            self.scratched = [true; 9];
            let p = PRIZES[ws];
            let payout = (self.price as f64 * p.mult).round() as i64;
            self.last_payout = payout;
            self.bank += payout;
            if self.bank > self.best {
                self.best = self.bank;
            }
            sfx.play(SfxKind::Win);
            let st = StageRect::compute(self.w, self.h, 2);
            self.particles.burst(&mut self.rng, st.cx_px() as f32, st.cy_px() as f32, 58, 66.0, COL_GOLD_HI, p.color, 20.0);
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

        // Smooth foil peel animation
        for i in 0..9 {
            if self.scratched[i] && self.foil_amt[i] > 0.0 {
                self.foil_amt[i] = (self.foil_amt[i] - dt * 4.5).max(0.0);
            }
        }

        // Cascading reveal-all ([X])
        if self.started && self.reveal_all_active && !self.settled {
            self.reveal_cd -= dt;
            if self.reveal_cd <= 0.0 {
                if let Some(next_i) = (0..9).find(|&i| !self.scratched[i]) {
                    self.cursor = next_i;
                    self.scratch_cell(next_i, sfx);
                    self.reveal_cd = 0.065;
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
            "SCRATCH TICKET · ЛОТЕРЕЯ 3×3",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Билет:", fmt_rub(self.price), self.th.accent2),
                ("Джекпот:", fmt_rub(self.price * 50), self.th.good),
                ("Рекорд:", fmt_rub(self.best), self.th.gold),
            ],
            None,
        );

        let (b_txt, b_col) = if !self.started {
            ("СТИРАЙ СЕРЕБРЯНУЮ ФОЛЬГУ — НАЙДИ 3 ОДИНАКОВЫХ СИМВОЛА ДО ×50!", self.th.gold)
        } else if broke {
            ("БАНК ПУСТ — НАЖМИ [R] ДЛЯ НОВЫХ 1 000 ₽!", self.th.warn)
        } else if self.settled {
            if self.win_sym.is_some() {
                ("ВЫИГРЫШНЫЙ БИЛЕТ! 3 СИМВОЛА СОВПАЛИ — ЖМИ [SPACE] ДЛЯ НОВОГО!", self.th.good)
            } else {
                ("В ЭТОМ БИЛЕТЕ НЕТ 3 ОДИНАКОВЫХ — ЖМИ [SPACE] ДЛЯ НОВОГО БИЛЕТА!", self.th.bad)
            }
        } else {
            ("СТИРАЙ ПО КЛЕТКЕ [SPACE] ИЛИ ОТКРОЙ ВЕСЬ БИЛЕТ СРАЗУ [X]!", self.th.accent)
        };
        draw_turn_banner(canvas, &self.th, 1, b_txt, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let (cx0, cy0, card_w, card_h, gx0, gy0, cell_w, cell_h, gap_x, gap_y) = Self::card_geometry(&st);

        // Ground shadow behind the GIANT metallic holographic ticket!
        canvas.fill_rect_px(cx0 + 2, cy0 + 2, card_w, card_h, rgb(7, 8, 12));

        // Subtle metallic holographic sheen across ticket surface
        let card_top = rgb(34, 38, 52);
        let card_bot = rgb(22, 24, 34);
        canvas.fill_rect_grad_v(cx0, cy0, card_w, card_h, card_top, card_bot);

        // Animated shimmering diagonal holographic accent line on card rim
        let sheen = ((self.t * 38.0) as i32) % (card_w + card_h).max(1);
        for d in -2..=2 {
            let sx = cx0 + sheen + d;
            if sx > cx0 && sx < cx0 + card_w - 1 {
                canvas.set_px(sx, cy0 + 1, COL_CYAN_HI);
                canvas.set_px(sx, cy0 + card_h - 2, COL_GOLD_HI);
            }
        }

        // Double champagne-gold ticket border
        let outer_bdr = if self.win_sym.is_some() {
            let p = 0.5 + 0.5 * (self.t * 7.0).sin();
            lerp_rgb(COL_GOLD_MID, COL_GOLD_HI, p)
        } else {
            COL_GOLD_MID
        };
        canvas.stroke_rect_px(cx0, cy0, card_w, card_h, outer_bdr);
        canvas.stroke_rect_px(cx0 + 2, cy0 + 2, card_w - 4, card_h - 4, COL_GOLD_LO);

        // Engraved header inside ticket
        let hdr_r = ((cy0 + 2) / 2).max(st.y0 as i32) as usize;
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
            (cx0 + 3).max(0) as usize,
            (card_w - 6).max(4) as usize,
            hdr_r,
            &hdr_title,
            if self.win_sym.is_some() { self.th.good } else { COL_GOLD_HI },
            None,
            true,
        );

        // Prize legend strip inside card header (or footer)
        let ftr_r = ((cy0 + card_h - 4) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
        let legend = "Алмаз ×50 · Корона ×20 · 777 ×10 · Золото ×5 · Рубин ×2.5 · Монета ×1.5";
        canvas.put_text_centered(
            (cx0 + 3).max(0) as usize,
            (card_w - 6).max(4) as usize,
            ftr_r,
            legend,
            self.th.muted,
            None,
            false,
        );

        // Draw the 3×3 lottery scratch cells!
        let icon_sc = (((cell_h - 4) as f32 / 8.5).min((cell_w - 4) as f32 / 10.5)).clamp(0.55, 2.0);
        for idx in 0..9 {
            let c = idx % 3;
            let r = idx / 3;
            let tx = gx0 + (c as i32) * (cell_w + gap_x);
            let ty = gy0 + (r as i32) * (cell_h + gap_y);
            let is_cur = idx == self.cursor && !self.settled;
            let sym = self.symbols[idx];
            let pinfo = PRIZES[sym];
            let is_win_cell = self.win_sym == Some(sym);
            let foil = self.foil_amt[idx];

            // Revealed prize backing
            let rev_bg = if is_win_cell {
                lerp_rgb(self.th.panel, COL_GOLD_MID, 0.30)
            } else {
                rgb(20, 24, 34)
            };
            canvas.fill_rect_px(tx, ty, cell_w, cell_h, rev_bg);

            // Render scaled pixel-art prize icon underneath foil!
            let icx = tx + cell_w / 2;
            let icy = ty + cell_h / 2 - if cell_h >= 12 { 1 } else { 0 };
            if foil < 0.85 {
                let win_bob = if is_win_cell {
                    ((self.t * 6.0 + idx as f32).sin() * 1.3).round() as i32
                } else {
                    0
                };
                blit_sprite_centered(
                    canvas,
                    pinfo.sprite,
                    PRIZE_PAL,
                    icx,
                    icy + win_bob,
                    icon_sc,
                    icon_sc,
                    false,
                    Some(OUTLINE_DARK),
                    None,
                );
                if cell_h >= 10 && foil <= 0.1 {
                    let lbl_r = ((ty + cell_h - 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
                    let lbl = format!("{} ×{:.1}", pinfo.name, pinfo.mult);
                    canvas.put_text_centered(
                        tx.max(0) as usize,
                        cell_w as usize,
                        lbl_r,
                        &lbl,
                        pinfo.color,
                        Some(rev_bg),
                        is_win_cell,
                    );
                }
            }

            // Shimmering animated silver holographic foil layer peeling smoothly away!
            if foil > 0.02 {
                let foil_h = ((cell_h as f32) * foil).round() as i32;
                let fy0 = ty + (cell_h - foil_h);
                for dy in 0..foil_h {
                    let py = fy0 + dy;
                    for dx in 0..cell_w {
                        let px = tx + dx;
                        // Moving diagonal iridescent metallic shimmer stripes!
                        let diag = ((dx + dy * 2 - (self.t * 22.0) as i32).rem_euclid(18)) as f32;
                        let shine = (1.0 - (diag - 4.0).abs() / 4.0).clamp(0.0, 1.0);
                        let base = if (dx + dy) % 3 == 0 { COL_SILVER_MID } else { rgb(142, 152, 170) };
                        let holo = lerp_rgb(COL_SILVER_HI, COL_CYAN_HI, 0.35);
                        let col = lerp_rgb(base, holo, shine * 0.72);
                        canvas.set_px(px, py, col);
                    }
                }
                if foil >= 0.95 {
                    let mid_r = ((ty + cell_h / 2) / 2).clamp(st.y0 as i32, (st.y0 + st.h - 1) as i32) as usize;
                    canvas.put_text_centered(
                        tx.max(0) as usize,
                        cell_w as usize,
                        mid_r,
                        if is_cur { "◆ СТЕРЕТЬ ◆" } else { "★ ? ★" },
                        rgb(28, 32, 44),
                        None,
                        true,
                    );
                }
            }

            // Cell border (pulsing gold on cursor or winning Match-3!)
            let bdr = if is_win_cell {
                let p = 0.5 + 0.5 * (self.t * 8.0).sin();
                lerp_rgb(COL_GOLD_MID, COL_GOLD_HI, p)
            } else if is_cur {
                let p = 0.5 + 0.5 * (self.t * 6.0).sin();
                lerp_rgb(self.th.accent2, COL_GOLD_HI, p)
            } else {
                scale_rgb(COL_SILVER_LO, 0.9)
            };
            canvas.stroke_rect_px(tx, ty, cell_w, cell_h, bdr);
            if is_cur || is_win_cell {
                canvas.stroke_rect_px(tx - 1, ty - 1, cell_w + 2, cell_h + 2, bdr);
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
                ActionBtn::normal("←→↑↓", "Выбор клетки", self.th.accent),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ]
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "SCRATCH TICKET",
                "Стирай серебристую фольгу на билете 3×3 и собирай 3 одинаковых приза!",
                &[
                    ("×50", COL_CYAN_HI, "3 Алмаза — моментальный джекпот ×50!"),
                    ("×20", COL_GOLD_HI, "3 Короны — ×20 · Три семёрки 777 — ×10"),
                    ("X", self.th.accent2, "Стирай по одной [Space] или весь билет [X]"),
                ],
                &[
                    ("←→↑↓", "Выбор ячейки билета"),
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
                    "• На голографическом билете 3×3 скрыты 9 призовых символов под фольгой.",
                    "• Двигай курсор [←→↑↓] и стирай клетки по одной клавишей [Space].",
                    "• Или жми [X], чтобы эффектно стереть весь билет целиком!",
                    "• Найдёшь 3 одинаковых символа — забираешь приз: от ×1.5 (Монета) до ×50 (Алмаз)!",
                    "• Между билетами жми [1-4] или [Z] чтобы выбрать цену билета (25/50/100/250 ₽).",
                    "• Закончился банк? Жми [R] — мгновенно получишь новые 1 000 ₽.",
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
