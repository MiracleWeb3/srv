//! Baccarat VIP (Punto Banco) — Official 3rd-card drawing tableau, huge side-by-side
//! Player vs Banker zones, sequential card reveal, clean bead-road history strip, and clear Russian buttons.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::sprite::ParticlePool;
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, clamp_bet_to_bank, draw_anim_card, draw_card_slot, draw_felt_backdrop,
    draw_result_banner, draw_shoe, felt_colors, play_bottom_row, step_bet, AnimCard, FeltStyle,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BetSide {
    Player,
    Banker,
    Tie,
}

impl BetSide {
    fn label_ru(self) -> &'static str {
        match self {
            BetSide::Player => "ИГРОК (1:1)",
            BetSide::Banker => "БАНКИР (0.95:1)",
            BetSide::Tie => "НИЧЬЯ (8:1)",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Dealing,
    Ready,
}

fn bac_val(c: Card) -> i32 {
    match c.rank {
        14 => 1,
        10..=13 => 0,
        r => r as i32,
    }
}

fn bac_total(cards: &[AnimCard]) -> i32 {
    cards.iter().map(|c| bac_val(c.card)).sum::<i32>() % 10
}

pub struct BaccaratGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    shoe: Vec<Card>,
    player_cards: Vec<AnimCard>,
    banker_cards: Vec<AnimCard>,
    reveal_queue: Vec<(bool, Card)>, // (is_player, card)
    reveal_timer: f32,
    phase: Phase,
    selected_side: BetSide,
    active_side: BetSide,
    active_bet: i64,
    bankroll: i64,
    bet: i64,
    best_bank: i64,
    history: Vec<BetSide>,
    banner_title: String,
    banner_sub: String,
    banner_col: Rgb,
    ever_played: bool,
    show_help: bool,
    t: f32,
    particles: ParticlePool,
}

