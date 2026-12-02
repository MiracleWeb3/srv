//! Devil's Ante — Balatro-Style Poker Roguelike:
//! 7 GIANT hand cards that smoothly LIFT upward when selected ([↑] / [1-7]),
//! animated pixel-art Joker shelf at top, huge BigFont live formula preview (ФИШКИ × МУЛЬТ = ИТОГ),
//! Boss Blind progress bar, and clean 3-Joker Russian shop screen between blinds.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::{pick_card_size, standard_deck, Card, Suit};
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, draw_anim_card, draw_felt_backdrop, eval_best_of, play_bottom_row, AnimCard,
    FeltStyle, PokerCat,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum JokerKind {
    Fool,
    HeartAce,
    SpadeJack,
    PairImp,
    FlushKing,
    StraightDemon,
    GoldCrown,
    CrimsonMini,
    MultDevil,
    ArcaneMage,
}

impl JokerKind {
    const ALL: [JokerKind; 10] = [
        JokerKind::Fool,
        JokerKind::HeartAce,
        JokerKind::SpadeJack,
        JokerKind::PairImp,
        JokerKind::FlushKing,
        JokerKind::StraightDemon,
        JokerKind::GoldCrown,
        JokerKind::CrimsonMini,
        JokerKind::MultDevil,
        JokerKind::ArcaneMage,
    ];

    fn name_ru(self) -> &'static str {
        match self {
            JokerKind::Fool => "Шут Удачи",
            JokerKind::HeartAce => "Алый Туз",
            JokerKind::SpadeJack => "Пиковый Бес",
            JokerKind::PairImp => "Парный Чёрт",
            JokerKind::FlushKing => "Король Флеша",
            JokerKind::StraightDemon => "Стрит-Демон",
            JokerKind::GoldCrown => "Золотая Корона",
            JokerKind::CrimsonMini => "Алый Карлик",
            JokerKind::MultDevil => "Дьявол ×2",
            JokerKind::ArcaneMage => "Маг Фишек",
        }
    }

    fn short_effect(self) -> &'static str {
        match self {
            JokerKind::Fool => "+4 Мульт",
            JokerKind::HeartAce => "+4 Мульт / ♥",
            JokerKind::SpadeJack => "+45 Фиш / ♠",
            JokerKind::PairImp => "×2 за Пару",
            JokerKind::FlushKing => "×2.5 Флеш",
            JokerKind::StraightDemon => "×2.5 Стрит",
            JokerKind::GoldCrown => "+50 за J-A",
            JokerKind::CrimsonMini => "+10 Мульт (≤3)",
            JokerKind::MultDevil => "×2 Мульт!",
            JokerKind::ArcaneMage => "+70Ф +4М",
        }
    }

    fn desc_ru(self) -> &'static str {
        match self {
            JokerKind::Fool => "Всегда даёт +4 к Множителю",
            JokerKind::HeartAce => "+4 к Множителю за каждую карту ♥",
            JokerKind::SpadeJack => "+45 Фишек за каждую карту ♠",
            JokerKind::PairImp => "Удваивает Множитель (×2) за Пару / 2 Пары",
            JokerKind::FlushKing => "Умножает Множитель на ×2.5 за Флеш!",
            JokerKind::StraightDemon => "Умножает Множитель на ×2.5 за Стрит!",
            JokerKind::GoldCrown => "+50 Фишек за каждого Валета, Даму, Короля, Туза",
            JokerKind::CrimsonMini => "+10 к Множителю, если сыграно ≤3 карт",
            JokerKind::MultDevil => "Удваивает итоговый Множитель (×2) всегда!",
            JokerKind::ArcaneMage => "Всегда даёт +70 Фишек и +4 Множителя",
        }
    }

    fn price(self) -> i64 {
        match self {
            JokerKind::Fool => 4,
            JokerKind::HeartAce | JokerKind::SpadeJack | JokerKind::CrimsonMini => 5,
            JokerKind::PairImp | JokerKind::GoldCrown | JokerKind::ArcaneMage => 6,
            JokerKind::FlushKing | JokerKind::StraightDemon => 7,
            JokerKind::MultDevil => 8,
        }
    }

    fn accent(self) -> Rgb {
        match self {
            JokerKind::Fool => rgb(236, 194, 92),
            JokerKind::HeartAce => rgb(234, 92, 118),
            JokerKind::SpadeJack => rgb(118, 198, 242),
            JokerKind::PairImp => rgb(236, 138, 86),
            JokerKind::FlushKing => rgb(196, 132, 242),
            JokerKind::StraightDemon => rgb(104, 218, 168),
            JokerKind::GoldCrown => rgb(248, 214, 102),
            JokerKind::CrimsonMini => rgb(238, 102, 102),
            JokerKind::MultDevil => rgb(244, 82, 128),
            JokerKind::ArcaneMage => rgb(112, 216, 244),
        }
    }

    fn sprite(self) -> &'static [&'static str] {
        match self {
            JokerKind::Fool => &[
                "R..GG..B",
                ".RRGGBB.",
                "..WWWW..",
                ".WKWWKW.",
                "..WRRW..",
                "...GG...",
            ],
            JokerKind::HeartAce => &[
                ".RR..RR.",
                "RRRRRRRR",
                "RRWWRRRR",
                ".RRRRRR.",
                "..RRRR..",
                "...RR...",
            ],
            JokerKind::SpadeJack => &[
                "...CC...",
                "..CCCC..",
                ".CCWWCC.",
                "CCCCCCCC",
                "...CC...",
                "..CCCC..",
            ],
            JokerKind::PairImp => &[
                "R......R",
                ".RR..RR.",
                ".RRRRRR.",
                ".RGRRGR.",
                "..RRRR..",
                "...RR...",
            ],
            JokerKind::FlushKing => &[
                "G..GG..G",
                "GGGGGGGG",
                ".MMMMMM.",
                ".MWMMWM.",
                "..MMMM..",
                "...GG...",
            ],
            JokerKind::StraightDemon => &[
                "..EEEE..",
                ".EEWWEE.",
                "EEE..EEE",
                ".EEGGEE.",
                "..EEEE..",
                ".E....E.",
            ],
            JokerKind::GoldCrown => &[
                "G..GG..G",
                "G.GGGG.G",
                "GGGGGGGG",
                "GGRGGRGG",
                "GGGGGGGG",
                "........",
            ],
            JokerKind::CrimsonMini => &[
                "..RRRR..",
                ".RRRRRR.",
                ".RWRRWR.",
                ".RRRRRR.",
                "..RKKR..",
                "..RRRR..",
            ],
            JokerKind::MultDevil => &[
                "M......M",
                ".MM..MM.",
                ".MGGGGM.",
                ".MGMMGM.",
                "..MMMM..",
                "...MM...",
            ],
            JokerKind::ArcaneMage => &[
                "...CC...",
                "..CCCC..",
                ".CCGGCC.",
                "CCCCCCCC",
                ".CWCCWC.",
                "..CCCC..",
            ],
        }
    }
}

