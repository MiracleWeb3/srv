//! Golden Sic Bo — Imperial crimson/gold table, animated glass dome shaker with 3 giant pixel dice,
//! and 6 crisp highlighted Russian bet cards (Small, Big, Even, Odd, Any Triple 30:1, Double 8:1).

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::{draw_chip_stack_px, draw_die_px};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, draw_turn_banner,
    ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    die_glyph, draw_signature_table, fmt_rub, CASINO_GREEN, CASINO_RED, CHIP_STEPS, GOLD_TRIM,
};
use crate::term::Key;
use std::f32::consts::PI;

pub fn create_sic_bo(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SicBoGame::new(w, h))
}

struct SicBoGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    started: bool,
    played: bool,
    show_help: bool,
    t: f32,

    bankroll: i64,
    best: i64,
    chip_idx: usize,
    cursor: usize,       // 0..6 bet card
    double_face: u8,     // 1..=6 target face for ДУБЛЬ (8:1)
    bets: [i64; 6],

    dice: [u8; 3],
    disp_dice: [u8; 3],
    rolling: bool,
    roll_t: f32,
    roll_dur: f32,
    flicker_acc: f32,

    has_rolled: bool,
    win_cards: [bool; 6],
    banner: String,
    banner_col: Rgb,
    history: Vec<(u8, bool)>, // (sum, is_triple)

    particles: ParticlePool,
    popups: PopupManager,
}

impl SicBoGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3]; // Warm Sandstone default
        Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            bankroll: 1_000,
            best: 1_000,
            chip_idx: 2, // 50 ₽
            cursor: 0,
            double_face: 6,
            bets: [0; 6],
            dice: [2, 5, 4],
            disp_dice: [2, 5, 4],
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.72,
            flicker_acc: 0.0,
            has_rolled: false,
            win_cards: [false; 6],
            banner: "Выбери ставку [←/→], настрой фишку [↑/↓] и тряси купол [Space]!".into(),
            banner_col: th.gold,
            history: vec![(9, false), (14, false), (12, true), (7, false), (15, false)],
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn total_bet(&self) -> i64 {
        self.bets.iter().sum()
    }

    fn chip_val(&self) -> i64 {
        CHIP_STEPS[self.chip_idx]
    }

    fn place_chip(&mut self, sfx: &mut Sfx) -> bool {
        if self.rolling || self.bankroll <= 0 {
            return false;
        }
        let stake = self.chip_val().min(self.bankroll);
        if stake <= 0 {
            return false;
        }
        self.bankroll -= stake;
        self.bets[self.cursor] += stake;
        self.banner = format!(
            "Фишка {} на «{}» · На столе: {}",
            fmt_rub(stake),
            self.card_title(self.cursor),
            fmt_rub(self.total_bet())
        );
        self.banner_col = self.theme.gold;
        sfx.play(SfxKind::Chip);
        true
    }

    fn clear_bets(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        let tot = self.total_bet();
        if tot > 0 {
            self.bankroll += tot;
            self.bets = [0; 6];
            self.banner = "Фишки возвращены в банк · Выбери новую ставку".into();
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Select);
        }
    }

    fn card_title(&self, idx: usize) -> String {
        match idx {
            0 => "МАЛОЕ 4-10 (1:1)".into(),
            1 => "БОЛЬШОЕ 11-17 (1:1)".into(),
            2 => "ЧЁТ (1:1)".into(),
            3 => "НЕЧЁТ (1:1)".into(),
            4 => "ЛЮБАЯ ТРОЙКА (30:1)".into(),
            _ => format!("ДУБЛЬ {}{} (8:1)", die_glyph(self.double_face), die_glyph(self.double_face)),
        }
    }

    fn start_roll(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.total_bet() == 0 {
            if !self.place_chip(sfx) {
                self.banner = "Банк пуст — нажми [R] для 1 000 ₽!".into();
                self.banner_col = self.theme.bad;
                sfx.play(SfxKind::Hit);
                return;
            }
        }
        for d in &mut self.dice {
            *d = self.rng.range_i32(1, 6) as u8;
        }
        self.rolling = true;
        self.roll_t = 0.0;
        self.flicker_acc = 0.0;
        self.win_cards = [false; 6];
        self.banner = format!("Купол встряхнут! На кону {}...", fmt_rub(self.total_bet()));
        self.banner_col = self.theme.accent;
        sfx.play(SfxKind::Confirm);
    }

    fn resolve_roll(&mut self, sfx: &mut Sfx) {
        self.rolling = false;
        self.has_rolled = true;
        self.disp_dice = self.dice;
        let sum = self.dice[0] + self.dice[1] + self.dice[2];
        let is_triple = self.dice[0] == self.dice[1] && self.dice[1] == self.dice[2];
        let dbl_cnt = self.dice.iter().filter(|&&d| d == self.double_face).count();

        self.win_cards = [
            !is_triple && (4..=10).contains(&sum),  // МАЛОЕ
            !is_triple && (11..=17).contains(&sum), // БОЛЬШОЕ
            !is_triple && sum % 2 == 0,             // ЧЁТ
            !is_triple && sum % 2 == 1,             // НЕЧЁТ
            is_triple,                              // ЛЮБАЯ ТРОЙКА 30:1
            dbl_cnt >= 2,                           // ДУБЛЬ 8:1
        ];

        self.history.insert(0, (sum, is_triple));
        if self.history.len() > 14 {
            self.history.pop();
        }

        let mults: [i64; 6] = [2, 2, 2, 2, 31, 9];
        let staked = self.total_bet();
        let mut payout: i64 = 0;
        for i in 0..6 {
            if self.win_cards[i] && self.bets[i] > 0 {
                payout += self.bets[i] * mults[i];
            }
        }
        self.bankroll += payout;
        if self.bankroll > self.best {
            self.best = self.bankroll;
        }
        self.bets = [0; 6];

        let kind_ru = if is_triple {
            format!("ТРОЙКА {}-{}-{}!", self.dice[0], self.dice[1], self.dice[2])
        } else if sum <= 10 {
            format!("Сумма {} (МАЛОЕ, {})", sum, if sum % 2 == 0 { "ЧЁТ" } else { "НЕЧЁТ" })
        } else {
            format!("Сумма {} (БОЛЬШОЕ, {})", sum, if sum % 2 == 0 { "ЧЁТ" } else { "НЕЧЁТ" })
        };

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 3) as f32;
        if payout > staked {
            let prof = payout - staked;
            self.banner = format!(
                "{} · ПОБЕДА +{} (возврат {})!",
                kind_ru,
                fmt_rub(prof),
                fmt_rub(payout)
            );
            self.banner_col = if is_triple { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                cx,
                cy * 2.0,
                if is_triple { 52 } else { 32 },
                42.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.popups.push(
                cx,
                cy,
                format!("+{}", fmt_rub(prof)),
                self.theme.bg,
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        } else if payout > 0 {
            self.banner = format!("{} · Возврат {}", kind_ru, fmt_rub(payout));
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Coin);
        } else if self.bankroll == 0 {
            self.banner = format!("{} · Банк пуст — жми [R] для 1 000 ₽!", kind_ru);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else {
            self.banner = format!("{} · Мимо — выбери ставку или [Space] снова!", kind_ru);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }
    }

    fn refill_or_reset(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        self.bets = [0; 6];
        self.bankroll = 1_000;
        self.win_cards = [false; 6];
        self.banner = "Банк пополнен: 1 000 ₽ · Императорский стол ждёт!".into();
        self.banner_col = self.theme.good;
        sfx.play(SfxKind::Coin);
    }
}

