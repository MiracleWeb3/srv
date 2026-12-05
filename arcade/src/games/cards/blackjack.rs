//! Blackjack 21 — Calm emerald-felt luxury flagship with giant readable cards,
//! smooth deal animations, soft-Ace scoring, Double Down, Split, and big Russian buttons.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::lighting::Vec3;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::AsciiScene;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, clamp_bet_to_bank, draw_anim_card, draw_felt_backdrop,
    draw_hand_glow, draw_result_banner, draw_shoe, draw_table_arc_hd, emit_ambient_motes,
    emit_button_row, emit_card_row_hud, emit_card_shoe, emit_chip_cluster, emit_help_modal,
    emit_hud_banner, emit_hud_pill, emit_start_modal, emit_table_arc_trim, felt_colors,
    handle_zoom_key, play_bottom_row, setup_card_table, step_bet, step_cam_zoom, AnimCard,
    FeltStyle, BET_STEPS,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
        self.label_score_lang(Lang::Ru)
    }

    fn label_score_lang(&self, lang: Lang) -> String {
        let (tot, soft) = self.total_and_soft();
        match lang {
            Lang::Ru => {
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
            Lang::En => {
                if self.is_natural_bj() {
                    "★ BLACKJACK 21 (3:2)".into()
                } else if tot > 21 {
                    format!("✕ BUST ({})", tot)
                } else if soft && tot < 21 {
                    format!("SOFT {} / {} (ACE)", tot - 10, tot)
                } else if tot == 21 {
                    "★ 21!".into()
                } else {
                    format!("{}", tot)
                }
            }
        }
    }
}