const JOKER_PAL: &[(char, Rgb)] = &[
    ('R', rgb(232, 86, 108)),
    ('G', rgb(246, 208, 102)),
    ('B', rgb(88, 152, 232)),
    ('W', rgb(246, 244, 238)),
    ('K', rgb(24, 28, 40)),
    ('C', rgb(104, 214, 244)),
    ('M', rgb(206, 118, 236)),
    ('E', rgb(102, 218, 152)),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Shop,
    GameOver,
}

fn base_hand_chips_mult(cat: PokerCat) -> (i64, i64) {
    match cat {
        PokerCat::HighCard => (10, 1),
        PokerCat::OnePair => (20, 2),
        PokerCat::TwoPair => (30, 3),
        PokerCat::ThreeOfKind => (40, 4),
        PokerCat::Straight => (50, 5),
        PokerCat::Flush => (55, 5),
        PokerCat::FullHouse => (65, 6),
        PokerCat::FourOfKind => (80, 8),
        PokerCat::StraightFlush => (110, 10),
        PokerCat::RoyalFlush => (150, 12),
    }
}

fn card_chip_val(c: Card) -> i64 {
    match c.rank {
        14 => 11,
        11..=13 => 10,
        r => r as i64,
    }
}

struct FormulaEval {
    hand_ru: String,
    chips: i64,
    mult: i64,
    total: i64,
    triggered_jokers: Vec<usize>,
}

