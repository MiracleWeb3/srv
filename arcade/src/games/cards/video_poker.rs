//! Video Poker 9/6 (Jacks or Better) — 5 GIANT cards across the full screen,
//! crisp golden ОСТАВИТЬ badges, lifted held cards, and clean horizontal Russian paytable.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::mesh_box;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText};
use crate::engine::sprite::ParticlePool;
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_rank_suit, card_row_layout, card_row_span, clamp_bet_to_bank, draw_anim_card,
    draw_beveled_box_hd, draw_felt_backdrop, draw_hand_glow, draw_result_banner, ease_out_cubic,
    emit_ambient_motes, emit_button_row, emit_card_shoe, emit_chip_cluster, emit_help_modal,
    emit_hud_banner, emit_hud_pill, emit_start_modal, eval_5, handle_zoom_key, play_bottom_row,
    setup_card_table, step_bet, step_cam_zoom, AnimCard, FeltStyle, PokerCat,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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

const PAYTABLE_EN: &[&str] = &[
    "ROYAL FLUSH",
    "STR. FLUSH",
    "4 OF A KIND",
    "FULL HOUSE",
    "FLUSH",
    "STRAIGHT",
    "3 OF A KIND",
    "TWO PAIR",
    "JACKS+",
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
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    banner_title_en: String,
    banner_sub_en: String,
    banner_col: Rgb,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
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
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            banner_title_en: String::new(),
            banner_sub_en: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
        self.banner_title_en.clear();
        self.banner_sub_en.clear();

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
            let name_en = PAYTABLE_EN[pay_idx];
            let payout = self.bet * mult;
            self.bankroll += payout;
            self.best_bank = self.best_bank.max(self.bankroll);
            self.banner_title = format!("★ {}! ×{}  ·  +{} ₽", name, mult, fmt_num(payout));
            self.banner_sub = format!("Чистая прибыль: +{} ₽", fmt_num(payout - self.bet));
            self.banner_title_en = format!("★ {}! ×{}  ·  +{}", name_en, mult, fmt_num(payout));
            self.banner_sub_en = format!("Net profit: +{}", fmt_num(payout - self.bet));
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
            self.particles3d.spawn_sparks(
                &mut self.rng,
                Vec3::new(0.0, 0.6, 0.0),
                if mult >= 9 { 42 } else { 22 },
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        } else {
            self.banner_title = format!("✕ НЕТ КОМБИНАЦИИ · -{} ₽", fmt_num(self.bet));
            self.banner_sub = if self.bankroll < 25 {
                "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into()
            } else {
                "Нужна пара от Валетов и выше".into()
            };
            self.banner_title_en = format!("✕ NO PAYOUT · -{}", fmt_num(self.bet));
            self.banner_sub_en = if self.bankroll < 25 {
                "Out of credits — press [Space] or [R] for fresh 1,000".into()
            } else {
                "Need a pair of Jacks or Better".into()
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(id) if (100..105).contains(&id) => {
                if self.phase == Phase::Hold {
                    let i = (id - 100) as usize;
                    self.cursor = i;
                    self.held[i] = !self.held[i];
                    sfx.play(SfxKind::Chip);
                }
            }
            HitAction::Custom(20) => {
                if self.phase == Phase::Hold {
                    self.held = [false; 5];
                    sfx.play(SfxKind::Select);
                }
            }
            HitAction::Custom(21) => {
                if self.phase == Phase::Hold {
                    self.held = [true; 5];
                    sfx.play(SfxKind::Chip);
                }
            }
            HitAction::Custom(10) => {
                self.bet = step_bet(self.bet, -1, self.bankroll);
                sfx.play(SfxKind::Chip);
            }
            HitAction::Custom(11) => {
                self.bet = step_bet(self.bet, 1, self.bankroll);
                sfx.play(SfxKind::Chip);
            }
            _ => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if handle_zoom_key(&mut self.target_zoom, key) {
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let active_pay = self.current_pay_idx();
        let win_glow = if active_pay.is_some() { 1.0 } else { 0.35 };
        let pulse = 0.80 + 0.20 * (self.t * 4.2).sin().abs();

        // Retro-futuristic glowing cabinet Table3D
        setup_card_table(
            scene,
            th,
            rgb(18, 28, 52),
            rgb(78, 126, 178),
            if active_pay.is_some() { rgb(252, 212, 114) } else { rgb(144, 212, 255) },
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );

        // Twin glowing retro-cabinet light towers flanking the deck
        for &sx in &[-5.5f32, 5.5] {
            let p_col = if active_pay.is_some() { th.gold } else { rgb(98, 202, 250) };
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(sx, 0.0, -2.6),
                radius: 0.75,
                height: 1.8,
            });
            let tower = mesh_box(0.72, 1.75, 0.72, 3, p_col, MaterialRamp::Metal, 0.36 * win_glow);
            scene.emit_mesh(&tower, Vec3::new(sx, 0.88, -2.6), 0.0, 1.0, 0.84, None);
            scene.add_light(PointLight {
                pos: Vec3::new(sx, 1.9, -2.4),
                color: p_col,
                radius: 6.5,
                intensity: 1.15 * pulse * win_glow,
            });
            scene.emit_world_glow(Vec3::new(sx, 1.3, -2.6), 2.1, p_col, 0.22 * pulse);
        }

        emit_card_shoe(
            scene,
            Vec3::new(4.9, 0.0, 2.3),
            -0.25,
            rgb(52, 72, 108),
            rgb(112, 216, 252),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(-4.8, 0.0, 2.4),
            self.bankroll,
            rgb(246, 206, 98),
            rgb(96, 204, 248),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(0.0, 0.0, -2.4),
            self.bet,
            rgb(112, 224, 186),
            rgb(248, 198, 92),
        );
        emit_ambient_motes(
            scene,
            self.t,
            20,
            5.6,
            3.4,
            if active_pay.is_some() { th.gold } else { rgb(124, 216, 252) },
        );
        self.particles3d.render(scene);

        // Top HUD bar
        CardHud::top_bar(
            scene,
            th,
            tr(lang, "♣ ВИДЕОПОКЕР 9/6", "♣ VIDEO POKER 9/6"),
            format!(
                "{}: {}  ·  {}: {}",
                tr(lang, "БАНК", "CREDITS"),
                fmt_num(self.bankroll),
                tr(lang, "СТАВКА", "BET"),
                fmt_num(self.bet)
            ),
            format!("{}: {}", tr(lang, "РЕКОРД", "BEST"), fmt_num(self.best_bank)),
        );

        // 2-row Paytable strip
        scene.hud_box(HudBox {
            x: 0.04,
            y: 0.092,
            w: 0.92,
            h: 0.132,
            bg: rgb(16, 20, 34),
            border: Some(if active_pay.is_some() { th.gold } else { rgb(84, 114, 158) }),
            alpha: 0.90,
            radius: 6.0,
        });
        let rows_def: [(usize, usize, f32); 2] = [(0, 5, 0.130), (5, 9, 0.188)];
        for &(from, to, ry) in &rows_def {
            let count = (to - from) as f32;
            let col_w = 0.88 / count;
            for (k, idx) in (from..to).enumerate() {
                let (name_ru, mult) = PAYTABLE[idx];
                let name = match lang {
                    Lang::Ru => name_ru,
                    Lang::En => PAYTABLE_EN[idx],
                };
                let cx = 0.06 + (k as f32 + 0.5) * col_w;
                let lit = active_pay == Some(idx);
                if lit {
                    scene.hud_box(HudBox {
                        x: cx - col_w * 0.46,
                        y: ry - 0.022,
                        w: col_w * 0.92,
                        h: 0.044,
                        bg: th.gold,
                        border: Some(rgb(255, 248, 200)),
                        alpha: 0.95,
                        radius: 4.0,
                    });
                }
                scene.hud_text(HudText {
                    x: cx,
                    y: ry,
                    text: format!("{} ×{}", name, mult),
                    color: if lit {
                        th.bg
                    } else if idx <= 2 {
                        rgb(248, 208, 108)
                    } else {
                        rgb(168, 212, 242)
                    },
                    size: 11.5,
                    bold: lit || idx == 0,
                    align: HudAlign::Center,
                });
            }
        }

        // 5 Large clickable playing cards (clicking toggles HOLD with lifted golden border!)
        let card_w = 0.140f32;
        let card_h = 0.285f32;
        let gap = 0.024f32;
        let total_w = 5.0 * card_w + 4.0 * gap;
        let x0 = 0.5 - total_w * 0.5;
        let base_y = 0.365f32;
        for i in 0..5 {
            let cx = x0 + i as f32 * (card_w + gap);
            let k = ease_out_cubic(self.cards[i].anim);
            let slide_x = 0.85 + (cx - 0.85) * k;
            let slide_y = 0.20 + (base_y - 0.20) * k;
            let is_held = self.held[i];
            let rs = card_rank_suit(self.cards[i].card);
            let hit = if self.phase == Phase::Hold {
                Some(HitAction::Custom(100 + i as u32))
            } else {
                None
            };
            CardHud::playing_card(
                scene,
                slide_x,
                slide_y,
                card_w,
                card_h,
                &rs,
                self.cards[i].card.suit.is_red(),
                self.cards[i].face_down,
                is_held,
                hit,
            );
            if is_held {
                emit_hud_pill(
                    scene,
                    slide_x + card_w * 0.5,
                    slide_y - 0.044,
                    card_w * 0.82,
                    0.036,
                    tr(lang, "УДЕРЖАТЬ", "HOLD"),
                    th.bg,
                    th.gold,
                    Some(rgb(255, 244, 186)),
                    true,
                );
            } else if self.phase == Phase::Hold && self.cursor == i {
                scene.hud_text(HudText {
                    x: slide_x + card_w * 0.5,
                    y: slide_y - 0.025,
                    text: "▼".into(),
                    color: th.accent2,
                    size: 14.0,
                    bold: true,
                    align: HudAlign::Center,
                });
            }
            scene.hud_text(HudText {
                x: slide_x + card_w * 0.5,
                y: base_y + card_h + 0.024,
                text: format!("[{}]", i + 1),
                color: if is_held { th.gold } else { th.muted },
                size: 12.0,
                bold: is_held,
                align: HudAlign::Center,
            });
        }

        // Live hand status or Result Banner
        if self.phase == Phase::Result && !self.banner_title.is_empty() {
            let (bt, bs) = match lang {
                Lang::Ru => (self.banner_title.as_str(), self.banner_sub.as_str()),
                Lang::En => (
                    if self.banner_title_en.is_empty() {
                        self.banner_title.as_str()
                    } else {
                        self.banner_title_en.as_str()
                    },
                    self.banner_sub_en.as_str(),
                ),
            };
            emit_hud_banner(scene, th, 0.765, bt, bs, self.banner_col);
        } else if self.phase == Phase::Hold {
            let msg = if let Some(idx) = active_pay {
                let (n_ru, mult) = PAYTABLE[idx];
                let name = if lang == Lang::Ru { n_ru } else { PAYTABLE_EN[idx] };
                format!(
                    "★ {}: {} (×{} → {})",
                    tr(lang, "РУКА", "HAND"),
                    name,
                    mult,
                    fmt_num(self.bet * mult)
                )
            } else {
                tr(
                    lang,
                    "Нажми на карты (или 1–5) чтобы удержать, затем ОБМЕНЯТЬ",
                    "Click cards (or 1–5) to HOLD, then press DRAW",
                )
                .to_string()
            };
            emit_hud_pill(
                scene,
                0.5,
                0.765,
                0.68,
                0.048,
                msg,
                if active_pay.is_some() { th.gold } else { th.accent2 },
                th.panel,
                Some(if active_pay.is_some() { th.gold } else { th.border }),
                active_pay.is_some(),
            );
        }

        // Bottom buttons
        match self.phase {
            Phase::Hold => {
                let btns = vec![
                    (tr(lang, "СБРОСИТЬ ВСЕ", "CLEAR HOLDS").to_string(), HitAction::Custom(20), th.muted, false),
                    (tr(lang, "ОБМЕНЯТЬ [Space]", "DRAW [Space]").to_string(), HitAction::Key(Key::Space), th.good, true),
                    (tr(lang, "ОСТАВИТЬ ВСЕ", "HOLD ALL").to_string(), HitAction::Custom(21), th.gold, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Result => {
                let deal_lbl = if self.bankroll < 25 {
                    tr(lang, "НОВЫЕ 1 000 [Space]", "FRESH 1,000 [Space]").to_string()
                } else {
                    tr(lang, "НОВАЯ РАЗДАЧА [Space]", "DEAL [Space]").to_string()
                };
                let btns = vec![
                    (tr(lang, "− СТАВКА [←]", "− BET [←]").to_string(), HitAction::Custom(10), th.accent2, false),
                    (deal_lbl, HitAction::Key(Key::Space), th.good, true),
                    (tr(lang, "+ СТАВКА [→]", "+ BET [→]").to_string(), HitAction::Custom(11), th.gold, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Start => {
                emit_start_modal(
                    scene,
                    th,
                    lang,
                    tr(lang, "♣ ВИДЕОПОКЕР 9/6", "♣ VIDEO POKER 9/6"),
                    tr(
                        lang,
                        "Оставь нужные карты, замени остальные — пара от Валетов уже выигрыш!",
                        "Hold any cards, draw replacements — Jacks or Better pays up to 250×!",
                    ),
                    &[
                        ("1-5 / Click", tr(lang, "Удержать / снять карту", "Toggle HOLD on any card")),
                        ("Space / Click", tr(lang, "Обменять / Раздать", "Draw / Deal")),
                        ("← / →", tr(lang, "Изменить ставку", "Adjust bet")),
                        ("+ / -", tr(lang, "Приблизить / отдалить стол", "Camera zoom")),
                    ],
                );
            }
        }

        if self.show_help {
            emit_help_modal(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: VIDEO POKER 9/6", "RULES: VIDEO POKER 9/6"),
                &[
                    tr(lang, "Нажми на карты (или 1–5), чтобы поднять и удержать их.", "Click cards (or press 1–5) to lift and HOLD them."),
                    tr(lang, "Нажми [Space] — остальные карты заменятся новыми.", "Press [Space] or DRAW to replace unheld cards."),
                    tr(lang, "Минимальный выигрыш — пара Валетов (J) и выше.", "Minimum winning hand is a pair of Jacks or higher."),
                    tr(lang, "Фулл-Хаус ×9 · Флеш ×6 · Каре ×25 · Роял-Флеш ×250!", "Full House ×9 · Flush ×6 · 4-of-a-Kind ×25 · Royal Flush ×250!"),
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
