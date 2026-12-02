//! Video Poker 9/6 (Jacks or Better) — 5 GIANT cards across the full screen,
//! crisp golden ОСТАВИТЬ badges, lifted held cards, and clean horizontal Russian paytable.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::sprite::ParticlePool;
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, clamp_bet_to_bank, draw_anim_card, draw_beveled_box_hd,
    draw_felt_backdrop, draw_hand_glow, draw_result_banner, eval_5, play_bottom_row, step_bet,
    AnimCard, FeltStyle, PokerCat,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Hold,
    Result,
}

const PAYTABLE: &[(&str, i64)] = &[
    ("РОЯЛ-ФЛЕШ", 250),
    ("СТРИТ-ФЛЕШ", 50),
    ("КАРЕ", 25),
    ("ФУЛЛ-ХАУС", 9),
    ("ФЛЕШ", 6),
    ("СТРИТ", 4),
    ("СЕТ", 3),
    ("ДВЕ ПАРЫ", 2),
    ("ВАЛЕТЫ+", 1),
];

fn eval_jacks_or_better(cards: &[Card; 5]) -> Option<usize> {
    let ev = eval_5(cards);
    match ev.cat {
        PokerCat::RoyalFlush => Some(0),
        PokerCat::StraightFlush => Some(1),
        PokerCat::FourOfKind => Some(2),
        PokerCat::FullHouse => Some(3),
        PokerCat::Flush => Some(4),
        PokerCat::Straight => Some(5),
        PokerCat::ThreeOfKind => Some(6),
        PokerCat::TwoPair => Some(7),
        PokerCat::OnePair if ev.key.1[0] >= 11 => Some(8),
        _ => None,
    }
}

pub struct VideoPokerGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    deck: Vec<Card>,
    cards: [AnimCard; 5],
    held: [bool; 5],
    lift: [f32; 5],
    cursor: usize,
    phase: Phase,
    bankroll: i64,
    bet: i64,
    best_bank: i64,
    ever_played: bool,
    show_help: bool,
    t: f32,
    banner_title: String,
    banner_sub: String,
    banner_col: Rgb,
    particles: ParticlePool,
}