pub struct DevilsAnteGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    deck: Vec<Card>,
    hand: Vec<AnimCard>,
    selected: Vec<bool>,
    lift: Vec<f32>,
    cursor: usize,
    jokers: Vec<JokerKind>,
    joker_flash: Vec<f32>,
    ante: i32,
    blind_idx: usize, // 0=Small, 1=Big, 2=Boss
    blind_score: i64,
    blind_target: i64,
    hands_left: i32,
    discards_left: i32,
    money: i64,
    total_score: i64,
    best_score: i64,
    last_play_msg: String,
    shop_items: Vec<Option<JokerKind>>,
    shop_cursor: usize,
    phase: Phase,
    ever_played: bool,
    show_help: bool,
    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl DevilsAnteGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("noir")];
        let mut g = Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            deck: Vec::new(),
            hand: Vec::new(),
            selected: Vec::new(),
            lift: Vec::new(),
            cursor: 0,
            jokers: vec![JokerKind::Fool],
            joker_flash: vec![0.0],
            ante: 1,
            blind_idx: 0,
            blind_score: 0,
            blind_target: 300,
            hands_left: 4,
            discards_left: 3,
            money: 4,
            total_score: 0,
            best_score: 0,
            last_play_msg: String::new(),
            shop_items: Vec::new(),
            shop_cursor: 0,
            phase: Phase::Start,
            ever_played: false,
            show_help: false,
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.setup_blind(false);
        // Settle demo hand for calm start preview
        for c in &mut g.hand {
            c.anim = 1.0;
        }
        g.phase = Phase::Start;
        g
    }

    fn blind_name(&self) -> &'static str {
        match self.blind_idx {
            0 => "МАЛЫЙ БЛАЙНД",
            1 => "БОЛЬШОЙ БЛАЙНД",
            _ => match self.ante % 3 {
                1 => "БОСС: КОСТИ СУДЬБЫ (♣=0 фишек)",
                2 => "БОСС: ЖАДНАЯ ТЕНЬ (-1 сброс)",
                _ => "БОСС: ТЁМНЫЙ КОРОЛЬ (цель ×1.2)",
            },
        }
    }

    fn compute_target(ante: i32, blind_idx: usize) -> i64 {
        let base = match ante {
            1 => 300,
            2 => 750,
            3 => 1600,
            4 => 3200,
            5 => 6000,
            n => 6000 + (n as i64 - 5) * 3500,
        };
        match blind_idx {
            0 => base,
            1 => base * 3 / 2,
            _ => {
                let b = base * 2;
                if ante % 3 == 0 { b * 6 / 5 } else { b }
            }
        }
    }

    fn reset_run(&mut self) {
        self.jokers = vec![JokerKind::Fool];
        self.joker_flash = vec![0.0];
        self.ante = 1;
        self.blind_idx = 0;
        self.money = 4;
        self.total_score = 0;
        self.last_play_msg.clear();
        self.particles.clear();
        self.popups.clear();
        self.setup_blind(true);
    }

    fn setup_blind(&mut self, play_anim: bool) {
        self.blind_score = 0;
        self.blind_target = Self::compute_target(self.ante, self.blind_idx);
        self.hands_left = 4;
        self.discards_left = if self.blind_idx == 2 && self.ante % 3 == 2 { 2 } else { 3 };
        self.deck = standard_deck(1, &mut self.rng);
        self.hand.clear();
        self.selected.clear();
        self.lift.clear();
        self.cursor = 0;
        self.last_play_msg.clear();
        self.refill_hand(play_anim);
        self.phase = Phase::Playing;
    }

    fn refill_hand(&mut self, play_anim: bool) {
        while self.hand.len() < 7 {
            if self.deck.is_empty() {
                self.deck = standard_deck(1, &mut self.rng);
            }
            let c = self.deck.pop().unwrap_or(Card { rank: 10, suit: Suit::Hearts });
            let ac = if play_anim { AnimCard::new(c, false) } else { AnimCard::settled(c, false) };
            self.hand.push(ac);
            self.selected.push(false);
            self.lift.push(0.0);
        }
        // Sort hand cleanly by rank descending (and suit) so poker combos pop out immediately!
        let mut combined: Vec<(AnimCard, bool, f32)> = self
            .hand
            .iter()
            .copied()
            .zip(self.selected.iter().copied())
            .zip(self.lift.iter().copied())
            .map(|((c, s), l)| (c, s, l))
            .collect();
        combined.sort_by(|a, b| b.0.card.rank.cmp(&a.0.card.rank));
        self.hand = combined.iter().map(|x| x.0).collect();
        self.selected = combined.iter().map(|x| x.1).collect();
        self.lift = combined.iter().map(|x| x.2).collect();
        if self.cursor >= self.hand.len() && !self.hand.is_empty() {
            self.cursor = self.hand.len() - 1;
        }
    }

    fn selected_cards(&self) -> Vec<Card> {
        self.hand
            .iter()
            .enumerate()
            .filter(|&(i, _)| self.selected.get(i).copied().unwrap_or(false))
            .map(|(_, c)| c.card)
            .collect()
    }

    fn evaluate_cards(&self, cards: &[Card]) -> FormulaEval {
        if cards.is_empty() {
            return FormulaEval {
                hand_ru: "ВЫБЕРИ КАРТЫ [↑ / 1-7]".into(),
                chips: 0,
                mult: 0,
                total: 0,
                triggered_jokers: Vec::new(),
            };
        }
        let ev = eval_best_of(cards);
        let (mut chips, mut mult) = base_hand_chips_mult(ev.cat);
        let clubs_debuffed = self.blind_idx == 2 && self.ante % 3 == 1;

        for &c in cards {
            if !(clubs_debuffed && c.suit == Suit::Clubs) {
                chips += card_chip_val(c);
            }
        }

        // Apply active Jokers in left-to-right Balatro order!
        let mut triggered = Vec::new();
        for (ji, &jk) in self.jokers.iter().enumerate() {
            let mut hit = false;
            match jk {
                JokerKind::Fool => {
                    mult += 4;
                    hit = true;
                }
                JokerKind::HeartAce => {
                    let cnt = cards.iter().filter(|c| c.suit == Suit::Hearts).count() as i64;
                    if cnt > 0 {
                        mult += cnt * 4;
                        hit = true;
                    }
                }
                JokerKind::SpadeJack => {
                    let cnt = cards.iter().filter(|c| c.suit == Suit::Spades).count() as i64;
                    if cnt > 0 {
                        chips += cnt * 45;
                        hit = true;
                    }
                }
                JokerKind::PairImp => {
                    if matches!(ev.cat, PokerCat::OnePair | PokerCat::TwoPair) {
                        mult *= 2;
                        hit = true;
                    }
                }
                JokerKind::FlushKing => {
                    if matches!(ev.cat, PokerCat::Flush | PokerCat::StraightFlush | PokerCat::RoyalFlush) {
                        mult = (mult * 5 + 1) / 2;
                        hit = true;
                    }
                }
                JokerKind::StraightDemon => {
                    if matches!(ev.cat, PokerCat::Straight | PokerCat::StraightFlush | PokerCat::RoyalFlush) {
                        mult = (mult * 5 + 1) / 2;
                        hit = true;
                    }
                }
                JokerKind::GoldCrown => {
                    let cnt = cards.iter().filter(|c| c.rank >= 11).count() as i64;
                    if cnt > 0 {
                        chips += cnt * 50;
                        hit = true;
                    }
                }
                JokerKind::CrimsonMini => {
                    if cards.len() <= 3 {
                        mult += 10;
                        hit = true;
                    }
                }
                JokerKind::MultDevil => {
                    mult *= 2;
                    hit = true;
                }
                JokerKind::ArcaneMage => {
                    chips += 70;
                    mult += 4;
                    hit = true;
                }
            }
            if hit {
                triggered.push(ji);
            }
        }

        let total = chips * mult;
        FormulaEval {
            hand_ru: ev.label_ru,
            chips,
            mult,
            total,
            triggered_jokers: triggered,
        }
    }

    fn toggle_select(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.phase != Phase::Playing || idx >= self.hand.len() {
            return;
        }
        let cur_cnt = self.selected.iter().filter(|&&b| b).count();
        if self.selected[idx] {
            self.selected[idx] = false;
            sfx.play(SfxKind::Select);
        } else if cur_cnt < 5 {
            self.selected[idx] = true;
            sfx.play(SfxKind::Card);
        } else {
            self.popups.push(
                self.w as f32 * 0.5,
                (self.h as f32 * 0.55).max(6.0),
                "Максимум 5 карт за ход!",
                self.theme.bg,
                self.theme.warn,
            );
            sfx.play(SfxKind::Hit);
        }
    }

    fn play_selected(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Playing {
            return;
        }
        let cards = self.selected_cards();
        if cards.is_empty() {
            self.popups.push(
                self.w as f32 * 0.5,
                (self.h as f32 * 0.55).max(6.0),
                "Выбери карты [↑] или [1-7]!",
                self.theme.bg,
                self.theme.accent,
            );
            sfx.play(SfxKind::Select);
            return;
        }

        let res = self.evaluate_cards(&cards);
        self.blind_score += res.total;
        self.total_score += res.total;
        self.best_score = self.best_score.max(self.total_score);
        self.hands_left -= 1;
        self.last_play_msg = format!(
            "Сыграно: {} · {} × {} = +{}",
            res.hand_ru,
            fmt_num(res.chips),
            fmt_num(res.mult),
            fmt_num(res.total)
        );

        for ji in res.triggered_jokers {
            if let Some(f) = self.joker_flash.get_mut(ji) {
                *f = 0.75;
            }
        }
        self.popups.push(
            self.w as f32 * 0.5,
            (self.h as f32 * 0.44).max(6.0),
            format!("+{} ОЧКОВ!", fmt_num(res.total)),
            self.theme.bg,
            self.theme.gold,
        );
        self.particles.burst(
            &mut self.rng,
            self.w as f32 * 0.5,
            self.h as f32 * 0.85,
            if res.total >= 300 { 36 } else { 20 },
            28.0,
            self.theme.gold,
            self.theme.accent,
            18.0,
        );
        sfx.play(if res.total >= 300 { SfxKind::Win } else { SfxKind::Coin });

        // Remove played cards and refill
        let mut keep_h = Vec::new();
        let mut keep_s = Vec::new();
        let mut keep_l = Vec::new();
        for i in 0..self.hand.len() {
            if !self.selected[i] {
                keep_h.push(self.hand[i]);
                keep_s.push(false);
                keep_l.push(0.0);
            }
        }
        self.hand = keep_h;
        self.selected = keep_s;
        self.lift = keep_l;
        self.refill_hand(true);

        if self.blind_score >= self.blind_target {
            // Beat blind -> reward money + open 3-Joker Russian Shop!
            let reward = 5 + self.hands_left.max(0) as i64 + if self.blind_idx == 2 { 3 } else { 0 };
            self.money += reward;
            self.open_shop();
            self.popups.push(
                self.w as f32 * 0.5,
                5.0,
                format!("БЛАЙНД ПРОЙДЕН! +${}", reward),
                self.theme.bg,
                self.theme.good,
            );
            sfx.play(SfxKind::Win);
        } else if self.hands_left <= 0 {
            self.phase = Phase::GameOver;
            sfx.play(SfxKind::Crash);
        }
    }

    fn discard_selected(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Playing || self.discards_left <= 0 {
            return;
        }
        if !self.selected.iter().any(|&b| b) {
            self.popups.push(
                self.w as f32 * 0.5,
                (self.h as f32 * 0.55).max(6.0),
                "Отметь карты для сброса [↑ / 1-7]",
                self.theme.bg,
                self.theme.muted,
            );
            return;
        }
        self.discards_left -= 1;
        let mut keep_h = Vec::new();
        let mut keep_s = Vec::new();
        let mut keep_l = Vec::new();
        for i in 0..self.hand.len() {
            if !self.selected[i] {
                keep_h.push(self.hand[i]);
                keep_s.push(false);
                keep_l.push(0.0);
            }
        }
        self.hand = keep_h;
        self.selected = keep_s;
        self.lift = keep_l;
        self.refill_hand(true);
        sfx.play(SfxKind::Card);
    }

    fn open_shop(&mut self) {
        self.roll_shop_items();
        self.shop_cursor = 0;
        self.phase = Phase::Shop;
    }

    fn roll_shop_items(&mut self) {
        let mut pool: Vec<JokerKind> = JokerKind::ALL
            .iter()
            .copied()
            .filter(|jk| !self.jokers.contains(jk))
            .collect();
        if pool.len() < 3 {
            pool = JokerKind::ALL.to_vec();
        }
        self.rng.shuffle(&mut pool);
        self.shop_items = pool.into_iter().take(3).map(Some).collect();
    }

    fn buy_shop_joker(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.phase != Phase::Shop || idx >= self.shop_items.len() {
            return;
        }
        let Some(jk) = self.shop_items[idx] else { return };
        if self.jokers.len() >= 5 {
            self.popups.push(
                self.w as f32 * 0.5,
                6.0,
                "Все 5 слотов Джокеров заняты!",
                self.theme.bg,
                self.theme.warn,
            );
            sfx.play(SfxKind::Hit);
            return;
        }
        if self.money < jk.price() {
            self.popups.push(
                self.w as f32 * 0.5,
                6.0,
                format!("Не хватает денег (нужно ${})", jk.price()),
                self.theme.bg,
                self.theme.bad,
            );
            sfx.play(SfxKind::Hit);
            return;
        }
        self.money -= jk.price();
        self.jokers.push(jk);
        self.joker_flash.push(0.9);
        self.shop_items[idx] = None;
        self.popups.push(
            self.w as f32 * 0.5,
            6.0,
            format!("КУПЛЕН: {}!", jk.name_ru()),
            self.theme.bg,
            self.theme.gold,
        );
        sfx.play(SfxKind::Confirm);
    }

    fn next_blind(&mut self, sfx: &mut Sfx) {
        if self.blind_idx < 2 {
            self.blind_idx += 1;
        } else {
            self.blind_idx = 0;
            self.ante += 1;
        }
        self.setup_blind(true);
        sfx.play(SfxKind::Card);
    }
}

