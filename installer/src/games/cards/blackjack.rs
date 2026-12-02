//! Blackjack 21 — Calm emerald-felt luxury flagship with giant readable cards,
//! smooth deal animations, soft-Ace scoring, Double Down, Split, and big Russian buttons.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, clamp_bet_to_bank, draw_anim_card, draw_felt_backdrop,
    draw_hand_glow, draw_result_banner, draw_shoe, draw_table_arc_hd, felt_colors,
    play_bottom_row, step_bet, AnimCard, FeltStyle, BET_STEPS,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    PlayerTurn,
    DealerTurn,
    RoundEnd,
}

#[derive(Clone)]
struct BjHand {
    cards: Vec<AnimCard>,
    bet: i64,
    doubled: bool,
    outcome: Option<(&'static str, i64, Rgb)>,
}

impl BjHand {
    fn total_and_soft(&self) -> (i32, bool) {
        let mut sum = 0i32;
        let mut aces = 0i32;
        for ac in &self.cards {
            if ac.face_down {
                continue;
            }
            if ac.card.rank == 14 {
                aces += 1;
                sum += 11;
            } else {
                sum += ac.card.bj_value();
            }
        }
        while sum > 21 && aces > 0 {
            sum -= 10;
            aces -= 1;
        }
        (sum, aces > 0 && sum <= 21)
    }

    fn is_natural_bj(&self) -> bool {
        self.cards.len() == 2 && self.total_and_soft().0 == 21
    }

    fn label_score(&self) -> String {
        let (tot, soft) = self.total_and_soft();
        if self.is_natural_bj() {
            "★ БЛЭКДЖЕК 21 (3:2)".into()
        } else if tot > 21 {
            format!("✕ ПЕРЕБОР ({})", tot)
        } else if soft && tot < 21 {
            format!("МЯГК. {} / {} (ТУЗ)", tot - 10, tot)
        } else if tot == 21 {
            "★ 21!".into()
        } else {
            format!("{}", tot)
        }
    }
}

pub struct BlackjackGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    shoe: Vec<Card>,
    dealer: Vec<AnimCard>,
    hands: Vec<BjHand>,
    active_hand: usize,
    phase: Phase,
    bankroll: i64,
    bet: i64,
    insurance_bet: i64,
    best_bank: i64,
    streak: i32,
    ever_played: bool,
    show_help: bool,
    dealer_timer: f32,
    t: f32,
    banner_title: String,
    banner_sub: String,
    banner_col: Rgb,
    particles: ParticlePool,
    popups: PopupManager,
}