pub struct BlackjackGame {
    w: usize,
    h: usize,
    theme: Theme,
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    banner_title_en: String,
    banner_sub_en: String,
    banner_col: Rgb,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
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
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            banner_title_en: String::new(),
            banner_sub_en: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
        self.banner_title_en.clear();
        self.banner_sub_en.clear();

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
                self.banner_title_en = "─ PUSH · DOUBLE BLACKJACK".into();
                self.banner_sub_en = "Stake returned to bankroll".into();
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
                self.banner_title_en = format!("★ BLACKJACK! +{} (3:2)", fmt_num(profit));
                self.banner_sub_en = format!("Natural 21 · Dealer {}", dtot);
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
                self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 30, self.theme.gold);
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
        let mut ins_note_en = String::new();
        if self.insurance_bet > 0 {
            if dealer_nat_bj {
                let ins_profit = self.insurance_bet * 2;
                self.bankroll += self.insurance_bet + ins_profit;
                net += ins_profit;
                ins_note = format!(" · Страховка +{} ₽!", fmt_num(ins_profit));
                ins_note_en = format!(" · Insurance +{}!", fmt_num(ins_profit));
            } else {
                net -= self.insurance_bet;
                ins_note = format!(" · Страховка -{} ₽", fmt_num(self.insurance_bet));
                ins_note_en = format!(" · Insurance -{}", fmt_num(self.insurance_bet));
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
            self.banner_title_en = format!("✓ YOU WIN! +{}", fmt_num(net));
            self.banner_sub_en = if dtot > 21 {
                format!("Dealer busted ({})!{}", dtot, ins_note_en)
            } else if self.hands.len() == 1 {
                format!("You: {}  vs  Dealer: {}{}", self.hands[0].total_and_soft().0, dtot, ins_note_en)
            } else {
                format!("Hands won: {}/{} · Dealer: {}{}", wins, self.hands.len(), dtot, ins_note_en)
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 24, self.theme.gold);
            sfx.play(SfxKind::Win);
        } else if net == 0 && (pushes > 0 || wins > 0 || self.insurance_bet > 0) {
            self.banner_title = "─ НИЧЬЯ · БАЛАНС БЕЗ ПОТЕРЬ".into();
            self.banner_sub = format!("Счёт ({} : {}){}", self.hands[0].total_and_soft().0, dtot, ins_note);
            self.banner_title_en = "─ PUSH · STAKE RETURNED".into();
            self.banner_sub_en = format!("Score ({} : {}){}", self.hands[0].total_and_soft().0, dtot, ins_note_en);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.streak = 0;
            let ptot = self.hands[0].total_and_soft().0;
            if self.hands.len() == 1 && ptot > 21 {
                self.banner_title = format!("✕ ПЕРЕБОР ({})  ·  -{} ₽", ptot, fmt_num(-net));
                self.banner_sub = format!("Сумма превысила 21 — остановись чуть раньше{}", ins_note);
                self.banner_title_en = format!("✕ BUST ({})  ·  -{}", ptot, fmt_num(-net));
                self.banner_sub_en = format!("Over 21 — stand a little earlier{}", ins_note_en);
            } else if dealer_nat_bj {
                self.banner_title = format!("✕ У ДИЛЕРА БЛЭКДЖЕК  ·  -{} ₽", fmt_num(-net));
                self.banner_sub = format!("Дилер: 21 против твоих {}{}", ptot, ins_note);
                self.banner_title_en = format!("✕ DEALER BLACKJACK  ·  -{}", fmt_num(-net));
                self.banner_sub_en = format!("Dealer: 21 vs your {}{}", ptot, ins_note_en);
            } else {
                self.banner_title = format!("✕ ДИЛЕР ВЫИГРАЛ  ·  -{} ₽", fmt_num(-net));
                self.banner_sub = format!("Дилер набрал {}  против твоих {}{}", dtot, ptot, ins_note);
                self.banner_title_en = format!("✕ DEALER WINS  ·  -{}", fmt_num(-net));
                self.banner_sub_en = format!("Dealer {}  vs  your {}{}", dtot, ptot, ins_note_en);
            }
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк закончился — жми [Space] или [R] за новыми 1 000 ₽!".into();
            self.banner_sub_en = "Out of chips — press [Space] or [R] for fresh 1,000!".into();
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => self.hit(sfx),
            HitAction::Custom(2) => self.stand(sfx),
            HitAction::Custom(3) => self.double_down(sfx),
            HitAction::Custom(4) => self.split(sfx),
            HitAction::Custom(5) => self.take_insurance(sfx),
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        // Classic emerald Monte-Carlo 3D table
        setup_card_table(
            scene,
            th,
            rgb(18, 68, 48),
            rgb(104, 62, 34),
            rgb(252, 208, 118),
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );
        emit_table_arc_trim(scene, 0.25, 5.4, 2.3, rgb(232, 194, 102));
        emit_card_shoe(
            scene,
            Vec3::new(5.1, 0.0, -3.0),
            -0.38,
            rgb(104, 58, 32),
            rgb(240, 202, 106),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(-4.8, 0.0, 2.5),
            self.bankroll,
            rgb(212, 66, 78),
            rgb(76, 152, 224),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(0.0, 0.0, -0.15),
            self.total_active_bet(),
            rgb(242, 198, 92),
            rgb(96, 212, 148),
        );
        scene.emit_world_glow(
            Vec3::new(0.0, 0.25, -0.15),
            2.2 + 0.15 * (self.t * 2.5).sin(),
            th.gold,
            0.16,
        );
        if self.insurance_bet > 0 {
            emit_chip_cluster(
                scene,
                Vec3::new(1.85, 0.0, -0.35),
                self.insurance_bet,
                rgb(246, 178, 72),
                rgb(238, 232, 214),
            );
        }
        emit_ambient_motes(scene, self.t, 18, 5.5, 3.4, rgb(248, 214, 126));
        self.particles3d.render(scene);

        // Top HUD bar
        CardHud::top_bar(
            scene,
            th,
            tr(lang, "♠ БЛЭКДЖЕК 21", "♠ BLACKJACK 21"),
            format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "БАНК", "BANK"),
                fmt_num(self.bankroll),
                tr(lang, "СТАВКА", "BET"),
                fmt_num(self.total_active_bet()),
                tr(lang, "СЕРИЯ", "STREAK"),
                self.streak
            ),
            format!(
                "{}: {}  ·  {}: {}",
                tr(lang, "КОЛОДА", "SHOE"),
                self.shoe.len(),
                tr(lang, "РЕКОРД", "BEST"),
                fmt_num(self.best_bank)
            ),
        );

        // Dealer badge & cards
        let has_hidden = self.dealer.iter().any(|c| c.face_down);
        let (dtot, dsoft) = self.dealer_total();
        let dealer_shows_ace = has_hidden && self.dealer.first().map(|c| c.card.rank == 14).unwrap_or(false);
        let dealer_badge = if dealer_shows_ace {
            tr(lang, "ДИЛЕР · 11 + ? (СТРАХОВКА 2:1!)", "DEALER · 11 + ? (INSURANCE 2:1!)").to_string()
        } else if has_hidden {
            format!("{} · {} + ?", tr(lang, "ДИЛЕР", "DEALER"), dtot)
        } else if self.dealer.len() == 2 && dtot == 21 {
            tr(lang, "ДИЛЕР · ★ БЛЭКДЖЕК 21!", "DEALER · ★ BLACKJACK 21!").to_string()
        } else if dtot > 21 {
            format!("{} · ✕ {} ({})", tr(lang, "ДИЛЕР", "DEALER"), tr(lang, "ПЕРЕБОР", "BUST"), dtot)
        } else if dsoft && dtot < 21 {
            format!("{} · {} {} / {}", tr(lang, "ДИЛЕР", "DEALER"), tr(lang, "МЯГК.", "SOFT"), dtot - 10, dtot)
        } else {
            format!("{} · {}", tr(lang, "ДИЛЕР", "DEALER"), dtot)
        };
        let d_col = if !has_hidden && dtot > 21 {
            th.good
        } else if dealer_shows_ace {
            th.warn
        } else {
            th.text
        };
        emit_hud_pill(
            scene,
            0.5,
            0.118,
            0.38,
            0.044,
            dealer_badge,
            d_col,
            lerp_rgb(th.panel, th.bg, 0.25),
            Some(th.border),
            true,
        );
        emit_card_row_hud(
            scene,
            &self.dealer,
            0.14,
            0.72,
            0.158,
            0.092,
            0.20,
            0.016,
            |_| false,
            |_| None,
        );

        // Center banner / status
        if self.phase == Phase::RoundEnd && !self.banner_title.is_empty() {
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
            emit_hud_banner(scene, th, 0.44, bt, bs, self.banner_col);
        } else if self.phase == Phase::DealerTurn {
            emit_hud_pill(
                scene,
                0.5,
                0.44,
                0.28,
                0.048,
                tr(lang, "Ход дилера...", "Dealer's turn..."),
                th.gold,
                th.panel,
                Some(th.gold),
                true,
            );
        }

        // Player hand(s)
        if self.hands.len() == 1 {
            let hand = &self.hands[0];
            let (ptot, _) = hand.total_and_soft();
            let dbl = if hand.doubled {
                tr(lang, " [×2]", " [×2]")
            } else {
                ""
            };
            let p_badge = format!(
                "{}{} · {}",
                tr(lang, "ТВОИ КАРТЫ", "YOUR HAND"),
                dbl,
                hand.label_score_lang(lang)
            );
            let p_col = if ptot > 21 {
                th.bad
            } else if ptot == 21 {
                th.gold
            } else {
                th.accent
            };
            emit_hud_pill(
                scene,
                0.5,
                0.555,
                0.42,
                0.044,
                p_badge,
                p_col,
                lerp_rgb(th.panel, p_col, 0.16),
                Some(p_col),
                true,
            );
            let can_hit = self.phase == Phase::PlayerTurn;
            emit_card_row_hud(
                scene,
                &hand.cards,
                0.10,
                0.80,
                0.60,
                0.096,
                0.215,
                0.018,
                |_| can_hit,
                |_| if can_hit { Some(HitAction::Custom(1)) } else { None },
            );
        } else {
            for (hi, hand) in self.hands.iter().enumerate() {
                let x0 = if hi == 0 { 0.04 } else { 0.52 };
                let is_active = self.phase == Phase::PlayerTurn && self.active_hand == hi;
                let badge = format!(
                    "{}{} {} · {}",
                    if is_active { "▶ " } else { "" },
                    tr(lang, "РУКА", "HAND"),
                    hi + 1,
                    hand.label_score_lang(lang)
                );
                emit_hud_pill(
                    scene,
                    x0 + 0.22,
                    0.555,
                    0.40,
                    0.044,
                    badge,
                    if is_active { th.gold } else { th.text },
                    lerp_rgb(th.panel, th.gold, if is_active { 0.22 } else { 0.06 }),
                    Some(if is_active { th.gold } else { th.border }),
                    is_active,
                );
                emit_card_row_hud(
                    scene,
                    &hand.cards,
                    x0,
                    0.44,
                    0.60,
                    0.084,
                    0.20,
                    0.012,
                    |_| is_active,
                    |_| if is_active { Some(HitAction::Custom(1)) } else { None },
                );
            }
        }

        // Bottom clickable HUD buttons
        match self.phase {
            Phase::PlayerTurn => {
                let mut btns = vec![
                    (tr(lang, "ВЗЯТЬ [Space]", "HIT [Space]").to_string(), HitAction::Custom(1), th.good, true),
                    (tr(lang, "ХВАТИТ [↓]", "STAND [↓]").to_string(), HitAction::Custom(2), th.accent, false),
                ];
                if self.can_double() {
                    btns.push((tr(lang, "УДВОИТЬ ×2 [→]", "DOUBLE ×2 [→]").to_string(), HitAction::Custom(3), th.gold, false));
                }
                if self.can_split() {
                    btns.push((tr(lang, "СПЛИТ [←]", "SPLIT [←]").to_string(), HitAction::Custom(4), th.accent2, false));
                }
                if self.can_insure() {
                    btns.push((tr(lang, "СТРАХОВКА [Tab]", "INSURE [Tab]").to_string(), HitAction::Custom(5), th.warn, false));
                }
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::DealerTurn => {
                let btns = vec![(
                    tr(lang, "УСКОРИТЬ ДИЛЕРА [Space]", "SPEED UP [Space]").to_string(),
                    HitAction::Key(Key::Space),
                    th.muted,
                    false,
                )];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::RoundEnd => {
                let deal_lbl = if self.bankroll < 25 {
                    tr(lang, "НОВЫЕ 1 000 [Space]", "FRESH 1,000 [Space]").to_string()
                } else {
                    tr(lang, "РАЗДАТЬ [Space]", "DEAL [Space]").to_string()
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
                    tr(lang, "♠ БЛЭКДЖЕК 21", "♠ BLACKJACK 21"),
                    tr(
                        lang,
                        "Набери сумму ближе к 21, чем у дилера — не перебрав!",
                        "Beat the dealer's hand without going over 21!",
                    ),
                    &[
                        ("Space / Click", tr(lang, "Взять карту / Раздать", "Hit / Deal")),
                        ("↓ / Click", tr(lang, "Хватит — ход дилера", "Stand — dealer draws to 17")),
                        ("→ / ←", tr(lang, "Удвоить ×2 / Сплит пары", "Double Down / Split pair")),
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
                tr(lang, "ПРАВИЛА: БЛЭКДЖЕК 21", "RULES: BLACKJACK 21"),
                &[
                    tr(lang, "Цель: набрать сумму ближе к 21, чем у дилера, не выше 21.", "Goal: beat the dealer without exceeding 21."),
                    tr(lang, "2–10 = номинал; J, Q, K = 10; Туз = 11 или 1.", "2–10 = face value; J, Q, K = 10; Ace = 11 or 1."),
                    tr(lang, "Натуральный Блэкджек (21 с 2 карт) платит 3 к 2.", "Natural Blackjack (21 on first 2 cards) pays 3:2."),
                    tr(lang, "Удвоить: ×2 к ставке и ровно 1 карта. Сплит: разделить пару.", "Double: 2× bet for 1 final card. Split: divide a pair."),
                    tr(lang, "Дилер добирает до 17 и стоит на 17+.", "Dealer hits below 17 and stands on 17+."),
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