impl Game for DevilsAnteGame {
    fn title(&self) -> &str {
        "Devil's Ante"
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
            self.ever_played = true;
            self.reset_run();
            sfx.play(SfxKind::Card);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.ever_played = true;
                    self.reset_run();
                    sfx.play(SfxKind::Card);
                }
            }
            Phase::Playing => match key {
                Key::Left => {
                    if !self.hand.is_empty() {
                        self.cursor = (self.cursor + self.hand.len() - 1) % self.hand.len();
                        sfx.play(SfxKind::Select);
                    }
                }
                Key::Right => {
                    if !self.hand.is_empty() {
                        self.cursor = (self.cursor + 1) % self.hand.len();
                        sfx.play(SfxKind::Select);
                    }
                }
                Key::Up | Key::Action => self.toggle_select(self.cursor, sfx),
                Key::Digit(d) if (1..=7).contains(&d) => {
                    let i = (d - 1) as usize;
                    if i < self.hand.len() {
                        self.cursor = i;
                        self.toggle_select(i, sfx);
                    }
                }
                Key::Space | Key::Enter => self.play_selected(sfx),
                Key::Down | Key::Alt => self.discard_selected(sfx),
                _ => {}
            },
            Phase::Shop => match key {
                Key::Left => {
                    self.shop_cursor = (self.shop_cursor + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.shop_cursor = (self.shop_cursor + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.shop_cursor = (d - 1) as usize;
                    self.buy_shop_joker(self.shop_cursor, sfx);
                }
                Key::Space | Key::Up => self.buy_shop_joker(self.shop_cursor, sfx),
                Key::Alt => {
                    if self.money >= 2 {
                        self.money -= 2;
                        self.roll_shop_items();
                        sfx.play(SfxKind::Chip);
                    }
                }
                Key::Down | Key::Enter => self.next_blind(sfx),
                _ => {}
            },
            Phase::GameOver => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.reset_run();
                    sfx.play(SfxKind::Card);
                }
            }
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        for i in 0..self.hand.len() {
            self.hand[i].step(dt);
            let target = if self.selected[i] { 1.0 } else { 0.0 };
            self.lift[i] += (target - self.lift[i]) * (dt * 15.0).min(1.0);
        }
        for f in &mut self.joker_flash {
            if *f > 0.0 {
                *f = (*f - dt).max(0.0);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Burgundy);

        let stats = [
            ("АНТЕ", format!("{}", self.ante), th.accent),
            ("РУК", format!("{}", self.hands_left), if self.hands_left <= 1 { th.bad } else { th.accent2 }),
            ("СБРОС", format!("{}", self.discards_left), th.warn),
            ("ДЕНЬГИ", format!("${}", self.money), th.gold),
        ];
        draw_top_stats(canvas, th, "♦ DEVIL'S ANTE", &stats, None);

        let bot_y = play_bottom_row(canvas.h);

        // --- BOSS BLIND PROGRESS BAR (rows 2..3) ---
        let bar_r = 2usize;
        let bar_w = canvas.w.saturating_sub(12).min(140);
        let bar_x = canvas.w.saturating_sub(bar_w) / 2;
        let frac = (self.blind_score as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.0);
        let boss_col = if self.blind_idx == 2 { th.bad } else { th.accent };
        draw_bar_px(
            canvas,
            bar_x as i32,
            (bar_r * 2) as i32,
            bar_w as i32,
            2,
            frac,
            boss_col,
            th.gold,
            th.panel,
        );
        let blind_txt = format!(
            " {}  ·  СЧЁТ: {} / {} ",
            self.blind_name(),
            fmt_num(self.blind_score),
            fmt_num(self.blind_target)
        );
        let bx = canvas.w.saturating_sub(blind_txt.chars().count() + 2) / 2;
        canvas.put_pill(bx, bar_r + 1, &blind_txt, th.gold, lerp_rgb(th.panel, boss_col, 0.22), true);

        // --- ANIMATED PIXEL-ART JOKER SHELF (top) ---
        let joker_r = bar_r + 2;
        let tall_jokers = canvas.h >= 34;
        let joker_h = if tall_jokers { 6 } else if canvas.h >= 26 { 3 } else { 1 };
        let jw = ((canvas.w.saturating_sub(14)) / 5).clamp(10, 30);
        let total_jw = 5 * jw + 4 * 2;
        let jx0 = canvas.w.saturating_sub(total_jw) / 2;

        if joker_h == 1 {
            // Compact single-line joker ribbon on tiny 24-row screens
            let mut line = String::from("Джокеры: ");
            for (i, jk) in self.jokers.iter().enumerate() {
                if i > 0 { line.push_str(" · "); }
                line.push_str(&format!("{} ({})", jk.name_ru(), jk.short_effect()));
            }
            canvas.put_text_centered(2, canvas.w.saturating_sub(4), joker_r, &line, th.gold, None, true);
        } else {
            for slot in 0..5 {
                let sx = jx0 + slot * (jw + 2);
                if let Some(&jk) = self.jokers.get(slot) {
                    let flash = self.joker_flash.get(slot).copied().unwrap_or(0.0);
                    let bob = if flash > 0.0 { 1 } else { 0 };
                    let sr = joker_r.saturating_sub(bob);
                    let jbg = if flash > 0.0 {
                        lerp_rgb(th.panel, th.gold, 0.35)
                    } else {
                        lerp_rgb(th.bg2, jk.accent(), 0.14)
                    };
                    let jbdr = if flash > 0.0 { th.gold } else { jk.accent() };
                    canvas.draw_panel(sx, sr, jw, joker_h, jbg, jbdr, None, false);

                    if tall_jokers {
                        let px = (sx + 5) as i32;
                        let py = ((sr + 3) * 2) as i32;
                        blit_sprite_centered(
                            canvas,
                            jk.sprite(),
                            JOKER_PAL,
                            px,
                            py,
                            1.0,
                            1.0,
                            false,
                            Some(OUTLINE_DARK),
                            if flash > 0.4 { Some(th.gold) } else { None },
                        );
                        canvas.put_text_clipped(sx + 10, sr + 1, jw.saturating_sub(11), jk.name_ru(), th.text, Some(jbg), true);
                        canvas.put_text_clipped(sx + 10, sr + 3, jw.saturating_sub(11), jk.short_effect(), th.gold, Some(jbg), true);
                    } else {
                        let lbl = format!("{} {}", jk.name_ru(), jk.short_effect());
                        canvas.put_text_centered(sx + 1, jw - 2, sr + 1, &lbl, th.gold, Some(jbg), true);
                    }
                } else {
                    let ebg = lerp_rgb(th.bg, th.bg2, 0.55);
                    canvas.draw_panel(sx, joker_r, jw, joker_h, ebg, lerp_rgb(th.bg2, th.border, 0.45), None, false);
                    canvas.put_text_centered(sx + 1, jw - 2, joker_r + joker_h / 2, "Слот Джокера", th.muted, Some(ebg), false);
                }
            }
        }

        // --- LIVE FORMULA PREVIEW (BIGFONT: ФИШКИ × МУЛЬТ = ИТОГ!) ---
        let sel_cards = self.selected_cards();
        let preview_cards = if sel_cards.is_empty() {
            self.hand.get(self.cursor).map(|c| vec![c.card]).unwrap_or_default()
        } else {
            sel_cards.clone()
        };
        let formula = self.evaluate_cards(&preview_cards);

        let formula_r = joker_r + joker_h + 1;
        let big_formula = canvas.h >= 38 && canvas.w >= 100;
        let eq_str = format!("{} × {} = {}", formula.chips, formula.mult, formula.total);
        let sy_big = if big_formula && canvas.h >= 56 { 2 } else { 1 };
        let formula_h = if !big_formula { 4 } else if sy_big == 2 { 11 } else { 7 };
        let fw = canvas.w.saturating_sub(14).min(118).max(42).min(canvas.w.saturating_sub(4));
        let fx = canvas.w.saturating_sub(fw) / 2;
        let fbg = lerp_rgb(th.bg, th.panel, 0.90);
        let fbdr = if !sel_cards.is_empty() { th.gold } else { th.border };
        canvas.draw_panel(fx, formula_r, fw, formula_h, fbg, fbdr, None, false);

        let tag_str = if sel_cards.is_empty() {
            format!("ПРЕДПРОСМОТР ({}) · Выбери до 5 карт [↑ / 1-7]", formula.hand_ru)
        } else {
            format!("КОМБИНАЦИЯ: {} ({} карт)", formula.hand_ru, sel_cards.len())
        };
        canvas.put_text_centered(fx + 2, fw - 4, formula_r + 1, &tag_str, if sel_cards.is_empty() { th.muted } else { th.gold }, Some(fbg), true);

        if big_formula {
            let sx = if canvas.w >= 190 && eq_str.chars().count() <= 16 { 2 } else { 1 };
            let eq_py = ((formula_r + 2) * 2 + 1) as i32;
            draw_big_centered(
                canvas,
                (canvas.w / 2) as i32,
                eq_py,
                &eq_str,
                sx,
                sy_big,
                if sel_cards.is_empty() { th.accent2 } else { th.gold },
                if sel_cards.is_empty() { th.muted } else { th.accent },
                true,
            );
        } else {
            let line = format!("ФИШКИ {}  ×  МУЛЬТ {}  =  {} ОЧКОВ", formula.chips, formula.mult, formula.total);
            canvas.put_text_centered(
                fx + 2,
                fw - 4,
                formula_r + 2,
                &line,
                if sel_cards.is_empty() { th.accent2 } else { th.gold },
                Some(fbg),
                true,
            );
        }

        // --- 7 GIANT HAND CARDS WITH SMOOTH UPWARD LIFT ---
        let hand_top = formula_r + formula_h + if big_formula { 2 } else { 1 };
        let hand_avail_h = bot_y.saturating_sub(hand_top + 2).max(5);
        let avail_w = canvas.w.saturating_sub(8);
        let (cw, ch) = pick_card_size(avail_w, hand_avail_h, self.hand.len().max(7));
        let gap = if cw >= 15 { 3 } else if cw >= 11 { 2 } else { 1 };
        let (start_x, step_x) = card_row_layout(4, avail_w, cw, gap, self.hand.len());
        let base_r = bot_y.saturating_sub(ch + 1).max(hand_top);
        let max_lift = if ch >= 11 { 3.0 } else if ch >= 7 { 2.0 } else { 1.0 };
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = formula_r;

        for (i, &ac) in self.hand.iter().enumerate() {
            let cx = start_x + i * step_x;
            let lift_rows = (self.lift[i] * max_lift).round() as usize;
            let cr = base_r.saturating_sub(lift_rows);
            let is_sel = self.selected[i];
            let is_cur = self.phase == Phase::Playing && self.cursor == i;
            let hi = if is_sel {
                Some(th.gold)
            } else if is_cur {
                Some(th.accent2)
            } else {
                None
            };
            draw_anim_card(canvas, cx, cr, shoe_col, shoe_row, cw, ch, ac, hi);

            if is_sel && cr >= 2 {
                let badge = if cw >= 11 { "ВЫБРАНО" } else { "▲" };
                let bx = cx + cw.saturating_sub(badge.chars().count() + 2) / 2;
                canvas.put_pill(bx, cr - 1, badge, th.bg, th.gold, true);
            } else if is_cur && cr >= 2 {
                canvas.put_char(cx + cw / 2, cr - 1, '▼', th.accent2, None, true);
            }

            let num_r = base_r + ch;
            if num_r < bot_y {
                let tag = format!("[{}]", i + 1);
                let col = if is_sel { th.gold } else if is_cur { th.accent2 } else { th.muted };
                canvas.put_text_centered(cx, cw, num_r, &tag, col, None, is_sel || is_cur);
            }
        }

        // Last played summary subtle strip if space permits
        if !self.last_play_msg.is_empty() && base_r > formula_r + formula_h + 3 {
            canvas.put_text_centered(4, avail_w, formula_r + formula_h + 1, &self.last_play_msg, th.good, None, false);
        }

        // --- CLEAN 3-JOKER RUSSIAN SHOP OVERLAY ---
        if self.phase == Phase::Shop {
            let mw = canvas.w.saturating_sub(8).min(138).max(46).min(canvas.w.saturating_sub(2));
            let mh = canvas.h.saturating_sub(10).min(24).max(12).min(canvas.h.saturating_sub(4));
            let mx = canvas.w.saturating_sub(mw) / 2;
            let my = (canvas.h.saturating_sub(mh + 4) / 2).max(3);
            let sbg = lerp_rgb(th.bg, th.panel, 0.96);
            let title = format!("МАГАЗИН ДЖОКЕРОВ · БАЛАНС: ${} · СЛОТЫ: {}/5", self.money, self.jokers.len());
            canvas.draw_panel(mx, my, mw, mh, sbg, th.gold, Some((title.as_str(), th.gold)), true);

            let card_gap = 2usize;
            let card_w = (mw.saturating_sub(8 + card_gap * 2)) / 3;
            let card_h = mh.saturating_sub(5);
            let cy0 = my + 2;

            for i in 0..3 {
                let cx0 = mx + 4 + i * (card_w + card_gap);
                let sel = self.shop_cursor == i;
                if let Some(jk) = self.shop_items.get(i).copied().flatten() {
                    let cbg = if sel { lerp_rgb(th.panel, jk.accent(), 0.22) } else { th.bg2 };
                    let cbdr = if sel { th.gold } else { th.border };
                    if sel {
                        canvas.draw_focus_panel(cx0, cy0, card_w, card_h, cbg, cbdr);
                    } else {
                        canvas.draw_panel(cx0, cy0, card_w, card_h, cbg, cbdr, None, false);
                    }
                    let head = format!("[{}] {}", i + 1, jk.name_ru());
                    canvas.put_text_centered(cx0 + 1, card_w - 2, cy0 + 1, &head, if sel { th.gold } else { jk.accent() }, Some(cbg), true);

                    if card_h >= 9 {
                        let sp_y = ((cy0 + card_h / 2) * 2) as i32 - 2;
                        let sc = if card_w >= 28 && card_h >= 14 { 1.8 } else { 1.1 };
                        blit_sprite_centered(
                            canvas,
                            jk.sprite(),
                            JOKER_PAL,
                            (cx0 + card_w / 2) as i32,
                            sp_y,
                            sc,
                            sc,
                            false,
                            Some(OUTLINE_DARK),
                            None,
                        );
                    }
                    let price_col = if self.money >= jk.price() { th.good } else { th.bad };
                    let info_r = (cy0 + card_h).saturating_sub(3);
                    canvas.put_text_centered(cx0 + 1, card_w - 2, info_r, &format!("ЦЕНА: ${} · {}", jk.price(), jk.short_effect()), price_col, Some(cbg), true);
                    canvas.put_text_centered(cx0 + 1, card_w - 2, info_r + 1, jk.desc_ru(), th.text, Some(cbg), false);
                } else {
                    canvas.draw_panel(cx0, cy0, card_w, card_h, th.bg, th.border, None, false);
                    canvas.put_text_centered(cx0 + 1, card_w - 2, cy0 + card_h / 2, "КУПЛЕНО ✓", th.good, Some(th.bg), true);
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        match self.phase {
            Phase::Playing => {
                let n = sel_cards.len();
                let play_lbl = if n > 0 { format!("СЫГРАТЬ ({})", n) } else { "СЫГРАТЬ РУКУ".into() };
                let disc_lbl = format!("СБРОСИТЬ ({})", self.discards_left);
                let mut btns = vec![
                    ActionBtn::normal("↑ / 1-7", "ВЫБРАТЬ КАРТУ", th.gold),
                    ActionBtn::primary("Space", &play_lbl, th.good),
                ];
                if self.discards_left > 0 {
                    btns.push(ActionBtn::normal("↓ / X", &disc_lbl, th.warn));
                }
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Shop => {
                let mut btns = vec![
                    ActionBtn::primary("Space / 1-3", "КУПИТЬ ДЖОКЕРА", th.gold),
                    ActionBtn::normal("↓ / Enter", "ДАЛЬШЕ К БЛАЙНДУ", th.good),
                ];
                if self.money >= 2 {
                    btns.push(ActionBtn::normal("X", "ОБНОВИТЬ ($2)", th.accent2));
                }
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::GameOver => {
                let cause = format!(
                    "Набрано {} из {} на Анте {} ({})",
                    fmt_num(self.blind_score),
                    fmt_num(self.blind_target),
                    self.ante,
                    self.blind_name()
                );
                let score_l = format!("Итоговый счёт: {} · Рекорд: {}", fmt_num(self.total_score), fmt_num(self.best_score));
                draw_gameover_card(
                    canvas,
                    th,
                    "БЛАЙНД НЕ ПРОБИТ!",
                    &cause,
                    "Совет: покупай Джокеров на ×Мульт и собирай Флеш / Фулл-Хаус!",
                    &score_l,
                    false,
                    None,
                    self.t,
                );
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "DEVIL'S ANTE",
                    "Собирай покерные комбинации и разгоняй формулу Фишки × Мульт Джокерами!",
                    &[
                        ("ФИШКИ × МУЛЬТ", th.gold, "Формула счёта видна вживую до нажатия «Сыграть»"),
                        ("ДЖОКЕРЫ", th.accent, "После каждого Блайнда покупай Джокеров в Магазине"),
                    ],
                    &[
                        ("← / →", "Перемещать курсор по 7 картам"),
                        ("↑ / 1-7", "Поднять / выбрать карту (до 5 шт.)"),
                        ("Space", "Сыграть выбранную комбинацию"),
                        ("↓ / X", "Сбросить ненужные карты и добрать новые"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: DEVIL'S ANTE",
                &[
                    "Цель каждого Блайнда — набрать нужный счёт за 4 сыгранные руки.",
                    "Отмечай до 5 карт ([↑] или [1-7]) — они поднимутся вверх, а сверху покажется точный счёт.",
                    "Не нравится рука? Выбери лишние карты и нажми [↓ / X], чтобы сбросить их (3 сброса).",
                    "После победы над Блайндом открывается Магазин Джокеров (максимум 5 слотов).",
                    "Каждый 3-й Блайнд — Босс с особым условием! Нажми [R] для нового забега.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.total_score
    }

    fn best(&self) -> i64 {
        self.best_score
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_devils_ante(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DevilsAnteGame::new(w, h))
}