impl VideoPokerGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("obsidian")];
        let mut rng = Rng::from_time();
        let deck = standard_deck(1, &mut rng);
        let demo = [
            AnimCard::settled(Card { rank: 14, suit: Suit::Hearts }, false),
            AnimCard::settled(Card { rank: 13, suit: Suit::Hearts }, false),
            AnimCard::settled(Card { rank: 12, suit: Suit::Hearts }, false),
            AnimCard::settled(Card { rank: 11, suit: Suit::Hearts }, false),
            AnimCard::settled(Card { rank: 10, suit: Suit::Hearts }, false),
        ];
        Self {
            w,
            h,
            theme: th,
            rng,
            deck,
            cards: demo,
            held: [true, true, true, true, false],
            lift: [1.0, 1.0, 1.0, 1.0, 0.0],
            cursor: 0,
            phase: Phase::Start,
            bankroll: 1000,
            bet: 100,
            best_bank: 1000,
            ever_played: false,
            show_help: false,
            t: 0.0,
            banner_title: String::new(),
            banner_sub: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
        }
    }

    fn deal_new(&mut self, sfx: &mut Sfx) {
        if self.bankroll < 25 {
            self.bankroll = 1000;
            self.bet = 100;
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.bankroll -= self.bet;
        self.ever_played = true;
        self.deck = standard_deck(1, &mut self.rng);
        self.held = [false; 5];
        self.lift = [0.0; 5];
        self.cursor = 0;
        self.banner_title.clear();
        self.banner_sub.clear();

        for i in 0..5 {
            let c = self.deck.pop().unwrap_or(Card { rank: 14, suit: Suit::Spades });
            self.cards[i] = AnimCard::new(c, false);
        }
        self.phase = Phase::Hold;
        sfx.play(SfxKind::Card);
    }

    fn draw_replacements(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Hold {
            return;
        }
        let mut replaced = 0usize;
        for i in 0..5 {
            if !self.held[i] {
                let c = self.deck.pop().unwrap_or(Card { rank: 2, suit: Suit::Clubs });
                self.cards[i] = AnimCard::new(c, false);
                replaced += 1;
            }
        }
        if replaced > 0 {
            sfx.play(SfxKind::Card);
        }

        let raw = [
            self.cards[0].card,
            self.cards[1].card,
            self.cards[2].card,
            self.cards[3].card,
            self.cards[4].card,
        ];
        if let Some(pay_idx) = eval_jacks_or_better(&raw) {
            let (name, mult) = PAYTABLE[pay_idx];
            let payout = self.bet * mult;
            self.bankroll += payout;
            self.best_bank = self.best_bank.max(self.bankroll);
            self.banner_title = format!("★ {}! ×{}  ·  +{} ₽", name, mult, fmt_num(payout));
            self.banner_sub = format!("Чистая прибыль: +{} ₽", fmt_num(payout - self.bet));
            self.banner_col = if mult >= 9 { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.72,
                if mult >= 9 { 42 } else { 22 },
                28.0,
                self.theme.gold,
                self.theme.good,
                18.0,
            );
            sfx.play(SfxKind::Win);
        } else {
            self.banner_title = format!("✕ НЕТ КОМБИНАЦИИ · -{} ₽", fmt_num(self.bet));
            self.banner_sub = if self.bankroll < 25 {
                "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into()
            } else {
                "Нужна пара от Валетов и выше".into()
            };
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.phase = Phase::Result;
    }

    fn current_pay_idx(&self) -> Option<usize> {
        let raw = [
            self.cards[0].card,
            self.cards[1].card,
            self.cards[2].card,
            self.cards[3].card,
            self.cards[4].card,
        ];
        eval_jacks_or_better(&raw)
    }
}

impl Game for VideoPokerGame {
    fn title(&self) -> &str {
        "Video Poker 9/6"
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
        if key == Key::Restart {
            self.bankroll = 1000;
            self.bet = 100;
            self.deal_new(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.deal_new(sfx);
                }
            }
            Phase::Hold => match key {
                Key::Left => {
                    self.cursor = (self.cursor + 4) % 5;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.cursor = (self.cursor + 1) % 5;
                    sfx.play(SfxKind::Select);
                }
                Key::Up | Key::Action => {
                    self.held[self.cursor] = !self.held[self.cursor];
                    sfx.play(SfxKind::Chip);
                }
                Key::Down | Key::Alt => {
                    self.held[self.cursor] = false;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=5).contains(&d) => {
                    let i = (d - 1) as usize;
                    self.cursor = i;
                    self.held[i] = !self.held[i];
                    sfx.play(SfxKind::Chip);
                }
                Key::Space | Key::Enter => self.draw_replacements(sfx),
                _ => {}
            },
            Phase::Result => match key {
                Key::Space | Key::Enter => self.deal_new(sfx),
                Key::Left | Key::Down => {
                    self.bet = step_bet(self.bet, -1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Right | Key::Up => {
                    self.bet = step_bet(self.bet, 1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        for i in 0..5 {
            self.cards[i].step(dt);
            let target = if self.held[i] { 1.0 } else { 0.0 };
            self.lift[i] += (target - self.lift[i]) * (dt * 14.0).min(1.0);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Obsidian);

        let stats = [
            ("БАНК", format!("{} ₽", fmt_num(self.bankroll)), th.gold),
            ("СТАВКА", format!("{} ₽", fmt_num(self.bet)), th.accent),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_bank)), th.good),
        ];
        draw_top_stats(canvas, th, "♣ VIDEO POKER 9/6", &stats, None);

        let active_pay = self.current_pay_idx();
        let pulse = 0.72 + 0.28 * (self.t * 4.5).sin().abs();

        // --- GLOWING 32-BIT CASINO PAYTABLE MATRIX (highlights LIVE winning hand + exact ₽ payout!) ---
        let pt_r = 2usize;
        let pt_w = canvas.w.saturating_sub(10).min(156);
        let pt_x = canvas.w.saturating_sub(pt_w) / 2;
        let pt_h = if canvas.h >= 28 { 5 } else if canvas.h >= 24 { 4 } else { 2 };
        let pt_bg = rgb(18, 22, 34);
        if pt_h >= 4 {
            let bdr = if active_pay.is_some() { th.gold } else { rgb(98, 108, 138) };
            draw_beveled_box_hd(
                canvas,
                (pt_x * 2) as i32,
                (pt_r * 2) as i32,
                (pt_w * 2) as i32,
                (pt_h * 2) as i32,
                rgb(26, 32, 48),
                rgb(13, 16, 26),
                bdr,
                scale_rgb(bdr, 0.45),
                if active_pay.is_some() { Some(th.gold) } else { None },
            );
            if pt_h >= 5 {
                let hdr = format!("ТАБЛИЦА ВЫПЛАТ 9/6 · ПРИ СТАВКЕ {} ₽", fmt_num(self.bet));
                canvas.put_text_centered(pt_x + 2, pt_w.saturating_sub(4), pt_r, &hdr, th.gold, None, true);
            }
        } else {
            canvas.fill_cell_rect(pt_x, pt_r, pt_w, 2, pt_bg);
        }

        let row1 = &PAYTABLE[0..5];
        let row2 = &PAYTABLE[5..9];
        let inner_w = pt_w.saturating_sub(4);
        let show_rubles = inner_w >= 108;
        let draw_pt_row = |canvas: &mut PixelCanvas, r: usize, items: &[(&str, i64)], base_idx: usize| {
            let col_w = inner_w / items.len();
            for (k, &(name, mult)) in items.iter().enumerate() {
                let idx = base_idx + k;
                let lit = active_pay == Some(idx);
                let cx = pt_x + 2 + k * col_w;
                let s = if show_rubles {
                    format!("{} ×{} ({}₽)", name, mult, fmt_num(self.bet * mult))
                } else {
                    format!("{} ×{}", name, mult)
                };
                if lit {
                    let hcx = ((cx * 2) + col_w) as i32;
                    let hcy = (r * 2 + 1) as i32;
                    canvas.radial_glow_hd(hcx, hcy, (col_w as i32).max(16), 4, th.gold, 0.34 * pulse);
                    if col_w >= s.chars().count() + 2 {
                        let bx = cx + col_w.saturating_sub(s.chars().count() + 2) / 2;
                        canvas.put_pill(bx, r, &s, th.bg, th.gold, true);
                    } else {
                        canvas.put_text_centered(cx, col_w, r, &s, th.bg, Some(th.gold), true);
                    }
                } else {
                    let col = if idx <= 2 {
                        rgb(246, 206, 108)
                    } else if idx <= 5 {
                        rgb(142, 214, 246)
                    } else {
                        th.muted
                    };
                    canvas.put_text_centered(cx, col_w, r, &s, col, None, idx == 0);
                }
            }
        };
        let r1 = if pt_h >= 5 { pt_r + 2 } else if pt_h == 4 { pt_r + 1 } else { pt_r };
        let r2 = r1 + 1;
        draw_pt_row(canvas, r1, row1, 0);
        draw_pt_row(canvas, r2, row2, 5);

        // Live current hand badge right below paytable!
        let live_r = pt_r + pt_h + 1;
        if canvas.h >= 26 && self.phase != Phase::Result {
            let (live_msg, live_col, live_bg) = if let Some(idx) = active_pay {
                let (name, mult) = PAYTABLE[idx];
                (
                    format!(" ★ ТЕКУЩАЯ РУКА: {} (×{} → {} ₽) ", name, mult, fmt_num(self.bet * mult)),
                    th.bg,
                    th.gold,
                )
            } else {
                let held_cnt = self.held.iter().filter(|&&b| b).count();
                (
                    format!(
                        " УДЕРЖАНО: {} / 5 · Отметь нужные карты [1-5 / ↑] и жми [Space] ",
                        held_cnt
                    ),
                    th.accent2,
                    lerp_rgb(th.panel, th.bg, 0.30),
                )
            };
            let lx = canvas.w.saturating_sub(live_msg.chars().count() + 2) / 2;
            canvas.put_pill(lx, live_r, &live_msg, live_col, live_bg, true);
        }

        // --- 5 GIANT CARDS ACROSS THE FULL SCREEN ---
        let bot_y = play_bottom_row(canvas.h);
        let cards_top = live_r + 2;
        let avail_h = bot_y.saturating_sub(cards_top + 4).max(5);
        let avail_w = canvas.w.saturating_sub(10);
        let (cw, ch) = pick_card_size(avail_w, avail_h, 5);
        let gap = if cw >= 15 { 4 } else if cw >= 11 { 3 } else { 1 };
        let (start_x, step_x) = card_row_layout(5, avail_w, cw, gap, 5);
        let base_card_r = cards_top + avail_h.saturating_sub(ch) / 2 + 1;
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = pt_r + pt_h + 1;

        if active_pay.is_some() {
            let span = card_row_span(5, cw, step_x);
            draw_hand_glow(canvas, start_x, base_card_r, span, ch, th.gold, 0.22 * pulse);
        }

        for i in 0..5 {
            let cx = start_x + i * step_x;
            let lift_rows = (self.lift[i] * if ch >= 11 { 2.0 } else { 1.0 }).round() as usize;
            let cr = base_card_r.saturating_sub(lift_rows);
            let is_cur = self.phase == Phase::Hold && self.cursor == i;
            let hi = if self.held[i] {
                Some(th.gold)
            } else if is_cur {
                Some(th.accent2)
            } else {
                None
            };

            if self.held[i] {
                canvas.radial_glow_hd(((cx * 2) + cw) as i32, ((cr * 2) + ch) as i32, cw as i32 + 5, ch as i32 + 3, th.gold, 0.22);
            }
            draw_anim_card(canvas, cx, cr, shoe_col, shoe_row, cw, ch, self.cards[i], hi);

            // Crisp golden УДЕРЖАТЬ badge above held card!
            if self.held[i] && cr >= 2 {
                let badge = if cw >= 11 { "УДЕРЖАТЬ" } else { "ДЕРЖ." };
                let bx = cx + cw.saturating_sub(badge.chars().count() + 2) / 2;
                canvas.put_pill(bx, cr - 1, badge, th.bg, th.gold, true);
            } else if is_cur && cr >= 2 {
                canvas.put_char(cx + cw / 2, cr - 1, '▼', th.accent2, None, true);
            }

            // Keycap number [1..5] neatly below card
            let num_r = base_card_r + ch;
            if num_r < bot_y {
                let tag = format!("[{}]", i + 1);
                let col = if is_cur { th.accent2 } else if self.held[i] { th.gold } else { th.muted };
                canvas.put_text_centered(cx, cw, num_r, &tag, col, None, is_cur || self.held[i]);
            }
        }

        // Subtle 3D bet chip stack on the left margin when wide
        if start_x >= 18 && canvas.h >= 30 {
            draw_chip_stack_px(
                canvas,
                (start_x / 2).max(6) as i32,
                ((base_card_r + ch / 2) * 2) as i32,
                self.bet,
                &format!("{} ₽", fmt_num(self.bet)),
            );
        }

        // Result banner cleanly positioned below cards
        if self.phase == Phase::Result && !self.banner_title.is_empty() {
            let br = (base_card_r + ch + 1).min(bot_y.saturating_sub(2));
            draw_result_banner(canvas, th, br, &self.banner_title, &self.banner_sub, self.banner_col);
        }

        self.particles.render(canvas);

        match self.phase {
            Phase::Hold => {
                let btns = [
                    ActionBtn::normal("1-5 / ↑", "УДЕРЖАТЬ КАРТУ", th.gold),
                    ActionBtn::normal("←/→", "ВЫБОР КАРТЫ", th.accent2),
                    ActionBtn::primary("Space", "ЗАМЕНИТЬ ОСТАЛЬНЫЕ", th.good),
                ];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Result => {
                if self.bankroll < 25 {
                    let btns = [ActionBtn::primary("Space / R", "НОВЫЕ 1 000 ₽", th.gold)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let bet_s = format!("СТАВКА: {} ₽", fmt_num(self.bet));
                    let btns = [
                        ActionBtn::primary("Space", "НОВАЯ РАЗДАЧА", th.good),
                        ActionBtn::normal("←/→", &bet_s, th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "VIDEO POKER 9/6",
                    "Оставь нужные карты, замени остальные — пара от Валетов уже выигрыш!",
                    &[
                        ("9 / 6", th.gold, "Полная классическая таблица: Фулл-Хаус ×9, Флеш ×6, Роял ×250"),
                        ("HOLD", th.accent2, "Отмеченные карты приподнимаются и сохраняются при обмене"),
                    ],
                    &[
                        ("1-5 / ↑", "Отметить карту (УДЕРЖАТЬ)"),
                        ("← / →", "Перемещать курсор / Менять ставку"),
                        ("Space", "Заменить невыбранные / Новая раздача"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: VIDEO POKER 9/6 (JACKS OR BETTER)",
                &[
                    "Ты получаешь 5 карт. Выбери, какие оставить ([1-5] или [←→] + [↑]).",
                    "Нажми [Space] — все остальные карты заменятся новыми из колоды.",
                    "Минимальная выигрышная комбинация — пара Валетов (J), Дам (Q), Королей (K) или Тузов (A).",
                    "Выплаты: Валеты+ ×1 · Две пары ×2 · Сет ×3 · Стрит ×4 · Флеш ×6",
                    "Фулл-Хаус ×9 · Каре ×25 · Стрит-Флеш ×50 · Роял-Флеш ×250!",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.bankroll
    }

    fn best(&self) -> i64 {
        self.best_bank
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_video_poker(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(VideoPokerGame::new(w, h))
}