impl BlackjackGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("velvet")];
        let mut rng = Rng::from_time();
        let shoe = standard_deck(6, &mut rng);
        // Calm live preview cards on the start screen
        let demo_dealer = vec![
            AnimCard::settled(Card { rank: 13, suit: Suit::Spades }, false),
            AnimCard::settled(Card { rank: 9, suit: Suit::Diamonds }, true),
        ];
        let demo_player = vec![
            AnimCard::settled(Card { rank: 14, suit: Suit::Hearts }, false),
            AnimCard::settled(Card { rank: 12, suit: Suit::Spades }, false),
        ];
        Self {
            w,
            h,
            theme: th,
            rng,
            shoe,
            dealer: demo_dealer,
            hands: vec![BjHand {
                cards: demo_player,
                bet: 100,
                doubled: false,
                outcome: None,
            }],
            active_hand: 0,
            phase: Phase::Start,
            bankroll: 1000,
            bet: 100,
            insurance_bet: 0,
            best_bank: 1000,
            streak: 0,
            ever_played: false,
            show_help: false,
            dealer_timer: 0.0,
            t: 0.0,
            banner_title: String::new(),
            banner_sub: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn draw_card_from_shoe(&mut self) -> Card {
        if self.shoe.len() < 48 {
            self.shoe = standard_deck(6, &mut self.rng);
            self.popups.push(
                self.w as f32 * 0.5,
                4.0,
                "Новая колода (6 шт.)",
                self.theme.bg,
                self.theme.accent2,
            );
        }
        self.shoe.pop().unwrap_or(Card { rank: 10, suit: Suit::Spades })
    }

    fn can_double(&self) -> bool {
        if self.phase != Phase::PlayerTurn {
            return false;
        }
        let Some(h) = self.hands.get(self.active_hand) else {
            return false;
        };
        h.cards.len() == 2 && self.bankroll >= h.bet
    }

    fn can_split(&self) -> bool {
        if self.phase != Phase::PlayerTurn || self.hands.len() != 1 {
            return false;
        }
        let h = &self.hands[0];
        h.cards.len() == 2
            && h.cards[0].card.bj_value() == h.cards[1].card.bj_value()
            && self.bankroll >= h.bet
    }

    fn can_insure(&self) -> bool {
        if self.phase != Phase::PlayerTurn || self.insurance_bet > 0 || self.hands.len() != 1 {
            return false;
        }
        let ins_cost = (self.hands[0].bet / 2).max(1);
        self.hands[0].cards.len() == 2
            && self.dealer.first().map(|c| c.card.rank == 14).unwrap_or(false)
            && self.dealer.iter().any(|c| c.face_down)
            && self.bankroll >= ins_cost
    }

    fn take_insurance(&mut self, sfx: &mut Sfx) {
        if !self.can_insure() {
            return;
        }
        let cost = (self.hands[0].bet / 2).max(1);
        self.bankroll -= cost;
        self.insurance_bet = cost;
        sfx.play(SfxKind::Chip);
        self.popups.push(
            self.w as f32 * 0.5,
            (self.h as f32 * 0.46).max(5.0),
            format!("СТРАХОВКА {} ₽ (2:1)!", fmt_num(cost)),
            self.theme.bg,
            self.theme.gold,
        );
    }

    fn dealer_total(&self) -> (i32, bool) {
        let mut sum = 0i32;
        let mut aces = 0i32;
        for ac in &self.dealer {
            if ac.face_down {
                continue;
            }
            if ac.card.rank == 14 {
                aces += 1;
                sum += 11;
            } else {
                sum += ac.card.bj_value();
            }
        }
        while sum > 21 && aces > 0 {
            sum -= 10;
            aces -= 1;
        }
        (sum, aces > 0 && sum <= 21)
    }

    fn start_new_hand(&mut self, sfx: &mut Sfx) {
        if self.bankroll < 25 {
            self.bankroll = 1000;
            self.bet = 100;
            self.streak = 0;
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.bankroll -= self.bet;
        self.insurance_bet = 0;
        self.ever_played = true;
        self.banner_title.clear();
        self.banner_sub.clear();

        let p1 = self.draw_card_from_shoe();
        let d1 = self.draw_card_from_shoe();
        let p2 = self.draw_card_from_shoe();
        let d2 = self.draw_card_from_shoe();

        self.dealer = vec![AnimCard::new(d1, false), AnimCard::new(d2, true)];
        self.hands = vec![BjHand {
            cards: vec![AnimCard::new(p1, false), AnimCard::new(p2, false)],
            bet: self.bet,
            doubled: false,
            outcome: None,
        }];
        self.active_hand = 0;
        self.phase = Phase::PlayerTurn;
        sfx.play(SfxKind::Card);

        // Instant Natural Blackjack check
        if self.hands[0].is_natural_bj() {
            self.dealer[1].face_down = false;
            let dtot = self.dealer_total().0;
            if dtot == 21 {
                self.bankroll += self.bet;
                self.hands[0].outcome = Some(("НИЧЬЯ", 0, self.theme.accent2));
                self.banner_title = "─ НИЧЬЯ · ДВА БЛЭКДЖЕКА".into();
                self.banner_sub = "Ставка возвращена на баланс".into();
                self.banner_col = self.theme.accent2;
                sfx.play(SfxKind::Chip);
            } else {
                let profit = self.bet * 3 / 2;
                self.bankroll += self.bet + profit;
                self.streak += 1;
                self.best_bank = self.best_bank.max(self.bankroll);
                self.hands[0].outcome = Some(("БЛЭКДЖЕК 3:2", profit, self.theme.gold));
                self.banner_title = format!("★ БЛЭКДЖЕК! +{} ₽ (3 к 2)", fmt_num(profit));
                self.banner_sub = format!("У тебя 21 с раздачи · у дилера {}", dtot);
                self.banner_col = self.theme.gold;
                self.particles.burst(
                    &mut self.rng,
                    self.w as f32 * 0.5,
                    self.h as f32 * 0.9,
                    36,
                    30.0,
                    self.theme.gold,
                    self.theme.good,
                    22.0,
                );
                sfx.play(SfxKind::Win);
            }
            self.phase = Phase::RoundEnd;
            self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        }
    }

    fn hit(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        let card = self.draw_card_from_shoe();
        let hi = self.active_hand;
        self.hands[hi].cards.push(AnimCard::new(card, false));
        sfx.play(SfxKind::Card);

        let (tot, _) = self.hands[hi].total_and_soft();
        if tot >= 21 {
            if tot > 21 {
                sfx.play(SfxKind::Hit);
            }
            self.advance_hand_or_dealer(sfx);
        }
    }

    fn stand(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        sfx.play(SfxKind::Select);
        self.advance_hand_or_dealer(sfx);
    }

    fn double_down(&mut self, sfx: &mut Sfx) {
        if !self.can_double() {
            return;
        }
        let hi = self.active_hand;
        let extra = self.hands[hi].bet;
        self.bankroll -= extra;
        self.hands[hi].bet += extra;
        self.hands[hi].doubled = true;
        let card = self.draw_card_from_shoe();
        self.hands[hi].cards.push(AnimCard::new(card, false));
        sfx.play(SfxKind::Chip);
        self.popups.push(
            self.w as f32 * 0.5,
            (self.h as f32 * 0.52).max(5.0),
            "УДВОЕНИЕ ×2!",
            self.theme.bg,
            self.theme.gold,
        );
        self.advance_hand_or_dealer(sfx);
    }

    fn split(&mut self, sfx: &mut Sfx) {
        if !self.can_split() {
            return;
        }
        let base_bet = self.hands[0].bet;
        self.bankroll -= base_bet;
        let c2 = self.hands[0].cards.pop().unwrap();
        let n1 = self.draw_card_from_shoe();
        let n2 = self.draw_card_from_shoe();
        self.hands[0].cards.push(AnimCard::new(n1, false));
        self.hands.push(BjHand {
            cards: vec![c2, AnimCard::new(n2, false)],
            bet: base_bet,
            doubled: false,
            outcome: None,
        });
        self.active_hand = 0;
        sfx.play(SfxKind::Card);
        self.popups.push(
            self.w as f32 * 0.5,
            (self.h as f32 * 0.50).max(5.0),
            "СПЛИТ — 2 РУКИ!",
            self.theme.bg,
            self.theme.accent2,
        );
        if self.hands[0].total_and_soft().0 == 21 {
            self.advance_hand_or_dealer(sfx);
        }
    }

    fn advance_hand_or_dealer(&mut self, sfx: &mut Sfx) {
        if self.active_hand + 1 < self.hands.len() {
            self.active_hand += 1;
            if self.hands[self.active_hand].total_and_soft().0 == 21 {
                self.advance_hand_or_dealer(sfx);
            }
            return;
        }
        // Reveal dealer hole card
        for c in &mut self.dealer {
            c.face_down = false;
        }
        let any_alive = self.hands.iter().any(|h| h.total_and_soft().0 <= 21);
        if !any_alive {
            self.settle_all(sfx);
        } else {
            self.phase = Phase::DealerTurn;
            self.dealer_timer = 0.36;
        }
    }

    fn settle_all(&mut self, sfx: &mut Sfx) {
        let dtot = self.dealer_total().0;
        let dealer_nat_bj = self.dealer.len() == 2 && dtot == 21;
        let mut net: i64 = 0;
        let mut wins = 0usize;
        let mut pushes = 0usize;

        // Resolve optional Insurance side bet (pays 2:1 if dealer has natural 21)
        let mut ins_note = String::new();
        if self.insurance_bet > 0 {
            if dealer_nat_bj {
                let ins_profit = self.insurance_bet * 2;
                self.bankroll += self.insurance_bet + ins_profit;
                net += ins_profit;
                ins_note = format!(" · Страховка +{} ₽!", fmt_num(ins_profit));
            } else {
                net -= self.insurance_bet;
                ins_note = format!(" · Страховка -{} ₽", fmt_num(self.insurance_bet));
            }
        }

        for h in &mut self.hands {
            let ptot = h.total_and_soft().0;
            if ptot > 21 {
                h.outcome = Some(("ПЕРЕБОР", -h.bet, self.theme.bad));
                net -= h.bet;
            } else if dtot > 21 || ptot > dtot {
                self.bankroll += h.bet * 2;
                h.outcome = Some(("ПОБЕДА", h.bet, self.theme.good));
                net += h.bet;
                wins += 1;
            } else if ptot == dtot {
                self.bankroll += h.bet;
                h.outcome = Some(("НИЧЬЯ", 0, self.theme.accent2));
                pushes += 1;
            } else {
                h.outcome = Some(("ПРОИГРЫШ", -h.bet, self.theme.bad));
                net -= h.bet;
            }
        }

        self.best_bank = self.best_bank.max(self.bankroll);
        if net > 0 {
            self.streak += 1;
            self.banner_title = format!("✓ ПОБЕДА! +{} ₽", fmt_num(net));
            self.banner_sub = if dtot > 21 {
                format!("У дилера перебор ({}) — выигрыш твой!{}", dtot, ins_note)
            } else if self.hands.len() == 1 {
                format!("Ты: {}  против  Дилера: {}{}", self.hands[0].total_and_soft().0, dtot, ins_note)
            } else {
                format!("Выиграно рук: {} из {} · Дилер: {}{}", wins, self.hands.len(), dtot, ins_note)
            };
            self.banner_col = self.theme.good;
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.9,
                26,
                26.0,
                self.theme.gold,
                self.theme.good,
                20.0,
            );
            sfx.play(SfxKind::Win);
        } else if net == 0 && (pushes > 0 || wins > 0 || self.insurance_bet > 0) {
            self.banner_title = "─ НИЧЬЯ · БАЛАНС БЕЗ ПОТЕРЬ".into();
            self.banner_sub = format!("Счёт ({} : {}){}", self.hands[0].total_and_soft().0, dtot, ins_note);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.streak = 0;
            let ptot = self.hands[0].total_and_soft().0;
            if self.hands.len() == 1 && ptot > 21 {
                self.banner_title = format!("✕ ПЕРЕБОР ({})  ·  -{} ₽", ptot, fmt_num(-net));
                self.banner_sub = format!("Сумма превысила 21 — остановись чуть раньше{}", ins_note);
            } else if dealer_nat_bj {
                self.banner_title = format!("✕ У ДИЛЕРА БЛЭКДЖЕК  ·  -{} ₽", fmt_num(-net));
                self.banner_sub = format!("Дилер: 21 против твоих {}{}", ptot, ins_note);
            } else {
                self.banner_title = format!("✕ ДИЛЕР ВЫИГРАЛ  ·  -{} ₽", fmt_num(-net));
                self.banner_sub = format!("Дилер набрал {}  против твоих {}{}", dtot, ptot, ins_note);
            }
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк закончился — жми [Space] или [R] за новыми 1 000 ₽!".into();
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.phase = Phase::RoundEnd;
    }

    fn total_active_bet(&self) -> i64 {
        if self.phase == Phase::PlayerTurn || self.phase == Phase::DealerTurn {
            self.hands.iter().map(|h| h.bet).sum::<i64>() + self.insurance_bet
        } else {
            self.bet
        }
    }
}

impl Game for BlackjackGame {
    fn title(&self) -> &str {
        "Blackjack 21"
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
            self.streak = 0;
            self.start_new_hand(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.start_new_hand(sfx);
                }
            }
            Phase::PlayerTurn => match key {
                Key::Space | Key::Up | Key::Enter => self.hit(sfx),
                Key::Down | Key::Alt => self.stand(sfx),
                Key::Right | Key::Action => self.double_down(sfx),
                Key::Left => self.split(sfx),
                Key::Tab | Key::Digit(5) => self.take_insurance(sfx),
                _ => {}
            },
            Phase::DealerTurn => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.dealer_timer = 0.0;
                }
            }
            Phase::RoundEnd => match key {
                Key::Space | Key::Enter | Key::Up => self.start_new_hand(sfx),
                Key::Left => {
                    self.bet = step_bet(self.bet, -1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.bet = step_bet(self.bet, 1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Digit(d) if (1..=4).contains(&d) => {
                    let target = BET_STEPS[(d - 1) as usize];
                    self.bet = clamp_bet_to_bank(target, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        for c in &mut self.dealer {
            c.step(dt);
        }
        for h in &mut self.hands {
            for c in &mut h.cards {
                c.step(dt);
            }
        }

        if self.phase == Phase::DealerTurn {
            self.dealer_timer -= dt;
            if self.dealer_timer <= 0.0 {
                let (dtot, _) = self.dealer_total();
                if dtot < 17 {
                    let card = self.draw_card_from_shoe();
                    self.dealer.push(AnimCard::new(card, false));
                    sfx.play(SfxKind::Card);
                    self.dealer_timer = 0.40;
                } else {
                    self.settle_all(sfx);
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Emerald);
        let (felt_c, _) = felt_colors(th, FeltStyle::Emerald);

        // Minimal clean top stat bar (3-4 Russian numbers)
        let stats = [
            ("БАНК", format!("{} ₽", fmt_num(self.bankroll)), th.gold),
            ("СТАВКА", format!("{} ₽", fmt_num(self.total_active_bet())), th.accent),
            ("СЕРИЯ", format!("{}", self.streak), if self.streak > 0 { th.good } else { th.muted }),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_bank)), th.accent2),
        ];
        draw_top_stats(canvas, th, "♠ БЛЭКДЖЕК 21", &stats, None);
        draw_shoe(canvas, th, self.shoe.len());

        let top_y = 2usize;
        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let avail_w = canvas.w.saturating_sub(10);

        // Card sizing: spacious zoomed-out layout scaling up to 21×15 on 270×65!
        let max_in_row = if self.hands.len() > 1 {
            self.hands.iter().map(|h| h.cards.len()).sum::<usize>().max(6)
        } else {
            self.dealer.len().max(self.hands[0].cards.len()).max(5)
        };
        let per_zone_h = avail_h.saturating_sub(5) / 2;
        let (cw, ch) = pick_card_size(avail_w, per_zone_h, max_in_row);
        let gap = if cw >= 15 { 4 } else if cw >= 11 { 3 } else { 1 };
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = 3usize;

        // Vertical placement of Dealer zone, Center banner/chips, Player zone
        let dealer_lbl_r = top_y + if avail_h >= 28 { 1 } else { 0 };
        let dealer_card_r = dealer_lbl_r + 1;
        let player_card_r = bot_y.saturating_sub(ch + if avail_h >= 24 { 1 } else { 0 });
        let player_lbl_r = player_card_r.saturating_sub(1);
        let mid_r = (dealer_card_r + ch + player_lbl_r) / 2;

        // Subtle casino felt arc & rules inscription in center of table when spacious
        draw_table_arc_hd(canvas, mid_r, th.gold, felt_c);
        if canvas.w >= 96 && player_lbl_r > dealer_card_r + ch + 4 && self.phase != Phase::RoundEnd {
            let felt_ink = lerp_rgb(felt_c, th.gold, 0.34);
            canvas.put_text_centered(
                6,
                canvas.w.saturating_sub(12),
                dealer_card_r + ch + 1,
                "БЛЭКДЖЕК ПЛАТИТ 3 К 2  ·  ДИЛЕР ДОБИРАЕТ ДО 17  ·  СТРАХОВКА 2 К 1",
                felt_ink,
                None,
                false,
            );
        }

        // --- DEALER ZONE ---
        let has_hidden = self.dealer.iter().any(|c| c.face_down);
        let (dtot, dsoft) = self.dealer_total();
        let dealer_shows_ace = has_hidden && self.dealer.first().map(|c| c.card.rank == 14).unwrap_or(false);
        let dealer_badge = if dealer_shows_ace {
            " ДИЛЕР · 11 + ? (ТУЗ — ДОСТУПНА СТРАХОВКА!) ".into()
        } else if has_hidden {
            format!(" ДИЛЕР · {} + ? ", dtot)
        } else if self.dealer.len() == 2 && dtot == 21 {
            " ДИЛЕР · ★ БЛЭКДЖЕК 21! ".into()
        } else if dtot > 21 {
            format!(" ДИЛЕР · ✕ ПЕРЕБОР ({}) ", dtot)
        } else if self.phase == Phase::DealerTurn && dtot < 17 {
            format!(" ДИЛЕР · {} (ДОБИРАЕТ ДО 17...) ", dtot)
        } else if dsoft && dtot < 21 {
            format!(" ДИЛЕР · МЯГК. {} / {} ", dtot - 10, dtot)
        } else {
            format!(" ДИЛЕР · {} (СТОИТ) ", dtot)
        };
        let d_col = if !has_hidden && dtot > 21 {
            th.good
        } else if dealer_shows_ace {
            th.warn
        } else {
            th.text
        };
        let d_bg = lerp_rgb(th.panel, th.bg, 0.25);
        let dx_lbl = canvas.w.saturating_sub(dealer_badge.chars().count() + 2) / 2;
        canvas.put_pill(dx_lbl, dealer_lbl_r, &dealer_badge, d_col, d_bg, true);

        let (d_start, d_step) = card_row_layout(5, avail_w, cw, gap, self.dealer.len());
        if self.phase == Phase::DealerTurn {
            draw_hand_glow(canvas, d_start, dealer_card_r, card_row_span(self.dealer.len(), cw, d_step), ch, th.gold, 0.16);
        }
        for (i, &ac) in self.dealer.iter().enumerate() {
            draw_anim_card(
                canvas,
                d_start + i * d_step,
                dealer_card_r,
                shoe_col,
                shoe_row,
                cw,
                ch,
                ac,
                None,
            );
        }

        // --- CENTER FELT: RESULT BANNER OR CHIP STACK + INSURANCE BADGE ---
        if self.phase == Phase::RoundEnd && !self.banner_title.is_empty() {
            draw_result_banner(canvas, th, mid_r, &self.banner_title, &self.banner_sub, self.banner_col);
        } else if self.phase == Phase::DealerTurn {
            let msg = " Ход дилера... ";
            let mx = canvas.w.saturating_sub(msg.chars().count() + 2) / 2;
            canvas.put_pill(mx, mid_r, msg, th.gold, th.panel, true);
        } else if self.phase == Phase::PlayerTurn && player_lbl_r > dealer_card_r + ch + 3 {
            let bet_lbl = format!("{} ₽", fmt_num(self.total_active_bet()));
            draw_chip_stack_px(
                canvas,
                (canvas.w / 2) as i32 - 3,
                (mid_r * 2) as i32,
                self.total_active_bet(),
                &bet_lbl,
            );
            if self.insurance_bet > 0 {
                let ins_s = format!(" СТРАХОВКА: {} ₽ (2:1) ", fmt_num(self.insurance_bet));
                let ix = (canvas.w / 2 + 14).min(canvas.w.saturating_sub(ins_s.chars().count() + 3));
                canvas.put_pill(ix, mid_r, &ins_s, th.bg, th.warn, true);
            }
        }

        // --- PLAYER ZONE (1 or 2 split hands with glowing golden halo!) ---
        if self.hands.len() == 1 {
            let hand = &self.hands[0];
            let (ptot, psoft) = hand.total_and_soft();
            let dbl = if hand.doubled { " [УДВОЕНО ×2]" } else { "" };
            let p_badge = format!(" ТВОИ КАРТЫ{} · {} ", dbl, hand.label_score());
            let p_fg = if ptot > 21 {
                th.bad
            } else if ptot == 21 {
                th.gold
            } else if psoft {
                rgb(122, 232, 250)
            } else {
                th.accent
            };
            let p_pill_bg = if psoft && ptot < 21 {
                lerp_rgb(th.panel, rgb(64, 178, 224), 0.24)
            } else if ptot == 21 {
                lerp_rgb(th.panel, th.gold, 0.22)
            } else if ptot > 21 {
                lerp_rgb(th.panel, th.bad, 0.22)
            } else {
                d_bg
            };
            let px_lbl = canvas.w.saturating_sub(p_badge.chars().count() + 2) / 2;
            canvas.put_pill(px_lbl, player_lbl_r, &p_badge, p_fg, p_pill_bg, true);

            let (p_start, p_step) = card_row_layout(5, avail_w, cw, gap, hand.cards.len());
            let span = card_row_span(hand.cards.len(), cw, p_step);
            if self.phase == Phase::PlayerTurn {
                let pulse = 0.16 + 0.06 * (self.t * 3.5).sin().abs();
                draw_hand_glow(canvas, p_start, player_card_r, span, ch, th.gold, pulse);
            } else if let Some((_, net, c)) = hand.outcome {
                if net > 0 {
                    draw_hand_glow(canvas, p_start, player_card_r, span, ch, c, 0.24);
                }
            }

            let hi = if self.phase == Phase::PlayerTurn {
                Some(th.gold)
            } else if let Some((_, net, c)) = hand.outcome {
                if net >= 0 { Some(c) } else { None }
            } else {
                None
            };
            for (i, &ac) in hand.cards.iter().enumerate() {
                draw_anim_card(
                    canvas,
                    p_start + i * p_step,
                    player_card_r,
                    shoe_col,
                    shoe_row,
                    cw,
                    ch,
                    ac,
                    hi,
                );
            }
        } else {
            let half_w = avail_w / 2;
            for (hi_idx, hand) in self.hands.iter().enumerate() {
                let zone_x = 5 + hi_idx * half_w;
                let zone_w = half_w.saturating_sub(2);
                let is_active = self.phase == Phase::PlayerTurn && self.active_hand == hi_idx;
                let dbl = if hand.doubled { " ×2" } else { "" };
                let badge = if let Some((tag, _, _)) = hand.outcome {
                    format!(" РУКА {}{} · {} · {} ", hi_idx + 1, dbl, hand.label_score(), tag)
                } else if is_active {
                    format!(" ▶ РУКА {}{} · {} ", hi_idx + 1, dbl, hand.label_score())
                } else {
                    format!(" РУКА {}{} · {} ", hi_idx + 1, dbl, hand.label_score())
                };
                let b_fg = if is_active { th.gold } else { th.text };
                let b_bg = if is_active { lerp_rgb(th.panel, th.gold, 0.22) } else { d_bg };
                let b_x = zone_x + zone_w.saturating_sub(badge.chars().count() + 2) / 2;
                canvas.put_pill(b_x, player_lbl_r, &badge, b_fg, b_bg, is_active);

                let (p_start, p_step) = card_row_layout(zone_x, zone_w, cw, gap, hand.cards.len());
                if is_active {
                    draw_hand_glow(canvas, p_start, player_card_r, card_row_span(hand.cards.len(), cw, p_step), ch, th.gold, 0.22);
                }
                let hi_col = if is_active { Some(th.gold) } else { None };
                for (i, &ac) in hand.cards.iter().enumerate() {
                    draw_anim_card(
                        canvas,
                        p_start + i * p_step,
                        player_card_r,
                        shoe_col,
                        shoe_row,
                        cw,
                        ch,
                        ac,
                        hi_col,
                    );
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // --- BIG SELF-EXPLANATORY RUSSIAN ACTION BUTTONS ---
        match self.phase {
            Phase::PlayerTurn => {
                let mut btns = vec![
                    ActionBtn::primary("Space", "ВЗЯТЬ КАРТУ", th.good),
                    ActionBtn::normal("↓", "ХВАТИТ", th.accent),
                ];
                if self.can_double() {
                    btns.push(ActionBtn::normal("→", "УДВОИТЬ ×2", th.gold));
                }
                if self.can_split() {
                    btns.push(ActionBtn::normal("←", "РАЗДЕЛИТЬ", th.accent2));
                }
                if self.can_insure() {
                    let ins_lbl = format!("СТРАХОВКА ({}₽)", fmt_num((self.hands[0].bet / 2).max(1)));
                    btns.push(ActionBtn::normal("Tab", &ins_lbl, th.warn));
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::RoundEnd => {
                if self.bankroll < 25 {
                    let btns = [ActionBtn::primary("Space / R", "НОВЫЕ 1 000 ₽", th.gold)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let bet_s = format!("СТАВКА: {} ₽", fmt_num(self.bet));
                    let btns = [
                        ActionBtn::primary("Space", "РАЗДАТЬ НОВУЮ РУКУ", th.good),
                        ActionBtn::normal("←/→", &bet_s, th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::DealerTurn => {
                let btns = [ActionBtn::normal("Space", "УСКОРИТЬ ДИЛЕРА", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "BLACKJACK 21",
                    "Набери сумму карт ближе к 21, чем у дилера — не перебрав!",
                    &[
                        ("21", th.gold, "Натуральный Блэкджек с 2 карт платит 3 к 2"),
                        ("A", th.accent2, "Туз считается за 11 или за 1 — всегда в твою пользу"),
                    ],
                    &[
                        ("Space / ↑", "Взять ещё карту / Раздать"),
                        ("↓", "Хватит — передать ход дилеру"),
                        ("→ / ←", "Удвоить ставку ×2  /  Разделить пару"),
                        ("1-4", "Быстрый выбор ставки между раздачами"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: БЛЭКДЖЕК 21",
                &[
                    "Цель: набрать сумму очков ближе к 21, чем у дилера, но не выше 21.",
                    "Карты 2–10 = по номиналу; Валет, Дама, Король = 10; Туз = 11 или 1.",
                    "Натуральный Блэкджек (Туз + 10 с раздачи) выигрывает сразу 3 к 2.",
                    "Удвоить [→]: удваивает ставку и даёт ровно 1 последнюю карту.",
                    "Разделить [←]: делит пару одинаковых по очкам карт на 2 руки.",
                    "Дилер добирает карты до 17 и останавливается на 17 и выше.",
                    "Если банк обнулился — нажми [R] или [Space] за бесплатными 1 000 ₽.",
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

pub fn create_blackjack(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(BlackjackGame::new(w, h))
}