impl Game for SicBoGame {
    fn title(&self) -> &str {
        "Golden Sic Bo"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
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
                self.played = true;
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        self.played = true;
        match key {
            Key::Restart => self.refill_or_reset(sfx),
            Key::Left => {
                if !self.rolling {
                    self.cursor = (self.cursor + 5) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling {
                    self.cursor = (self.cursor + 1) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up => {
                if !self.rolling {
                    self.chip_idx = (self.chip_idx + 1).min(CHIP_STEPS.len() - 1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Down => {
                if !self.rolling {
                    self.chip_idx = self.chip_idx.saturating_sub(1);
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Digit(d) if (1..=6).contains(&d) => {
                if !self.rolling {
                    self.cursor = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Action => {
                if !self.rolling {
                    self.double_face = (self.double_face % 6) + 1;
                    self.banner = format!(
                        "Целевой дубль (8:1): две кости [{}]!",
                        die_glyph(self.double_face)
                    );
                    self.banner_col = self.theme.gold;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Enter => {
                self.place_chip(sfx);
            }
            Key::Alt => self.clear_bets(sfx),
            Key::Space => self.start_roll(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if self.rolling {
            self.roll_t += dt;
            self.flicker_acc += dt;
            if self.flicker_acc >= 0.05 {
                self.flicker_acc = 0.0;
                for d in &mut self.disp_dice {
                    *d = self.rng.range_i32(1, 6) as u8;
                }
            }
            if self.roll_t >= self.roll_dur {
                self.resolve_roll(sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;

        // Warm imperial crimson velvet & antique gold trim
        draw_signature_table(
            canvas,
            th,
            rgb(56, 18, 22),
            rgb(24, 9, 12),
            GOLD_TRIM,
        );

        let sum_now: u8 = self.disp_dice.iter().sum();
        let stats = [
            ("БАНК:", fmt_rub(self.bankroll), th.gold),
            ("НА КОНУ:", fmt_rub(self.total_bet()), th.accent2),
            ("ФИШКА:", fmt_rub(self.chip_val()), th.text),
            ("СУММА:", format!("{}", sum_now), th.gold),
        ];
        draw_top_stats(canvas, th, "GOLDEN SIC BO", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 10);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // Split vertical height: Upper Glass Dome Shaker (~50%) + Lower 2×3 Bet Cards (~50%)
        let card_h = if stage_h >= 38 {
            7
        } else if stage_h >= 28 {
            5
        } else if stage_h >= 20 {
            4
        } else {
            3
        };
        let cards_total_h = card_h * 2 + 1;
        let dome_rows = stage_h.saturating_sub(cards_total_h + 1).max(7);
        let dome_ph = (dome_rows * 2) as i32;
        let dome_cx = (tx0 + table_w / 2) as i32;
        let shake_dx = if self.rolling {
            let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
            ((p * PI * 14.0).sin() * 2.5 * (1.0 - p)).round() as i32
        } else {
            0
        };
        let d_cx = dome_cx + shake_dx;
        let base_y = (stage_top * 2) as i32 + dome_ph - 4;

        // Glass dome arc & brass pedestal
        let dome_ry = (dome_ph - 8).clamp(10, 44);
        let dome_rx = ((dome_ry as f32 * 1.9).round() as i32).min((table_w as i32 / 2) - 4).max(20);
        let glass_fill = rgb(36, 20, 26);
        let glass_rim = rgb(186, 170, 134);
        let glass_gleam = rgb(232, 224, 204);

        // Soft shaded dome interior (upper hemisphere)
        for y in (base_y - dome_ry).max(4)..=base_y {
            let ny = (base_y - y) as f32 / dome_ry.max(1) as f32;
            let rem = 1.0 - ny * ny;
            if rem < 0.0 {
                continue;
            }
            let half_x = (rem.sqrt() * dome_rx as f32).round() as i32;
            for x in (d_cx - half_x)..=(d_cx + half_x) {
                let edge_dist = (half_x - (x - d_cx).abs()).min(3);
                if edge_dist == 0 {
                    canvas.set_px(x, y, glass_rim);
                } else {
                    canvas.blend_px(x, y, glass_fill, 0.45);
                }
            }
            // Subtle curved specular glass glint on upper-left
            if ny > 0.35 && ny < 0.85 {
                let gx = d_cx - (half_x as f32 * 0.68).round() as i32;
                canvas.blend_px(gx, y, glass_gleam, 0.38);
                canvas.blend_px(gx + 1, y, glass_gleam, 0.22);
            }
        }
        // Ornate brass & crimson dome base pedestal
        canvas.fill_rect_px(d_cx - dome_rx - 2, base_y, dome_rx * 2 + 5, 2, GOLD_TRIM);
        canvas.fill_rect_px(d_cx - dome_rx, base_y + 2, dome_rx * 2 + 1, 2, rgb(76, 40, 26));
        // Golden dome finial knob at apex
        canvas.fill_circle_px(d_cx, (base_y - dome_ry - 1).max(5), 2, GOLD_TRIM);

        // THREE GIANT SCALED PIXEL DICE inside the glass dome!
        let die_size = ((dome_ry as f32 * 0.56).round() as i32)
            .min((dome_rx * 2 / 4).max(8))
            .clamp(8, 20);
        let die_spacing = (die_size + (dome_rx / 6).clamp(3, 10)).min((dome_rx * 2) / 3);
        let die_base_cy = base_y - die_size / 2 - 2;

        let is_triple = self.has_rolled
            && !self.rolling
            && self.disp_dice[0] == self.disp_dice[1]
            && self.disp_dice[1] == self.disp_dice[2];

        for i in 0..3 {
            let offset = (i as i32 - 1) * die_spacing;
            let (px, py) = if self.rolling {
                let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
                let phase = p * PI * 3.0 + i as f32 * 1.1;
                let hop = (phase.sin().abs() * (dome_ry as f32 * 0.32) * (1.0 - p)).round() as i32;
                let sway = (phase.cos() * 4.0 * (1.0 - p)).round() as i32;
                (d_cx + offset + sway, die_base_cy - hop)
            } else {
                (d_cx + offset, die_base_cy)
            };
            let hi = is_triple
                || (self.has_rolled && !self.rolling && self.win_cards[5] && self.disp_dice[i] == self.double_face);
            draw_die_px(canvas, px, py, die_size, self.disp_dice[i], hi, self.rolling);
        }

        // Big sculpted sum readout right beside the dome on medium/wide screens!
        if !self.rolling && table_w >= 100 && dome_rows >= 10 {
            let right_cx = (d_cx + dome_rx + (tx0 + table_w) as i32) / 2;
            if right_cx + 12 < (tx0 + table_w) as i32 {
                let sum_txt = format!("{}", sum_now);
                let sc = if table_w >= 170 && dome_rows >= 16 { 2 } else { 1 };
                let top_c = if is_triple { th.gold } else if sum_now <= 10 { th.accent2 } else { th.accent };
                draw_big_centered(
                    canvas,
                    right_cx,
                    die_base_cy - (7 * sc) / 2,
                    &sum_txt,
                    sc,
                    sc,
                    top_c,
                    scale_rgb(top_c, 0.72),
                    true,
                );
                let sub = if is_triple {
                    "ТРОЙКА!"
                } else if sum_now <= 10 {
                    "МАЛОЕ 4-10"
                } else {
                    "БОЛЬШОЕ 11-17"
                };
                canvas.put_text_centered(
                    (right_cx - 10).max(0) as usize,
                    20,
                    ((die_base_cy + (7 * sc) / 2 + 2) / 2) as usize,
                    sub,
                    top_c,
                    None,
                    true,
                );
            }
        }

        // Recent roll history pills on left of dome when wide
        if table_w >= 96 {
            let left_end = (d_cx - dome_rx - 2).max(tx0 as i32 + 2) as usize;
            if left_end > tx0 + 12 {
                canvas.put_text(tx0 + 2, stage_top, "ИСТОРИЯ:", th.muted, None, false);
                for (idx, &(s, tr)) in self.history.iter().take(dome_rows.saturating_sub(2).min(7)).enumerate() {
                    let lbl = if tr {
                        format!("{:2} ★3×", s)
                    } else if s <= 10 {
                        format!("{:2} МАЛ", s)
                    } else {
                        format!("{:2} БОЛ", s)
                    };
                    let bg = if tr {
                        GOLD_TRIM
                    } else if s <= 10 {
                        rgb(48, 86, 114)
                    } else {
                        CASINO_RED
                    };
                    let fg = if tr { th.bg } else { rgb(248, 244, 236) };
                    canvas.put_pill(tx0 + 2, stage_top + 1 + idx, &lbl, fg, bg, tr);
                }
            }
        }

        // --- LOWER 6 CRISP HIGHLIGHTED BET CARDS (2 rows × 3 cols) ---
        let cards_top = stage_top + dome_rows + 1;
        let gap_x = 2usize;
        let card_w = (table_w.saturating_sub(gap_x * 2)) / 3;
        let sub_descs = [
            "Сумма 4–10 (кроме тройки)",
            "Сумма 11–17 (кроме тройки)",
            "Чётная сумма (кроме тройки)",
            "Нечётная сумма (кроме тройки)",
            "Три одинаковые кости!",
            "2+ кости выбранной грани [Z]",
        ];
        let base_tints = [
            rgb(36, 56, 74),
            rgb(88, 32, 38),
            rgb(44, 68, 56),
            rgb(64, 46, 78),
            rgb(106, 78, 28),
            rgb(84, 54, 28),
        ];

        for i in 0..6 {
            let r = i / 3;
            let c = i % 3;
            let cx = tx0 + c * (card_w + gap_x);
            let cy = cards_top + r * (card_h + 1);
            if cy + card_h > stage_bot {
                break;
            }
            let focused = self.cursor == i;
            let won = self.has_rolled && !self.rolling && self.win_cards[i];
            let staked = self.bets[i];
            let bg = if won {
                lerp_rgb(CASINO_GREEN, th.gold, 0.35)
            } else if focused {
                lerp_rgb(base_tints[i], th.gold, 0.24)
            } else {
                lerp_rgb(base_tints[i], th.panel, 0.32)
            };
            let bdr = if focused {
                th.gold
            } else if won {
                th.good
            } else if staked > 0 {
                th.accent
            } else {
                th.border
            };

            if focused {
                canvas.draw_focus_panel(cx, cy, card_w, card_h, bg, bdr);
            } else {
                canvas.draw_panel(cx, cy, card_w, card_h, bg, bdr, None, false);
            }

            let title = if card_w < 26 {
                match i {
                    0 => "[1] МАЛОЕ 4-10".into(),
                    1 => "[2] БОЛЬШОЕ 11-17".into(),
                    2 => "[3] ЧЁТ (1:1)".into(),
                    3 => "[4] НЕЧЁТ (1:1)".into(),
                    4 => "[5] ТРОЙКА (30:1)".into(),
                    _ => format!("[6] ДУБЛЬ {} (8:1)", die_glyph(self.double_face)),
                }
            } else {
                format!("[{}] {}", i + 1, self.card_title(i))
            };
            let title_fg = if won {
                th.bg
            } else if focused {
                rgb(252, 248, 232)
            } else {
                th.text
            };
            canvas.put_text_centered(
                cx + 1,
                card_w.saturating_sub(2),
                cy + 1,
                &title,
                title_fg,
                Some(bg),
                true,
            );

            if card_h >= 4 {
                let info = if staked > 0 {
                    format!("Ставка: {}", fmt_rub(staked))
                } else if won {
                    "★ ВЫИГРАЛА! ★".into()
                } else {
                    sub_descs[i].into()
                };
                let info_col = if won {
                    th.bg
                } else if staked > 0 {
                    th.gold
                } else {
                    th.muted
                };
                canvas.put_text_centered(
                    cx + 1,
                    card_w.saturating_sub(2),
                    cy + card_h - 2,
                    &info,
                    info_col,
                    Some(bg),
                    staked > 0 || won,
                );
            }

            if card_h >= 7 && staked > 0 && card_w >= 26 {
                draw_chip_stack_px(
                    canvas,
                    (cx + 5) as i32,
                    ((cy + card_h - 2) * 2) as i32,
                    staked,
                    "",
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons
        let compact = w < 100;
        if self.bankroll == 0 && self.total_bet() == 0 && !self.rolling {
            let btns = [ActionBtn::primary("R", "Новые 1 000 ₽", th.good)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.rolling {
            let btns = [ActionBtn::disabled("Space", "Трясём купол...", th.muted)];
            draw_action_buttons(canvas, th, &btns);
        } else {
            let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
            btns.push(ActionBtn::primary(
                "Space",
                if compact { "Бросить" } else { "Бросить 3 кости" },
                th.good,
            ));
            if self.bankroll > 0 {
                btns.push(ActionBtn::normal(
                    "Enter",
                    if compact { "Фишка" } else { "Поставить фишку" },
                    th.gold,
                ));
            }
            if self.total_bet() > 0 {
                btns.push(ActionBtn::normal("X", "Очистить", th.bad));
            } else {
                btns.push(ActionBtn::normal(
                    "↑/↓",
                    if compact { "Размер" } else { "Размер фишки" },
                    th.accent2,
                ));
            }
            if !compact {
                btns.push(ActionBtn::normal("Z", "Грань дубля", th.accent));
            }
            draw_action_buttons(canvas, th, &btns);
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "GOLDEN SIC BO",
                "Три кости под стеклянным куполом — угадай сумму, чётность или Тройку!",
                &[
                    ("1:1", th.accent2, "Малое (4–10), Большое (11–17), Чёт и Нечёт"),
                    ("8:1", th.accent, "Дубль: две кости выбранной грани ([Z] смена грани)"),
                    ("30:1", th.gold, "Любая Тройка (1-1-1 .. 6-6-6) — императорский куш!"),
                ],
                &[
                    ("← / → / 1-6", "Выбор карточки ставки"),
                    ("↑ / ↓", "Размер фишки (10–500 ₽)"),
                    ("Enter / Space", "Добавить фишку / Бросить 3 кости"),
                    ("X / Z", "Очистить ставки / Сменить грань дубля"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: GOLDEN SIC BO",
                &[
                    "Бросаются 3 кости под стеклянным куполом (сумма от 3 до 18).",
                    "МАЛОЕ (4–10), БОЛЬШОЕ (11–17), ЧЁТ и НЕЧЁТ платят 1:1 (кроме Тройки).",
                    "ЛЮБАЯ ТРОЙКА (три одинаковых числа) платит грандиозные 30:1!",
                    "ДУБЛЬ (8:1) выигрывает, если выпало 2 или 3 кости выбранной грани ([Z]).",
                    "Можно ставить сразу на несколько карточек через [Enter] и бросать [Space].",
                    "Если банк пуст — нажми [R] для мгновенного пополнения 1 000 ₽.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.bankroll
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.played
    }
}