impl BaccaratGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("velvet")];
        let mut rng = Rng::from_time();
        let shoe = standard_deck(8, &mut rng);
        Self {
            w,
            h,
            theme: th,
            rng,
            shoe,
            player_cards: vec![
                AnimCard::settled(Card { rank: 9, suit: Suit::Hearts }, false),
                AnimCard::settled(Card { rank: 10, suit: Suit::Spades }, false),
            ],
            banker_cards: vec![
                AnimCard::settled(Card { rank: 7, suit: Suit::Diamonds }, false),
                AnimCard::settled(Card { rank: 13, suit: Suit::Clubs }, false),
            ],
            reveal_queue: Vec::new(),
            reveal_timer: 0.0,
            phase: Phase::Start,
            selected_side: BetSide::Player,
            active_side: BetSide::Player,
            active_bet: 100,
            bankroll: 1000,
            bet: 100,
            best_bank: 1000,
            history: vec![BetSide::Player, BetSide::Banker, BetSide::Player],
            banner_title: String::new(),
            banner_sub: String::new(),
            banner_col: th.gold,
            ever_played: false,
            show_help: false,
            t: 0.0,
            particles: ParticlePool::new(),
        }
    }

    fn pull(&mut self) -> Card {
        if self.shoe.len() < 24 {
            self.shoe = standard_deck(8, &mut self.rng);
        }
        self.shoe.pop().unwrap_or(Card { rank: 5, suit: Suit::Hearts })
    }

    fn deal_coup(&mut self, sfx: &mut Sfx) {
        if self.bankroll < 25 {
            self.bankroll = 1000;
            self.bet = 100;
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.bankroll -= self.bet;
        self.active_bet = self.bet;
        self.active_side = self.selected_side;
        self.ever_played = true;
        self.player_cards.clear();
        self.banker_cards.clear();
        self.banner_title.clear();
        self.banner_sub.clear();

        // Precompute authentic Punto Banco sequence for smooth 1-by-1 animated reveal
        let p1 = self.pull();
        let b1 = self.pull();
        let p2 = self.pull();
        let b2 = self.pull();
        let p_sum = (bac_val(p1) + bac_val(p2)) % 10;
        let b_sum = (bac_val(b1) + bac_val(b2)) % 10;

        let mut seq = vec![(true, p1), (false, b1), (true, p2), (false, b2)];
        if p_sum < 8 && b_sum < 8 {
            if p_sum <= 5 {
                let p3 = self.pull();
                let p3v = bac_val(p3);
                seq.push((true, p3));
                let banker_draws = match b_sum {
                    0..=2 => true,
                    3 => p3v != 8,
                    4 => (2..=7).contains(&p3v),
                    5 => (4..=7).contains(&p3v),
                    6 => (6..=7).contains(&p3v),
                    _ => false,
                };
                if banker_draws {
                    seq.push((false, self.pull()));
                }
            } else if b_sum <= 5 {
                seq.push((false, self.pull()));
            }
        }

        // Reverse so pop() deals in exact order
        seq.reverse();
        self.reveal_queue = seq;
        self.phase = Phase::Dealing;
        self.reveal_timer = 0.0;
        sfx.play(SfxKind::Chip);
    }

    fn finish_coup(&mut self, sfx: &mut Sfx) {
        let p_tot = bac_total(&self.player_cards);
        let b_tot = bac_total(&self.banker_cards);
        let winner = if p_tot > b_tot {
            BetSide::Player
        } else if b_tot > p_tot {
            BetSide::Banker
        } else {
            BetSide::Tie
        };

        self.history.push(winner);
        if self.history.len() > 18 {
            self.history.remove(0);
        }

        let natural = self.player_cards.len() == 2
            && self.banker_cards.len() == 2
            && (p_tot >= 8 || b_tot >= 8);
        let nat_tag = if natural { " · НАТУРАЛЬНАЯ!" } else { "" };

        if winner == self.active_side {
            let profit = match winner {
                BetSide::Player => self.active_bet,
                BetSide::Banker => (self.active_bet * 95 + 50) / 100,
                BetSide::Tie => self.active_bet * 8,
            };
            self.bankroll += self.active_bet + profit;
            self.best_bank = self.best_bank.max(self.bankroll);
            self.banner_title = format!("✓ ВЫИГРЫШ! +{} ₽{}", fmt_num(profit), nat_tag);
            self.banner_sub = format!("Игрок: {}  против  Банкира: {}", p_tot, b_tot);
            self.banner_col = if winner == BetSide::Tie { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.72,
                28,
                26.0,
                self.theme.gold,
                self.theme.good,
                18.0,
            );
            sfx.play(SfxKind::Win);
        } else if winner == BetSide::Tie && self.active_side != BetSide::Tie {
            self.bankroll += self.active_bet;
            self.banner_title = "─ НИЧЬЯ · СТАВКА ВОЗВРАЩЕНА".into();
            self.banner_sub = format!("Обе стороны набрали по {}", p_tot);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            let w_ru = match winner {
                BetSide::Player => "ПОБЕДИЛ ИГРОК",
                BetSide::Banker => "ПОБЕДИЛ БАНКИР",
                BetSide::Tie => "НИЧЬЯ",
            };
            self.banner_title = format!("✕ {} · -{} ₽", w_ru, fmt_num(self.active_bet));
            self.banner_sub = format!("Игрок: {}  против  Банкира: {}", p_tot, b_tot);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.phase = Phase::Ready;
    }

    fn cycle_side(&mut self, dir: i32) {
        self.selected_side = match (self.selected_side, dir > 0) {
            (BetSide::Player, true) => BetSide::Banker,
            (BetSide::Banker, true) => BetSide::Tie,
            (BetSide::Tie, true) => BetSide::Player,
            (BetSide::Player, false) => BetSide::Tie,
            (BetSide::Banker, false) => BetSide::Player,
            (BetSide::Tie, false) => BetSide::Banker,
        };
    }
}

impl Game for BaccaratGame {
    fn title(&self) -> &str {
        "Baccarat VIP"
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
            self.history.clear();
            self.deal_coup(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.deal_coup(sfx);
                }
            }
            Phase::Dealing => {
                if matches!(key, Key::Space | Key::Enter) {
                    // Instant reveal remaining cards
                    while let Some((is_p, card)) = self.reveal_queue.pop() {
                        if is_p {
                            self.player_cards.push(AnimCard::new(card, false));
                        } else {
                            self.banker_cards.push(AnimCard::new(card, false));
                        }
                    }
                    self.finish_coup(sfx);
                }
            }
            Phase::Ready => match key {
                Key::Space | Key::Enter => self.deal_coup(sfx),
                Key::Left => {
                    self.cycle_side(-1);
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.cycle_side(1);
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(1) => {
                    self.selected_side = BetSide::Player;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(2) => {
                    self.selected_side = BetSide::Banker;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(3) => {
                    self.selected_side = BetSide::Tie;
                    sfx.play(SfxKind::Select);
                }
                Key::Up => {
                    self.bet = step_bet(self.bet, 1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Down => {
                    self.bet = step_bet(self.bet, -1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        for c in &mut self.player_cards {
            c.step(dt);
        }
        for c in &mut self.banker_cards {
            c.step(dt);
        }

        if self.phase == Phase::Dealing {
            self.reveal_timer -= dt;
            if self.reveal_timer <= 0.0 {
                if let Some((is_p, card)) = self.reveal_queue.pop() {
                    if is_p {
                        self.player_cards.push(AnimCard::new(card, false));
                    } else {
                        self.banker_cards.push(AnimCard::new(card, false));
                    }
                    sfx.play(SfxKind::Card);
                    self.reveal_timer = 0.14;
                } else {
                    self.finish_coup(sfx);
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Emerald);
        let (felt_c, felt_e) = felt_colors(th, FeltStyle::Emerald);

        let stats = [
            ("БАНК", format!("{} ₽", fmt_num(self.bankroll)), th.gold),
            ("СТАВКА", format!("{} ₽", fmt_num(self.bet)), th.accent),
            ("ВЫБОР", self.selected_side.label_ru().to_string(), th.accent2),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_bank)), th.good),
        ];
        draw_top_stats(canvas, th, "♦ BACCARAT VIP", &stats, None);
        draw_shoe(canvas, th, self.shoe.len());

        // Clean Bead-Road History Strip right below top bar
        let hist_r = 2usize;
        if !self.history.is_empty() && canvas.w >= 60 {
            let lbl = "ИСТОРИЯ:";
            let total_w = lbl.chars().count() + 1 + self.history.len() * 4;
            let mut hx = canvas.w.saturating_sub(total_w) / 2;
            canvas.put_text(hx, hist_r, lbl, th.muted, None, false);
            hx += lbl.chars().count() + 2;
            for &h in &self.history {
                let (ch, col) = match h {
                    BetSide::Player => ("И", rgb(82, 162, 232)),
                    BetSide::Banker => ("Б", rgb(216, 86, 98)),
                    BetSide::Tie => ("Н", th.gold),
                };
                if hx + 4 < canvas.w {
                    let used = canvas.put_pill(hx, hist_r, ch, th.bg, col, true);
                    hx += used + 1;
                }
            }
        }

        let top_y = 4usize;
        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let half_w = (canvas.w.saturating_sub(8)) / 2;
        let shoe_col = canvas.w.saturating_sub(14);
        let shoe_row = 3usize;

        // Reserve 5 rows at bottom of felt for the 3 clean betting boxes (ИГРОК / НИЧЬЯ / БАНКИР)
        let bet_box_h = if avail_h >= 24 { 5 } else { 3 };
        let cards_zone_h = avail_h.saturating_sub(bet_box_h + 6).max(6);
        let (cw, ch) = pick_card_size(half_w.saturating_sub(4), cards_zone_h, 3);
        let gap = if cw >= 15 { 2 } else { 1 };

        let card_r = top_y + 2;
        let p_tot = bac_total(&self.player_cards);
        let b_tot = bac_total(&self.banker_cards);
        let p_col = rgb(104, 194, 242);
        let b_col = rgb(232, 108, 118);

        // --- LEFT HALF: PLAYER ---
        let p_x0 = 4usize;
        let p_badge = format!(" ИГРОК  ·  {} ", p_tot);
        let p_bx = p_x0 + half_w.saturating_sub(p_badge.chars().count() + 2) / 2;
        canvas.put_pill(p_bx, top_y, &p_badge, p_col, lerp_rgb(th.panel, p_col, 0.16), true);

        let (ps, pstep) = card_row_layout(p_x0, half_w, cw, gap, self.player_cards.len().max(2));
        for i in 0..self.player_cards.len().max(2) {
            if let Some(&ac) = self.player_cards.get(i) {
                let hi = if self.phase == Phase::Ready && p_tot > b_tot { Some(p_col) } else { None };
                draw_anim_card(canvas, ps + i * pstep, card_r, shoe_col, shoe_row, cw, ch, ac, hi);
            } else {
                draw_card_slot(canvas, ps + i * pstep, card_r, cw, ch, th.border, lerp_rgb(felt_e, felt_c, 0.3), "");
            }
        }

        // Subtle center divider line
        let mid_x = canvas.w / 2;
        for r in top_y..(card_r + ch) {
            canvas.put_char(mid_x, r, '│', lerp_rgb(felt_c, th.border, 0.45), None, false);
        }

        // --- RIGHT HALF: BANKER ---
        let b_x0 = mid_x + 2;
        let b_w = canvas.w.saturating_sub(b_x0 + 4);
        let b_badge = format!(" БАНКИР  ·  {} ", b_tot);
        let b_bx = b_x0 + b_w.saturating_sub(b_badge.chars().count() + 2) / 2;
        canvas.put_pill(b_bx, top_y, &b_badge, b_col, lerp_rgb(th.panel, b_col, 0.16), true);

        let (bs, bstep) = card_row_layout(b_x0, b_w, cw, gap, self.banker_cards.len().max(2));
        for i in 0..self.banker_cards.len().max(2) {
            if let Some(&ac) = self.banker_cards.get(i) {
                let hi = if self.phase == Phase::Ready && b_tot > p_tot { Some(b_col) } else { None };
                draw_anim_card(canvas, bs + i * bstep, card_r, shoe_col, shoe_row, cw, ch, ac, hi);
            } else {
                draw_card_slot(canvas, bs + i * bstep, card_r, cw, ch, th.border, lerp_rgb(felt_e, felt_c, 0.3), "");
            }
        }

        // --- RESULT BANNER ---
        let boxes_r = bot_y.saturating_sub(bet_box_h);
        if self.phase == Phase::Ready && !self.banner_title.is_empty() {
            let br = ((card_r + ch) + boxes_r) / 2;
            draw_result_banner(canvas, th, br, &self.banner_title, &self.banner_sub, self.banner_col);
        }

        // --- 3 BIG BETTING BOXES (ИГРОК / БАНКИР / НИЧЬЯ) ---
        let box_w = ((canvas.w.saturating_sub(10)) / 3).clamp(14, 42);
        let total_bw = box_w * 3 + 4;
        let start_bx = canvas.w.saturating_sub(total_bw) / 2;
        let options = [
            (BetSide::Player, "[1] ИГРОК", "Выплата 1 : 1", p_col),
            (BetSide::Banker, "[2] БАНКИР", "Выплата 0.95 : 1", b_col),
            (BetSide::Tie, "[3] НИЧЬЯ", "Выплата 8 : 1", th.gold),
        ];
        for (idx, &(side, title, odds, col)) in options.iter().enumerate() {
            let bx = start_bx + idx * (box_w + 2);
            let sel = self.selected_side == side;
            let bg = if sel { lerp_rgb(th.panel, col, 0.22) } else { lerp_rgb(th.bg2, th.panel, 0.65) };
            let bdr = if sel { th.gold } else { th.border };
            if sel {
                canvas.draw_focus_panel(bx, boxes_r, box_w, bet_box_h, bg, bdr);
            } else {
                canvas.draw_panel(bx, boxes_r, box_w, bet_box_h, bg, bdr, None, false);
            }
            canvas.put_text_centered(bx + 1, box_w - 2, boxes_r + 1, title, if sel { th.gold } else { col }, Some(bg), true);
            if bet_box_h >= 4 {
                canvas.put_text_centered(bx + 1, box_w - 2, boxes_r + 2, odds, th.muted, Some(bg), false);
            }
            if bet_box_h >= 5 && sel {
                let chip_s = format!("● СТАВКА: {} ₽", fmt_num(self.bet));
                canvas.put_text_centered(bx + 1, box_w - 2, boxes_r + 3, &chip_s, th.text, Some(bg), true);
            }
            if sel && canvas.w >= 120 && bet_box_h >= 5 {
                draw_chip_stack_px(canvas, (bx + 4) as i32, ((boxes_r + 3) * 2) as i32, self.bet, "");
            }
        }

        self.particles.render(canvas);

        match self.phase {
            Phase::Ready => {
                if self.bankroll < 25 {
                    let btns = [ActionBtn::primary("Space / R", "НОВЫЕ 1 000 ₽", th.gold)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let bet_s = format!("СТАВКА: {} ₽", fmt_num(self.bet));
                    let btns = [
                        ActionBtn::normal("←/→", "ИГРОК / БАНКИР / НИЧЬЯ", th.accent2),
                        ActionBtn::normal("↑/↓", &bet_s, th.gold),
                        ActionBtn::primary("Space", "РАЗДАТЬ", th.good),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::Dealing => {
                let btns = [ActionBtn::normal("Space", "ОТКРЫТЬ СРАЗУ", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "BACCARAT VIP",
                    "Угадай, чья сумма карт окажется ближе к 9 — Игрока или Банкира!",
                    &[
                        ("9", th.gold, "Считается последняя цифра суммы (например, 7+6 = 3)"),
                        ("8 / 9", th.good, "Натуральная комбинация с 2 карт сразу закрывает раунд"),
                    ],
                    &[
                        ("← / → / 1-3", "Выбрать сторону: Игрок, Банкир или Ничья"),
                        ("↑ / ↓", "Изменить размер ставки"),
                        ("Space", "Раздать карты"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: BACCARAT VIP (ПУНТО БАНКО)",
                &[
                    "Карты 2–9 = по номиналу; Туз = 1; 10, J, Q, K = 0 очков.",
                    "Учитывается только последняя цифра суммы (например, 8 + 7 = 5).",
                    "Побеждает сторона, чья сумма ближе к 9. При 8 или 9 сразу — Натуральная.",
                    "Третья карта добирается автоматически по официальной таблице Пунто Банко.",
                    "Выплаты: Игрок 1:1, Банкир 0.95:1 (комиссия 5%), Ничья 8:1.",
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

pub fn create_baccarat(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(BaccaratGame::new(w, h))
}
