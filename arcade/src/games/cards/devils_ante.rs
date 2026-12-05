//! Devil's Ante — Balatro-Style 32/64-Bit HD Poker Roguelike:
//! 7 GIANT hand cards with smooth upward lift ([↑] / [1-7]), 32-bit beveled gilded Joker shelf
//! powered by native `draw_hd_icon`, velvet table spotlight with animated glowing Chip × Mult
//! plasma aura (flares hotter as score climbs!), Boss Blind modifier badges, live hand & exact
//! score preview, and an interactive Joker + Tarot/Planet Shop between Blinds.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::kits::{pick_card_size, standard_deck, Card, Suit};
use crate::engine::lighting::{MaterialRamp, ShadowCaster, Vec3};
use crate::engine::mesh3d::mesh_humanoid;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText, MeshPoint};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_rank_suit, card_row_layout, card_row_span, describe_hand_lang, draw_anim_card,
    draw_beveled_box_hd, draw_felt_backdrop, draw_hand_glow, ease_out_cubic, emit_ambient_motes,
    emit_button_row, emit_candle, emit_card_shoe, emit_chip_cluster, emit_help_modal,
    emit_hud_banner, emit_hud_pill, emit_start_modal, eval_best_of, handle_zoom_key,
    play_bottom_row, setup_card_table, step_cam_zoom, AnimCard, FeltStyle, PokerCat,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
    EmeraldBaron,
    GoldenMidas,
}

impl JokerKind {
    const ALL: [JokerKind; 12] = [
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
        JokerKind::EmeraldBaron,
        JokerKind::GoldenMidas,
    ];

    fn icon_key(self) -> &'static str {
        match self {
            JokerKind::Fool | JokerKind::PairImp => "joker",
            JokerKind::HeartAce => "star",
            JokerKind::SpadeJack | JokerKind::MultDevil => "skull",
            JokerKind::FlushKing | JokerKind::GoldCrown => "crown",
            JokerKind::StraightDemon | JokerKind::EmeraldBaron => "emerald",
            JokerKind::CrimsonMini | JokerKind::ArcaneMage => "diamond",
            JokerKind::GoldenMidas => "coin",
        }
    }

    fn name_ru(self) -> &'static str {
        match self {
            JokerKind::Fool => "Шут Удачи",
            JokerKind::HeartAce => "Алая Звезда",
            JokerKind::SpadeJack => "Пиковый Череп",
            JokerKind::PairImp => "Парный Шут",
            JokerKind::FlushKing => "Король Флеша",
            JokerKind::StraightDemon => "Изумруд Стрита",
            JokerKind::GoldCrown => "Золотая Корона",
            JokerKind::CrimsonMini => "Алый Кристалл",
            JokerKind::MultDevil => "Дьявол ×2",
            JokerKind::ArcaneMage => "Маг Кристаллов",
            JokerKind::EmeraldBaron => "Барон Сетов",
            JokerKind::GoldenMidas => "Золотой Мидас",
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
            JokerKind::ArcaneMage => "+75Ф +4М",
            JokerKind::EmeraldBaron => "×2 Сет/Фулл/Каре",
            JokerKind::GoldenMidas => "+12Ф за $1",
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
            JokerKind::GoldCrown => "+50 Фишек за каждого J, Q, K, A в руке",
            JokerKind::CrimsonMini => "+10 к Множителю, если сыграно ≤3 карт",
            JokerKind::MultDevil => "Удваивает итоговый Множитель (×2) всегда!",
            JokerKind::ArcaneMage => "Всегда даёт +75 Фишек и +4 Множителя",
            JokerKind::EmeraldBaron => "Удваивает Множитель (×2) за Сет, Фулл-Хаус, Каре!",
            JokerKind::GoldenMidas => "+12 Фишек за каждый $1 в твоём кошельке",
        }
    }

    fn name_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.name_ru(),
            Lang::En => match self {
                JokerKind::Fool => "Lucky Fool",
                JokerKind::HeartAce => "Crimson Star",
                JokerKind::SpadeJack => "Spade Skull",
                JokerKind::PairImp => "Pair Imp",
                JokerKind::FlushKing => "Flush King",
                JokerKind::StraightDemon => "Straight Demon",
                JokerKind::GoldCrown => "Gold Crown",
                JokerKind::CrimsonMini => "Crimson Shard",
                JokerKind::MultDevil => "Devil ×2",
                JokerKind::ArcaneMage => "Arcane Mage",
                JokerKind::EmeraldBaron => "Trips Baron",
                JokerKind::GoldenMidas => "Golden Midas",
            },
        }
    }

    fn short_effect_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.short_effect(),
            Lang::En => match self {
                JokerKind::Fool => "+4 Mult",
                JokerKind::HeartAce => "+4 Mult / ♥",
                JokerKind::SpadeJack => "+45 Chp / ♠",
                JokerKind::PairImp => "×2 Pair",
                JokerKind::FlushKing => "×2.5 Flush",
                JokerKind::StraightDemon => "×2.5 Str.",
                JokerKind::GoldCrown => "+50 J-A",
                JokerKind::CrimsonMini => "+10M (≤3)",
                JokerKind::MultDevil => "×2 Mult!",
                JokerKind::ArcaneMage => "+75C +4M",
                JokerKind::EmeraldBaron => "×2 Trips+",
                JokerKind::GoldenMidas => "+12C / $1",
            },
        }
    }

    fn desc_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.desc_ru(),
            Lang::En => match self {
                JokerKind::Fool => "Always grants +4 Mult",
                JokerKind::HeartAce => "+4 Mult per ♥ card played",
                JokerKind::SpadeJack => "+45 Chips per ♠ card played",
                JokerKind::PairImp => "Doubles Mult (×2) on Pair / 2 Pair",
                JokerKind::FlushKing => "×2.5 Mult on any Flush!",
                JokerKind::StraightDemon => "×2.5 Mult on any Straight!",
                JokerKind::GoldCrown => "+50 Chips per J, Q, K, A played",
                JokerKind::CrimsonMini => "+10 Mult when playing ≤3 cards",
                JokerKind::MultDevil => "Doubles total Mult (×2) always!",
                JokerKind::ArcaneMage => "+75 Chips and +4 Mult always",
                JokerKind::EmeraldBaron => "×2 Mult on Trips, Full House, Quads!",
                JokerKind::GoldenMidas => "+12 Chips per $1 you hold",
            },
        }
    }

    fn price(self) -> i64 {
        match self {
            JokerKind::Fool => 4,
            JokerKind::HeartAce | JokerKind::SpadeJack | JokerKind::CrimsonMini => 5,
            JokerKind::PairImp | JokerKind::GoldCrown | JokerKind::ArcaneMage | JokerKind::GoldenMidas => 6,
            JokerKind::FlushKing | JokerKind::StraightDemon | JokerKind::EmeraldBaron => 7,
            JokerKind::MultDevil => 8,
        }
    }

    fn accent(self) -> Rgb {
        match self {
            JokerKind::Fool => rgb(246, 204, 96),
            JokerKind::HeartAce => rgb(242, 92, 122),
            JokerKind::SpadeJack => rgb(118, 204, 246),
            JokerKind::PairImp => rgb(244, 144, 86),
            JokerKind::FlushKing => rgb(206, 132, 246),
            JokerKind::StraightDemon => rgb(96, 228, 156),
            JokerKind::GoldCrown => rgb(252, 218, 102),
            JokerKind::CrimsonMini => rgb(244, 104, 118),
            JokerKind::MultDevil => rgb(246, 78, 134),
            JokerKind::ArcaneMage => rgb(104, 224, 250),
            JokerKind::EmeraldBaron => rgb(88, 226, 168),
            JokerKind::GoldenMidas => rgb(252, 208, 86),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TarotKind {
    Sun,
    Empress,
    Planet,
    Hermit,
    Wheel,
}

impl TarotKind {
    const ALL: [TarotKind; 5] = [
        TarotKind::Sun,
        TarotKind::Empress,
        TarotKind::Planet,
        TarotKind::Hermit,
        TarotKind::Wheel,
    ];

    fn icon_key(self) -> &'static str {
        match self {
            TarotKind::Sun => "star",
            TarotKind::Empress => "crown",
            TarotKind::Planet => "emerald",
            TarotKind::Hermit => "coin",
            TarotKind::Wheel => "diamond",
        }
    }

    fn name_ru(self) -> &'static str {
        match self {
            TarotKind::Sun => "ТАРО: СОЛНЦЕ",
            TarotKind::Empress => "ТАРО: ИМПЕРАТРИЦА",
            TarotKind::Planet => "ПЛАНЕТА: ЮПИТЕР",
            TarotKind::Hermit => "ТАРО: ОТШЕЛЬНИК",
            TarotKind::Wheel => "ТАРО: КОЛЕСО УДАЧИ",
        }
    }

    fn desc_ru(self) -> &'static str {
        match self {
            TarotKind::Sun => "Навсегда +30 Фишек ко всем сыгранным рукам!",
            TarotKind::Empress => "Навсегда +2 к Множителю всех сыгранных рук!",
            TarotKind::Planet => "Повышает Уровень комбинаций (+20 Фишек и +2 Мульт навсегда)!",
            TarotKind::Hermit => "+1 дополнительная Рука и +1 Сброс в следующем Блайнде!",
            TarotKind::Wheel => "Навсегда +25 Фишек и +$4 бонус за следующий Блайнд!",
        }
    }

    fn name_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.name_ru(),
            Lang::En => match self {
                TarotKind::Sun => "TAROT: THE SUN",
                TarotKind::Empress => "TAROT: EMPRESS",
                TarotKind::Planet => "PLANET: JUPITER",
                TarotKind::Hermit => "TAROT: HERMIT",
                TarotKind::Wheel => "TAROT: WHEEL",
            },
        }
    }

    fn desc_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.desc_ru(),
            Lang::En => match self {
                TarotKind::Sun => "Permanently +30 Chips to all played hands!",
                TarotKind::Empress => "Permanently +2 Mult to all played hands!",
                TarotKind::Planet => "Level up hands (+20 Chips & +2 Mult forever)!",
                TarotKind::Hermit => "+1 Hand and +1 Discard on the next Blind!",
                TarotKind::Wheel => "Permanently +25 Chips & +$4 next Blind bonus!",
            },
        }
    }

    fn price(self) -> i64 {
        match self {
            TarotKind::Hermit => 2,
            TarotKind::Sun | TarotKind::Planet | TarotKind::Wheel => 3,
            TarotKind::Empress => 4,
        }
    }

    fn accent(self) -> Rgb {
        match self {
            TarotKind::Sun => rgb(252, 206, 94),
            TarotKind::Empress => rgb(236, 118, 224),
            TarotKind::Planet => rgb(98, 232, 168),
            TarotKind::Hermit => rgb(246, 198, 88),
            TarotKind::Wheel => rgb(104, 224, 252),
        }
    }
}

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
    hand_en: String,
    chips: i64,
    mult: i64,
    total: i64,
    triggered_jokers: Vec<usize>,
}

pub struct DevilsAnteGame {
    w: usize,
    h: usize,
    theme: Theme,
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    perm_chips: i64,
    perm_mult: i64,
    hand_level: i32,
    next_bonus_hands: i32,
    next_bonus_discards: i32,
    next_bonus_money: i64,
    total_score: i64,
    best_score: i64,
    last_play_msg: String,
    shop_items: Vec<Option<JokerKind>>,
    shop_tarot: Option<TarotKind>,
    shop_cursor: usize, // 0..2 = jokers, 3 = tarot
    phase: Phase,
    ever_played: bool,
    show_help: bool,
    t: f32,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl DevilsAnteGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("noir")];
        let mut g = Self {
            w,
            h,
            theme: th,
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            perm_chips: 0,
            perm_mult: 0,
            hand_level: 1,
            next_bonus_hands: 0,
            next_bonus_discards: 0,
            next_bonus_money: 0,
            total_score: 0,
            best_score: 0,
            last_play_msg: String::new(),
            shop_items: Vec::new(),
            shop_tarot: None,
            shop_cursor: 0,
            phase: Phase::Start,
            ever_played: false,
            show_help: false,
            t: 0.0,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        };
        g.setup_blind(false);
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
                1 => "БОСС: КОСТИ СУДЬБЫ",
                2 => "БОСС: ЖАДНАЯ ТЕНЬ",
                _ => "БОСС: ТЁМНЫЙ КОРОЛЬ",
            },
        }
    }

    fn boss_modifier_ru(&self) -> Option<&'static str> {
        if self.blind_idx != 2 {
            return None;
        }
        Some(match self.ante % 3 {
            1 => "ДЕБАФФ: Карты Треф ♣ дают 0 фишек!",
            2 => "ДЕБАФФ: На 1 сброс меньше (всего 2)!",
            _ => "ДЕБАФФ: Цель усилена ×1.2!",
        })
    }

    fn blind_name_lang(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.blind_name(),
            Lang::En => match self.blind_idx {
                0 => "SMALL BLIND",
                1 => "BIG BLIND",
                _ => match self.ante % 3 {
                    1 => "BOSS: DICE OF FATE",
                    2 => "BOSS: GREED SHADOW",
                    _ => "BOSS: DARK KING",
                },
            },
        }
    }

    fn boss_modifier_lang(&self, lang: Lang) -> Option<&'static str> {
        if self.blind_idx != 2 {
            return None;
        }
        Some(match (self.ante % 3, lang) {
            (_, Lang::Ru) => self.boss_modifier_ru().unwrap(),
            (1, Lang::En) => "DEBUFF: Clubs ♣ give 0 chips!",
            (2, Lang::En) => "DEBUFF: 1 fewer discard (only 2)!",
            (_, Lang::En) => "DEBUFF: Blind target boosted ×1.2!",
        })
    }

    fn clubs_debuffed(&self) -> bool {
        self.blind_idx == 2 && self.ante % 3 == 1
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
        self.perm_chips = 0;
        self.perm_mult = 0;
        self.hand_level = 1;
        self.next_bonus_hands = 0;
        self.next_bonus_discards = 0;
        self.next_bonus_money = 0;
        self.total_score = 0;
        self.last_play_msg.clear();
        self.particles.clear();
        self.popups.clear();
        self.setup_blind(true);
    }

    fn setup_blind(&mut self, play_anim: bool) {
        self.blind_score = 0;
        self.blind_target = Self::compute_target(self.ante, self.blind_idx);
        self.hands_left = 4 + self.next_bonus_hands;
        let base_disc = if self.blind_idx == 2 && self.ante % 3 == 2 { 2 } else { 3 };
        self.discards_left = base_disc + self.next_bonus_discards;
        self.next_bonus_hands = 0;
        self.next_bonus_discards = 0;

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
                hand_en: "SELECT CARDS [↑ / 1-7]".into(),
                chips: 0,
                mult: 0,
                total: 0,
                triggered_jokers: Vec::new(),
            };
        }
        let ev = eval_best_of(cards);
        let (base_c, base_m) = base_hand_chips_mult(ev.cat);
        let mut chips = base_c + self.perm_chips;
        let mut mult = base_m + self.perm_mult;
        let clubs_debuffed = self.clubs_debuffed();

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
                    chips += 75;
                    mult += 4;
                    hit = true;
                }
                JokerKind::EmeraldBaron => {
                    if matches!(ev.cat, PokerCat::ThreeOfKind | PokerCat::FullHouse | PokerCat::FourOfKind) {
                        mult *= 2;
                        hit = true;
                    }
                }
                JokerKind::GoldenMidas => {
                    if self.money > 0 {
                        chips += self.money * 12;
                        hit = true;
                    }
                }
            }
            if hit {
                triggered.push(ji);
            }
        }

        let total = chips * mult;
        FormulaEval {
            hand_ru: ev.label_ru,
            hand_en: describe_hand_lang(ev.cat, ev.key.1, Lang::En),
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
                *f = 0.85;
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
            if res.total >= 350 { 40 } else { 22 },
            30.0,
            self.theme.gold,
            self.theme.accent,
            18.0,
        );
        self.particles3d.spawn_sparks(
            &mut self.rng,
            Vec3::new(0.0, 0.5, 0.2),
            if res.total >= 350 { 36 } else { 20 },
            if res.total >= 350 { self.theme.gold } else { rgb(246, 98, 128) },
        );
        sfx.play(if res.total >= 350 { SfxKind::Win } else { SfxKind::Coin });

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
            let reward = 5
                + self.hands_left.max(0) as i64
                + if self.blind_idx == 2 { 4 } else { 0 }
                + self.next_bonus_money;
            self.next_bonus_money = 0;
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
        let ti = self.rng.range_usize(0, TarotKind::ALL.len());
        self.shop_tarot = Some(TarotKind::ALL[ti]);
    }

    fn buy_shop_slot(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.phase != Phase::Shop {
            return;
        }
        if idx == 3 {
            let Some(tarot) = self.shop_tarot else { return };
            if self.money < tarot.price() {
                self.popups.push(
                    self.w as f32 * 0.5,
                    6.0,
                    format!("Не хватает денег (нужно ${})", tarot.price()),
                    self.theme.bg,
                    self.theme.bad,
                );
                sfx.play(SfxKind::Hit);
                return;
            }
            self.money -= tarot.price();
            self.shop_tarot = None;
            match tarot {
                TarotKind::Sun => self.perm_chips += 30,
                TarotKind::Empress => self.perm_mult += 2,
                TarotKind::Planet => {
                    self.hand_level += 1;
                    self.perm_chips += 20;
                    self.perm_mult += 2;
                }
                TarotKind::Hermit => {
                    self.next_bonus_hands += 1;
                    self.next_bonus_discards += 1;
                }
                TarotKind::Wheel => {
                    self.perm_chips += 25;
                    self.next_bonus_money += 4;
                }
            }
            self.popups.push(
                self.w as f32 * 0.5,
                6.0,
                format!("АКТИВИРОВАНО: {}!", tarot.name_ru()),
                self.theme.bg,
                tarot.accent(),
            );
            sfx.play(SfxKind::Win);
            return;
        }

        if idx >= self.shop_items.len() {
            return;
        }
        let Some(jk) = self.shop_items[idx] else { return };
        if self.jokers.len() >= 5 {
            self.popups.push(
                self.w as f32 * 0.5,
                6.0,
                "5/5 слотов занято! Жми [E], чтобы продать крайний Джокер",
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
        self.joker_flash.push(0.95);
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

    fn sell_last_joker(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Shop || self.jokers.len() <= 1 {
            return;
        }
        if let Some(jk) = self.jokers.pop() {
            self.joker_flash.pop();
            let refund = (jk.price() / 2).max(2);
            self.money += refund;
            self.popups.push(
                self.w as f32 * 0.5,
                6.0,
                format!("ПРОДАН {} (+${})", jk.name_ru(), refund),
                self.theme.bg,
                self.theme.accent2,
            );
            sfx.play(SfxKind::Coin);
        }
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(id) if (100..110).contains(&id) => {
                let i = (id - 100) as usize;
                if i < self.hand.len() {
                    self.cursor = i;
                    self.toggle_select(i, sfx);
                }
            }
            HitAction::Custom(1) => self.play_selected(sfx),
            HitAction::Custom(2) => self.discard_selected(sfx),
            HitAction::Custom(3) => {
                for s in &mut self.selected {
                    *s = false;
                }
                sfx.play(SfxKind::Select);
            }
            HitAction::Custom(id) if (200..=203).contains(&id) => {
                let slot = (id - 200) as usize;
                self.shop_cursor = slot;
                self.buy_shop_slot(slot, sfx);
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
                    self.shop_cursor = (self.shop_cursor + 3) % 4;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.shop_cursor = (self.shop_cursor + 1) % 4;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=4).contains(&d) => {
                    self.shop_cursor = (d - 1) as usize;
                    self.buy_shop_slot(self.shop_cursor, sfx);
                }
                Key::Space | Key::Up => self.buy_shop_slot(self.shop_cursor, sfx),
                Key::Alt => {
                    if self.money >= 2 {
                        self.money -= 2;
                        self.roll_shop_items();
                        sfx.play(SfxKind::Chip);
                    }
                }
                Key::Action => self.sell_last_joker(sfx),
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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
        let title_s = if self.hand_level > 1 || self.perm_chips > 0 || self.perm_mult > 0 {
            format!("♦ DEVIL'S ANTE · УР.{}", self.hand_level)
        } else {
            "♦ DEVIL'S ANTE".into()
        };
        draw_top_stats(canvas, th, &title_s, &stats, None);

        let bot_y = play_bottom_row(canvas.h);

        // --- LIVE FORMULA EVALUATION FIRST (drives Joker preview glow & Plasma heat!) ---
        let sel_cards = self.selected_cards();
        let preview_cards = if sel_cards.is_empty() {
            self.hand.get(self.cursor).map(|c| vec![c.card]).unwrap_or_default()
        } else {
            sel_cards.clone()
        };
        let formula = self.evaluate_cards(&preview_cards);
        let lethal_preview = !sel_cards.is_empty() && (self.blind_score + formula.total >= self.blind_target);

        // --- HD BOSS BLIND PROGRESS BAR + BOSS MODIFIER BADGE (rows 2..3) ---
        let bar_r = 2usize;
        let bar_w = canvas.w.saturating_sub(14).min(144);
        let bar_x = canvas.w.saturating_sub(bar_w) / 2;
        let frac = (self.blind_score as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.0);
        let preview_frac = if !sel_cards.is_empty() {
            ((self.blind_score + formula.total) as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.0)
        } else {
            frac
        };
        let is_boss = self.blind_idx == 2;
        let boss_col = if is_boss { rgb(238, 76, 98) } else { th.accent };

        let bhx = (bar_x * 2) as i32;
        let bhy = (bar_r * 2) as i32;
        let bhw = (bar_w * 2) as i32;
        canvas.fill_rect_grad_v_hd(bhx, bhy, bhw, 2, rgb(22, 14, 22), rgb(14, 9, 16));
        canvas.stroke_rect_hd(bhx - 1, bhy - 1, bhw + 2, 4, if is_boss { boss_col } else { rgb(98, 78, 56) });
        // Ghost preview bar showing projected score from currently selected hand!
        let pfw = ((bhw as f32) * preview_frac).round() as i32;
        if pfw > 0 {
            canvas.fill_rect_alpha_hd(bhx, bhy, pfw, 2, rgb(248, 212, 98), 0.36);
        }
        let fw_px = ((bhw as f32) * frac).round() as i32;
        if fw_px > 0 {
            canvas.fill_rect_grad_h_hd(bhx, bhy, fw_px, 2, boss_col, rgb(252, 214, 102));
            canvas.radial_glow_hd(bhx + fw_px, bhy + 1, 10, 3, th.gold, 0.40);
        }

        let blind_txt = if let Some(mod_ru) = self.boss_modifier_ru() {
            format!(
                " ☠ {} · {} / {} · {} ",
                self.blind_name(),
                fmt_num(self.blind_score),
                fmt_num(self.blind_target),
                mod_ru
            )
        } else {
            format!(
                " {} · СЧЁТ: {} / {} ",
                self.blind_name(),
                fmt_num(self.blind_score),
                fmt_num(self.blind_target)
            )
        };
        let bx = canvas.w.saturating_sub(blind_txt.chars().count() + 2) / 2;
        canvas.put_pill(
            bx,
            bar_r + 1,
            &blind_txt,
            if is_boss { rgb(255, 220, 214) } else { th.gold },
            lerp_rgb(th.panel, boss_col, if is_boss { 0.38 } else { 0.22 }),
            true,
        );

        // --- 32-BIT BEVELED GILDED JOKER SHELF (with `draw_hd_icon`!) ---
        let joker_r = bar_r + 3;
        let tall_jokers = canvas.h >= 34;
        let joker_h = if tall_jokers { 6 } else if canvas.h >= 26 { 3 } else { 1 };
        let jw = ((canvas.w.saturating_sub(14)) / 5).clamp(10, 32);
        let total_jw = 5 * jw + 4 * 2;
        let jx0 = canvas.w.saturating_sub(total_jw) / 2;

        if joker_h == 1 {
            let mut line = String::from("Джокеры: ");
            for (i, jk) in self.jokers.iter().enumerate() {
                if i > 0 {
                    line.push_str(" · ");
                }
                line.push_str(&format!("{} ({})", jk.name_ru(), jk.short_effect()));
            }
            canvas.put_text_centered(2, canvas.w.saturating_sub(4), joker_r, &line, th.gold, None, true);
        } else {
            for slot in 0..5 {
                let sx = jx0 + slot * (jw + 2);
                if let Some(&jk) = self.jokers.get(slot) {
                    let flash = self.joker_flash.get(slot).copied().unwrap_or(0.0);
                    let active_now = !sel_cards.is_empty() && formula.triggered_jokers.contains(&slot);
                    let bob = if flash > 0.0 { 1 } else { 0 };
                    let sr = joker_r.saturating_sub(bob);
                    let shx = (sx * 2) as i32;
                    let shy = (sr * 2) as i32;
                    let shw = (jw * 2) as i32;
                    let shh = (joker_h * 2) as i32;

                    let top_c = if flash > 0.0 {
                        lerp_rgb(rgb(64, 48, 28), th.gold, 0.36)
                    } else if active_now {
                        lerp_rgb(rgb(42, 26, 40), jk.accent(), 0.22)
                    } else {
                        lerp_rgb(rgb(30, 22, 34), jk.accent(), 0.14)
                    };
                    let bot_c = rgb(16, 12, 20);
                    let gold_rim = if flash > 0.0 || active_now {
                        rgb(252, 222, 112)
                    } else {
                        lerp_rgb(rgb(198, 158, 76), jk.accent(), 0.35)
                    };

                    if flash > 0.0 || active_now {
                        let gl_str = if flash > 0.0 { 0.38 } else { 0.22 };
                        canvas.radial_glow_hd(shx + shw / 2, shy + shh / 2, shw / 2 + 8, shh / 2 + 4, jk.accent(), gl_str);
                    }
                    draw_beveled_box_hd(
                        canvas,
                        shx,
                        shy,
                        shw,
                        shh,
                        top_c,
                        bot_c,
                        gold_rim,
                        scale_rgb(gold_rim, 0.42),
                        if flash > 0.0 || active_now { Some(th.gold) } else { Some(HD_OUTLINE) },
                    );

                    if tall_jokers {
                        // Left gilded medallion holding crisp native `draw_hd_icon`!
                        let icon_cx = shx + 12;
                        let icon_cy = shy + shh / 2;
                        canvas.radial_glow_hd(icon_cx, icon_cy, 11, 6, jk.accent(), 0.28);
                        draw_hd_icon(canvas, icon_cx, icon_cy, 4.4, jk.icon_key(), self.t);

                        let text_x = sx + 12;
                        let text_w = jw.saturating_sub(13);
                        canvas.put_text_clipped(text_x, sr + 1, text_w, jk.name_ru(), rgb(250, 244, 232), None, true);
                        canvas.put_text_clipped(text_x, sr + 3, text_w, jk.short_effect(), th.gold, None, true);
                        if active_now && jw >= 18 {
                            canvas.put_text_clipped(text_x, sr + 4, text_w, "★ АКТИВЕН", th.good, None, true);
                        }
                    } else {
                        let lbl = format!("{} {}", jk.name_ru(), jk.short_effect());
                        canvas.put_text_centered(sx + 1, jw - 2, sr + 1, &lbl, th.gold, None, true);
                    }
                } else {
                    let shx = (sx * 2) as i32;
                    let shy = (joker_r * 2) as i32;
                    let shw = (jw * 2) as i32;
                    let shh = (joker_h * 2) as i32;
                    canvas.fill_rect_grad_v_hd(shx, shy, shw, shh, rgb(22, 13, 20), rgb(14, 9, 14));
                    canvas.stroke_rect_hd(shx, shy, shw, shh, rgb(76, 48, 56));
                    canvas.put_text_centered(sx + 1, jw - 2, joker_r + joker_h / 2, "Слот Джокера", th.muted, None, false);
                }
            }
        }

        // --- CENTER VELVET SPOTLIGHT + ANIMATED CHIP × MULT PLASMA AURA ---
        let formula_r = joker_r + joker_h + 1;
        let big_formula = canvas.h >= 38 && canvas.w >= 100;
        let eq_str = format!("{} × {} = {}", formula.chips, formula.mult, formula.total);
        let sy_big = if big_formula && canvas.h >= 54 { 2 } else { 1 };
        let formula_h = if !big_formula { 4 } else if sy_big == 2 { 11 } else { 8 };
        let fw = canvas.w.saturating_sub(14).min(126).max(46).min(canvas.w.saturating_sub(4));
        let fx = canvas.w.saturating_sub(fw) / 2;

        // Heat climbs smoothly with selected hand power + blind progress!
        let hand_heat = (formula.total as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.5);
        let heat = (hand_heat * 0.85 + frac * 0.35).clamp(0.0, 1.5);
        let pulse = 0.72 + 0.28 * (self.t * (3.2 + heat * 4.5)).sin();

        let fh_x = (fx * 2) as i32;
        let fh_y = (formula_r * 2) as i32;
        let fh_w = (fw * 2) as i32;
        let fh_h = (formula_h * 2) as i32;
        let fcx = fh_x + fh_w / 2;
        let fcy = fh_y + fh_h / 2;

        // Rich velvet spotlight + dual sapphire (Chips) / crimson (Mult) / molten gold (Score) plasma aura!
        let aura_rx = (fh_w * 58 / 100).max(24);
        let aura_ry = (fh_h + 10).max(12);
        let core_col = if lethal_preview {
            rgb(255, 208, 86)
        } else if heat > 0.65 {
            rgb(246, 114, 88)
        } else {
            rgb(156, 72, 168)
        };
        canvas.radial_glow_hd(fcx - fh_w / 4, fcy, aura_rx / 2, aura_ry, rgb(58, 152, 242), 0.20 + 0.14 * heat * pulse);
        canvas.radial_glow_hd(fcx + fh_w / 4, fcy, aura_rx / 2, aura_ry, rgb(236, 68, 108), 0.20 + 0.14 * heat * pulse);
        canvas.radial_glow_hd(fcx, fcy, aura_rx / 2, aura_ry, core_col, (0.16 + 0.24 * heat) * pulse);

        // Animated crackling plasma arcs when heat climbs!
        if big_formula && (heat > 0.30 || lethal_preview) {
            let arc_col = if lethal_preview { rgb(255, 228, 118) } else { core_col };
            let n_arcs = if lethal_preview { 6 } else { 3 };
            for i in 0..n_arcs {
                let a0 = self.t * (1.8 + i as f32 * 0.4) + i as f32 * 1.1;
                let x0 = fcx as f32 + a0.cos() * (fh_w as f32 * 0.42);
                let y0 = fcy as f32 + a0.sin() * (fh_h as f32 * 0.56);
                let x1 = fcx as f32 + (a0 + 0.45).cos() * (fh_w as f32 * 0.48);
                let y1 = fcy as f32 + (a0 + 0.45).sin() * (fh_h as f32 * 0.62);
                canvas.aa_line_hd(x0, y0, x1, y1, arc_col, 0.55 * pulse);
            }
        }

        // Main beveled obsidian-velvet arena plaque
        let fbdr = if lethal_preview {
            rgb(255, 224, 108)
        } else if !sel_cards.is_empty() {
            th.gold
        } else {
            rgb(112, 78, 86)
        };
        draw_beveled_box_hd(
            canvas,
            fh_x,
            fh_y,
            fh_w,
            fh_h,
            rgb(34, 18, 28),
            rgb(16, 10, 18),
            fbdr,
            scale_rgb(fbdr, 0.45),
            if lethal_preview { Some(rgb(255, 224, 108)) } else { Some(HD_OUTLINE) },
        );

        // Live hand name + level + permanent Tarot aura summary
        let lvl_tag = if self.hand_level > 1 {
            format!(" (Ур.{})", self.hand_level)
        } else {
            String::new()
        };
        let tag_str = if sel_cards.is_empty() {
            format!("ПРЕДПРОСМОТР: {}{} · Выбери до 5 карт [↑ / 1-7]", formula.hand_ru, lvl_tag)
        } else if lethal_preview {
            format!("★ {}{} ({} шт.) · ПРОБИВАЕТ БЛАЙНД! ★", formula.hand_ru, lvl_tag, sel_cards.len())
        } else {
            format!("КОМБИНАЦИЯ: {}{} ({} карт)", formula.hand_ru, lvl_tag, sel_cards.len())
        };
        let tag_col = if lethal_preview {
            rgb(122, 248, 162)
        } else if sel_cards.is_empty() {
            th.muted
        } else {
            th.gold
        };
        canvas.put_text_centered(fx + 2, fw - 4, formula_r + 1, &tag_str, tag_col, None, true);

        if big_formula {
            // Two glowing Balatro Chips (Sapphire) & Mult (Crimson) badges cleanly below the BigFont formula!
            if fw >= 78 {
                let badge_r = (formula_r + formula_h).min(canvas.h.saturating_sub(2));
                let chip_pill = format!("ФИШКИ: {}", fmt_num(formula.chips));
                let mult_pill = format!("МУЛЬТ: ×{}", fmt_num(formula.mult));
                canvas.put_pill(fx + 3, badge_r, &chip_pill, rgb(244, 250, 255), rgb(34, 104, 188), true);
                let mx = (fx + fw).saturating_sub(mult_pill.chars().count() + 5);
                canvas.put_pill(mx, badge_r, &mult_pill, rgb(255, 242, 244), rgb(186, 44, 74), true);
                if self.perm_chips > 0 || self.perm_mult > 0 {
                    let aura = format!("Таро-бонус: +{}Ф / +{}М", self.perm_chips, self.perm_mult);
                    canvas.put_text_centered(fx + 2, fw - 4, badge_r, &aura, rgb(228, 188, 252), None, false);
                }
            }
            let sx = if canvas.w >= 190 && eq_str.chars().count() <= 16 { 2 } else { 1 };
            let eq_py = ((formula_r + 2) * 2 + 1) as i32;
            let top_grad = if lethal_preview {
                rgb(255, 246, 178)
            } else if sel_cards.is_empty() {
                th.accent2
            } else {
                th.gold
            };
            let bot_grad = if lethal_preview {
                rgb(246, 148, 66)
            } else if sel_cards.is_empty() {
                th.muted
            } else {
                rgb(236, 98, 122)
            };
            draw_big_centered(canvas, (canvas.w / 2) as i32, eq_py, &eq_str, sx, sy_big, top_grad, bot_grad, true);
        } else {
            let line = format!(
                "ФИШКИ {}  ×  МУЛЬТ {}  =  {} ОЧКОВ",
                fmt_num(formula.chips),
                fmt_num(formula.mult),
                fmt_num(formula.total)
            );
            canvas.put_text_centered(
                fx + 2,
                fw - 4,
                formula_r + 2,
                &line,
                if sel_cards.is_empty() { th.accent2 } else { th.gold },
                None,
                true,
            );
        }

        // --- 7 GIANT HAND CARDS WITH SMOOTH UPWARD LIFT ---
        let hand_top = formula_r + formula_h + if big_formula { 2 } else { 1 };
        let hand_avail_h = bot_y.saturating_sub(hand_top + 2).max(5);
        let avail_w = canvas.w.saturating_sub(10);
        let (cw, ch) = pick_card_size(avail_w, hand_avail_h, self.hand.len().max(7));
        let gap = if cw >= 15 { 3 } else if cw >= 11 { 2 } else { 1 };
        let (start_x, step_x) = card_row_layout(5, avail_w, cw, gap, self.hand.len());
        let base_r = bot_y.saturating_sub(ch + 1).max(hand_top);
        let max_lift = if ch >= 11 { 3.0 } else if ch >= 7 { 2.0 } else { 1.0 };
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = formula_r;

        // Subtle warm glow under player's hand
        let span = card_row_span(self.hand.len(), cw, step_x);
        draw_hand_glow(
            canvas,
            start_x,
            base_r,
            span,
            ch,
            if lethal_preview { th.gold } else { rgb(212, 92, 124) },
            if lethal_preview { 0.22 } else { 0.12 },
        );

        let clubs_debuff = self.clubs_debuffed();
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
            if is_sel {
                canvas.radial_glow_hd(((cx * 2) + cw) as i32, ((cr * 2) + ch) as i32, cw as i32 + 4, ch as i32 + 2, th.gold, 0.22);
            }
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
                let debuffed = clubs_debuff && ac.card.suit == Suit::Clubs;
                let tag = if debuffed && cw >= 9 {
                    format!("[{}] ♣0", i + 1)
                } else {
                    format!("[{}]", i + 1)
                };
                let col = if debuffed {
                    th.bad
                } else if is_sel {
                    th.gold
                } else if is_cur {
                    th.accent2
                } else {
                    th.muted
                };
                canvas.put_text_centered(cx, cw, num_r, &tag, col, None, is_sel || is_cur || debuffed);
            }
        }

        if !self.last_play_msg.is_empty() && base_r > formula_r + formula_h + 3 {
            canvas.put_text_centered(4, avail_w, formula_r + formula_h + 1, &self.last_play_msg, th.good, None, false);
        }

        // --- INTERACTIVE 3-JOKER + TAROT/PLANET RUSSIAN SHOP OVERLAY ---
        if self.phase == Phase::Shop {
            let mw = canvas.w.saturating_sub(8).min(146).max(48).min(canvas.w.saturating_sub(2));
            let mh = canvas.h.saturating_sub(8).min(30).max(15).min(canvas.h.saturating_sub(4));
            let mx = canvas.w.saturating_sub(mw) / 2;
            let my = (canvas.h.saturating_sub(mh + 4) / 2).max(2);
            let sbg = lerp_rgb(th.bg, th.panel, 0.96);
            let title = format!(
                "МАГАЗИН ДЖОКЕРОВ И ТАРО · БАЛАНС: ${} · СЛОТЫ: {}/5",
                self.money,
                self.jokers.len()
            );

            canvas.fill_rect_alpha_hd((mx * 2 + 4) as i32, (my * 2 + 3) as i32, (mw * 2) as i32, (mh * 2) as i32, rgb(4, 5, 9), 0.76);
            canvas.draw_panel(mx, my, mw, mh, sbg, th.gold, Some((title.as_str(), th.gold)), true);

            let tarot_h = if mh >= 20 { 6usize } else { 4 };
            let card_gap = 2usize;
            let card_w = (mw.saturating_sub(8 + card_gap * 2)) / 3;
            let card_h = mh.saturating_sub(tarot_h + 4).max(7);
            let cy0 = my + 2;

            // Top row: 3 Gilded Joker cards with native `draw_hd_icon`!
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
                        let hcx = ((cx0 * 2) + card_w) as i32;
                        let hcy = ((cy0 + card_h / 2) * 2) as i32 - 1;
                        let r_y = ((card_h as f32 * 0.44).min(card_w as f32 * 0.22)).clamp(3.4, 7.6);
                        canvas.radial_glow_hd(hcx, hcy, (r_y * 2.8) as i32, (r_y * 1.5) as i32, jk.accent(), if sel { 0.36 } else { 0.20 });
                        draw_hd_icon(canvas, hcx, hcy, r_y, jk.icon_key(), self.t);
                    }
                    let price_col = if self.money >= jk.price() { th.good } else { th.bad };
                    let info_r = (cy0 + card_h).saturating_sub(3);
                    canvas.put_text_centered(
                        cx0 + 1,
                        card_w - 2,
                        info_r,
                        &format!("ЦЕНА: ${} · {}", jk.price(), jk.short_effect()),
                        price_col,
                        Some(cbg),
                        true,
                    );
                    canvas.put_text_centered(cx0 + 1, card_w - 2, info_r + 1, jk.desc_ru(), th.text, Some(cbg), false);
                } else {
                    canvas.draw_panel(cx0, cy0, card_w, card_h, th.bg, th.border, None, false);
                    canvas.put_text_centered(cx0 + 1, card_w - 2, cy0 + card_h / 2, "КУПЛЕНО ✓", th.good, Some(th.bg), true);
                }
            }

            // Bottom row: Interactive Tarot / Planet Arcana slot `[4]`!
            let ty0 = cy0 + card_h + 1;
            let tw = mw.saturating_sub(8);
            let tx0 = mx + 4;
            let t_sel = self.shop_cursor == 3;
            if let Some(tarot) = self.shop_tarot {
                let tbg = if t_sel { lerp_rgb(th.panel, tarot.accent(), 0.24) } else { lerp_rgb(th.bg2, tarot.accent(), 0.08) };
                let tbdr = if t_sel { th.gold } else { tarot.accent() };
                if t_sel {
                    canvas.draw_focus_panel(tx0, ty0, tw, tarot_h, tbg, tbdr);
                } else {
                    canvas.draw_panel(tx0, ty0, tw, tarot_h, tbg, tbdr, None, false);
                }
                let icon_cx = (tx0 * 2 + 12) as i32;
                let icon_cy = ((ty0 + tarot_h / 2) * 2) as i32;
                let r_y = if tarot_h >= 6 { 4.2 } else { 3.0 };
                canvas.radial_glow_hd(icon_cx, icon_cy, 12, 6, tarot.accent(), if t_sel { 0.40 } else { 0.24 });
                draw_hd_icon(canvas, icon_cx, icon_cy, r_y, tarot.icon_key(), self.t);

                let text_x = tx0 + 12;
                let text_w = tw.saturating_sub(14);
                let head = format!("[4] {}  ·  ЦЕНА: ${}", tarot.name_ru(), tarot.price());
                let p_col = if self.money >= tarot.price() {
                    if t_sel { th.gold } else { tarot.accent() }
                } else {
                    th.bad
                };
                canvas.put_text_clipped(text_x, ty0 + 1, text_w, &head, p_col, Some(tbg), true);
                canvas.put_text_clipped(text_x, ty0 + 2, text_w, tarot.desc_ru(), th.text, Some(tbg), false);
                if tarot_h >= 6 {
                    canvas.put_text_clipped(
                        text_x,
                        ty0 + 4,
                        text_w,
                        "Мгновенный перманентный бафф — не занимает слот Джокера!",
                        th.muted,
                        Some(tbg),
                        false,
                    );
                }
            } else {
                canvas.draw_panel(tx0, ty0, tw, tarot_h, th.bg, th.border, None, false);
                canvas.put_text_centered(tx0 + 1, tw - 2, ty0 + tarot_h / 2, "АРКАН ТАРО АКТИВИРОВАН ✓", th.good, Some(th.bg), true);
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
                    ActionBtn::primary("Space / 1-4", "КУПИТЬ", th.gold),
                    ActionBtn::normal("↓ / Enter", "К БЛАЙНДУ", th.good),
                ];
                if self.money >= 2 {
                    btns.push(ActionBtn::normal("X", "ОБНОВИТЬ ($2)", th.accent2));
                }
                if self.jokers.len() > 1 {
                    btns.push(ActionBtn::normal("E", "ПРОДАТЬ ПОСЛ.", th.warn));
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
                    "Совет: покупай Джокеров на ×Мульт и Таро-арканы между Блайндами!",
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
                    "Собирай покерные комбинации и разгоняй плазму Фишки × Мульт Джокерами и Таро!",
                    &[
                        ("ФИШКИ × МУЛЬТ", th.gold, "Точный живой расчёт и плазма-индикатор пробития Блайнда"),
                        ("МАГАЗИН ТАРО", th.accent, "После каждого Блайнда покупай Джокеров и перманентные Таро!"),
                    ],
                    &[
                        ("← / →", "Курсор по 7 картам / слотам Магазина"),
                        ("↑ / 1-7", "Поднять / выбрать карту (до 5 шт.)"),
                        ("Space", "Сыграть комбинацию / Купить в Магазине"),
                        ("↓ / X", "Сбросить карты / Обновить Магазин ($2)"),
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
                    "Отмечай до 5 карт ([↑] или [1-7]) — они поднимутся вверх, а в центре загорится точный счёт.",
                    "Не нравится рука? Выбери лишние карты и нажми [↓ / X] (3 сброса).",
                    "После победы над Блайндом открывается Магазин: 3 Джокера [1-3] и Таро-Аркан [4]!",
                    "В Магазине: [X] обновить ($2), [E] продать последний Джокер, [Enter] к следующему Блайнду.",
                    "Каждый 3-й Блайнд — Босс с особым условием! Нажми [R] для нового забега.",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        // Atmospheric gothic-occult Table3D
        setup_card_table(
            scene,
            th,
            rgb(52, 14, 24),
            rgb(118, 66, 48),
            rgb(248, 152, 92),
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );

        // Shadowy horned/robed Dealer silhouette behind twin flickering amber candles!
        let dealer_pos = Vec3::new(0.0, 0.25, -4.4);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(0.0, 0.0, -4.3),
            radius: 1.15,
            height: 2.3,
        });
        let mut devil_mesh = mesh_humanoid(self.t * 0.18, rgb(34, 20, 36), rgb(176, 48, 72));
        // Twin curved occult horns + glowing crimson eyes (pure printable ASCII!)
        for side in [-1.0f32, 1.0] {
            for seg in 0..5 {
                let s = seg as f32 / 4.0;
                devil_mesh.push(MeshPoint {
                    pos: Vec3::new(side * (0.14 + s * 0.26), 1.66 + s * 0.34, -s * 0.06),
                    normal: Vec3::new(side * 0.5, 0.85, 0.1).normalize(),
                    color: lerp_rgb(rgb(186, 56, 76), rgb(248, 198, 108), s),
                    ramp: MaterialRamp::Metal,
                    emissive: 0.35 + s * 0.3,
                    scale_mul: 0.78,
                    glyph_override: Some(if seg == 4 { b'^' } else if side < 0.0 { b'\\' } else { b'/' }),
                });
            }
            devil_mesh.push(MeshPoint {
                pos: Vec3::new(side * 0.09, 1.50, 0.22),
                normal: Vec3::new(0.0, 0.0, 1.0),
                color: rgb(255, 84, 96),
                ramp: MaterialRamp::Emissive,
                emissive: 1.0,
                scale_mul: 0.90,
                glyph_override: Some(b'*'),
            });
        }
        scene.emit_mesh(&devil_mesh, dealer_pos, 0.0, 1.25, 0.90, None);
        scene.emit_world_glow(Vec3::new(0.0, 1.9, -4.2), 2.3, rgb(228, 56, 86), 0.18);

        // Twin flickering amber ritual candles flanking the horned dealer
        emit_candle(scene, Vec3::new(-2.7, 0.12, -3.5), self.t, 0.4, rgb(255, 174, 72));
        emit_candle(scene, Vec3::new(2.7, 0.12, -3.5), self.t, 2.7, rgb(255, 164, 68));

        // 3D Soul-chip stacks & cursed deck shoe
        emit_card_shoe(
            scene,
            Vec3::new(5.2, 0.0, -2.4),
            -0.36,
            rgb(62, 24, 38),
            rgb(246, 174, 88),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(-4.9, 0.0, 2.4),
            (self.money * 30).max(40),
            rgb(242, 198, 92),
            rgb(228, 72, 102),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(4.9, 0.0, 2.4),
            self.blind_score.max(60),
            rgb(192, 92, 224),
            rgb(244, 146, 84),
        );
        emit_ambient_motes(scene, self.t, 20, 5.5, 3.5, rgb(252, 166, 86));
        self.particles3d.render(scene);

        // Top HUD bar
        CardHud::top_bar(
            scene,
            th,
            format!(
                "{}{}",
                tr(lang, "♦ СТАВКА ДЬЯВОЛА", "♦ DEVIL'S ANTE"),
                if self.hand_level > 1 {
                    format!(" · {}{}", tr(lang, "УР.", "LV."), self.hand_level)
                } else {
                    String::new()
                }
            ),
            format!(
                "{}: {}  ·  {}: {}  ·  {}: {}  ·  ${}",
                tr(lang, "АНТЕ", "ANTE"),
                self.ante,
                tr(lang, "РУК", "HANDS"),
                self.hands_left,
                tr(lang, "СБРОС", "DISC"),
                self.discards_left,
                self.money
            ),
            format!("{}: {}", tr(lang, "РЕКОРД", "BEST"), fmt_num(self.best_score)),
        );

        // Live hand formula evaluation
        let sel_cards = self.selected_cards();
        let preview_cards = if sel_cards.is_empty() {
            self.hand.get(self.cursor).map(|c| vec![c.card]).unwrap_or_default()
        } else {
            sel_cards.clone()
        };
        let formula = self.evaluate_cards(&preview_cards);
        let lethal_preview = !sel_cards.is_empty() && (self.blind_score + formula.total >= self.blind_target);
        let is_boss = self.blind_idx == 2;

        // Blind progress bar + boss modifier badge
        let frac = (self.blind_score as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.0);
        let p_frac = if !sel_cards.is_empty() {
            ((self.blind_score + formula.total) as f32 / self.blind_target.max(1) as f32).clamp(0.0, 1.0)
        } else {
            frac
        };
        let bar_x = 0.12f32;
        let bar_w = 0.76f32;
        let boss_col = if is_boss { rgb(242, 78, 102) } else { th.gold };
        scene.hud_box(HudBox {
            x: bar_x,
            y: 0.092,
            w: bar_w,
            h: 0.022,
            bg: rgb(24, 14, 22),
            border: Some(boss_col),
            alpha: 0.90,
            radius: 4.0,
        });
        if p_frac > frac {
            scene.hud_box(HudBox {
                x: bar_x + 0.002,
                y: 0.094,
                w: (bar_w - 0.004) * p_frac,
                h: 0.018,
                bg: rgb(248, 212, 98),
                border: None,
                alpha: 0.45,
                radius: 3.0,
            });
        }
        if frac > 0.005 {
            scene.hud_box(HudBox {
                x: bar_x + 0.002,
                y: 0.094,
                w: (bar_w - 0.004) * frac,
                h: 0.018,
                bg: boss_col,
                border: None,
                alpha: 0.92,
                radius: 3.0,
            });
        }
        let blind_txt = if let Some(m) = self.boss_modifier_lang(lang) {
            format!(
                "☠ {} · {} / {} · {}",
                self.blind_name_lang(lang),
                fmt_num(self.blind_score),
                fmt_num(self.blind_target),
                m
            )
        } else {
            format!(
                "{} · {} / {}",
                self.blind_name_lang(lang),
                fmt_num(self.blind_score),
                fmt_num(self.blind_target)
            )
        };
        emit_hud_pill(
            scene,
            0.5,
            0.136,
            0.76,
            0.036,
            blind_txt,
            if is_boss { rgb(255, 220, 214) } else { th.gold },
            lerp_rgb(th.panel, boss_col, if is_boss { 0.34 } else { 0.16 }),
            Some(boss_col),
            true,
        );

        // Active Joker Shelf (up to 5 slots)
        let jw = 0.172f32;
        let jgap = 0.012f32;
        let jx0 = 0.5 - (5.0 * jw + 4.0 * jgap) * 0.5;
        for slot in 0..5 {
            let sx = jx0 + slot as f32 * (jw + jgap);
            if let Some(&jk) = self.jokers.get(slot) {
                let active_now = !sel_cards.is_empty() && formula.triggered_jokers.contains(&slot);
                let flash = self.joker_flash.get(slot).copied().unwrap_or(0.0);
                let lit = active_now || flash > 0.0;
                scene.hud_box(HudBox {
                    x: sx,
                    y: 0.168,
                    w: jw,
                    h: 0.084,
                    bg: lerp_rgb(rgb(26, 16, 28), jk.accent(), if lit { 0.30 } else { 0.12 }),
                    border: Some(if lit { th.gold } else { jk.accent() }),
                    alpha: 0.92,
                    radius: 5.0,
                });
                scene.hud_text(HudText {
                    x: sx + jw * 0.5,
                    y: 0.194,
                    text: jk.name_lang(lang).into(),
                    color: if lit { th.gold } else { rgb(248, 240, 232) },
                    size: 11.5,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_text(HudText {
                    x: sx + jw * 0.5,
                    y: 0.228,
                    text: jk.short_effect_lang(lang).into(),
                    color: jk.accent(),
                    size: 11.0,
                    bold: lit,
                    align: HudAlign::Center,
                });
            } else {
                scene.hud_box(HudBox {
                    x: sx,
                    y: 0.168,
                    w: jw,
                    h: 0.084,
                    bg: rgb(20, 12, 18),
                    border: Some(rgb(72, 46, 56)),
                    alpha: 0.55,
                    radius: 5.0,
                });
                scene.hud_text(HudText {
                    x: sx + jw * 0.5,
                    y: 0.210,
                    text: tr(lang, "Джокер", "Joker").into(),
                    color: th.muted,
                    size: 10.5,
                    bold: false,
                    align: HudAlign::Center,
                });
            }
        }

        // Live Balatro Formula Panel (Chips × Mult = Total)
        let hand_name = match lang {
            Lang::Ru => formula.hand_ru.as_str(),
            Lang::En => formula.hand_en.as_str(),
        };
        let f_bdr = if lethal_preview {
            rgb(118, 246, 162)
        } else if !sel_cards.is_empty() {
            th.gold
        } else {
            rgb(118, 72, 86)
        };
        scene.hud_box(HudBox {
            x: 0.18,
            y: 0.278,
            w: 0.64,
            h: 0.145,
            bg: rgb(28, 14, 24),
            border: Some(f_bdr),
            alpha: 0.90,
            radius: 7.0,
        });
        scene.hud_text(HudText {
            x: 0.5,
            y: 0.312,
            text: if lethal_preview {
                format!("★ {} · {} ★", hand_name, tr(lang, "ПРОБИВАЕТ БЛАЙНД!", "BEATS BLIND!"))
            } else {
                hand_name.into()
            },
            color: if lethal_preview { rgb(118, 246, 162) } else { th.gold },
            size: 14.0,
            bold: true,
            align: HudAlign::Center,
        });
        // Sapphire Chips × Crimson Mult = Gold Total
        emit_hud_pill(
            scene,
            0.31,
            0.376,
            0.18,
            0.048,
            format!("{} {}", tr(lang, "ФИШКИ", "CHIPS"), fmt_num(formula.chips)),
            rgb(242, 250, 255),
            rgb(34, 102, 186),
            Some(rgb(104, 184, 252)),
            true,
        );
        scene.hud_text(HudText {
            x: 0.43,
            y: 0.376,
            text: "×".into(),
            color: th.gold,
            size: 18.0,
            bold: true,
            align: HudAlign::Center,
        });
        emit_hud_pill(
            scene,
            0.55,
            0.376,
            0.18,
            0.048,
            format!("{} ×{}", tr(lang, "МУЛЬТ", "MULT"), fmt_num(formula.mult)),
            rgb(255, 242, 244),
            rgb(184, 42, 74),
            Some(rgb(246, 114, 138)),
            true,
        );
        emit_hud_pill(
            scene,
            0.73,
            0.376,
            0.14,
            0.048,
            format!("= {}", fmt_num(formula.total)),
            th.bg,
            if lethal_preview { rgb(118, 246, 162) } else { th.gold },
            Some(rgb(255, 244, 196)),
            true,
        );

        // 7 Clickable Hand Cards (clicking toggles selection & lifts upward!)
        let n = self.hand.len().max(1);
        let cw = 0.106f32;
        let ch = 0.235f32;
        let gap = 0.016f32;
        let total_hw = n as f32 * cw + (n.saturating_sub(1)) as f32 * gap;
        let hx0 = 0.5 - total_hw * 0.5;
        let base_hy = 0.535f32;
        let clubs_debuff = self.clubs_debuffed();

        for (i, &ac) in self.hand.iter().enumerate() {
            let cx = hx0 + i as f32 * (cw + gap);
            let k = ease_out_cubic(ac.anim);
            let sx = 0.88 + (cx - 0.88) * k;
            let sy = 0.30 + (base_hy - 0.30) * k;
            let is_sel = self.selected.get(i).copied().unwrap_or(false);
            let rs = card_rank_suit(ac.card);
            let hit = if self.phase == Phase::Playing {
                Some(HitAction::Custom(100 + i as u32))
            } else {
                None
            };
            CardHud::playing_card(
                scene,
                sx,
                sy,
                cw,
                ch,
                &rs,
                ac.card.suit.is_red(),
                ac.face_down,
                is_sel,
                hit,
            );
            if is_sel {
                emit_hud_pill(
                    scene,
                    sx + cw * 0.5,
                    sy - 0.040,
                    cw * 0.85,
                    0.032,
                    tr(lang, "ВЫБРАНО", "PICKED"),
                    th.bg,
                    th.gold,
                    None,
                    true,
                );
            } else if self.phase == Phase::Playing && self.cursor == i {
                scene.hud_text(HudText {
                    x: sx + cw * 0.5,
                    y: sy - 0.022,
                    text: "▼".into(),
                    color: th.accent2,
                    size: 13.0,
                    bold: true,
                    align: HudAlign::Center,
                });
            }
            let debuffed = clubs_debuff && ac.card.suit == Suit::Clubs;
            scene.hud_text(HudText {
                x: sx + cw * 0.5,
                y: base_hy + ch + 0.022,
                text: if debuffed {
                    format!("[{}] ♣0", i + 1)
                } else {
                    format!("[{}]", i + 1)
                },
                color: if debuffed {
                    th.bad
                } else if is_sel {
                    th.gold
                } else {
                    th.muted
                },
                size: 11.5,
                bold: is_sel || debuffed,
                align: HudAlign::Center,
            });
        }

        // Phase::Shop — Interactive Ritual Joker & Tarot Shop Modal!
        if self.phase == Phase::Shop {
            scene.hud_box(HudBox {
                x: 0.07,
                y: 0.145,
                w: 0.86,
                h: 0.71,
                bg: lerp_rgb(th.bg, th.panel, 0.96),
                border: Some(th.gold),
                alpha: 0.96,
                radius: 8.0,
            });
            scene.hud_text(HudText {
                x: 0.5,
                y: 0.185,
                text: format!(
                    "{}  ·  ${}  ·  {}: {}/5",
                    tr(lang, "РИТУАЛЬНЫЙ МАГАЗИН ДЖОКЕРОВ И ТАРО", "OCCULT JOKER & TAROT SHOP"),
                    self.money,
                    tr(lang, "СЛОТЫ", "SLOTS"),
                    self.jokers.len()
                ),
                color: th.gold,
                size: 15.0,
                bold: true,
                align: HudAlign::Center,
            });

            for i in 0..3 {
                let sx = 0.10 + i as f32 * 0.275;
                let sw = 0.25;
                let sy = 0.225;
                let sh = 0.36;
                let sel = self.shop_cursor == i;
                if let Some(jk) = self.shop_items.get(i).copied().flatten() {
                    let can_buy = self.money >= jk.price();
                    scene.hud_box(HudBox {
                        x: sx,
                        y: sy,
                        w: sw,
                        h: sh,
                        bg: if sel { lerp_rgb(th.panel, jk.accent(), 0.24) } else { rgb(24, 16, 28) },
                        border: Some(if sel { th.gold } else { jk.accent() }),
                        alpha: 0.95,
                        radius: 6.0,
                    });
                    scene.hud_text(HudText {
                        x: sx + sw * 0.5,
                        y: sy + 0.045,
                        text: format!("[{}] {}", i + 1, jk.name_lang(lang)),
                        color: if sel { th.gold } else { jk.accent() },
                        size: 13.5,
                        bold: true,
                        align: HudAlign::Center,
                    });
                    scene.hud_text(HudText {
                        x: sx + sw * 0.5,
                        y: sy + 0.115,
                        text: jk.short_effect_lang(lang).into(),
                        color: th.gold,
                        size: 15.0,
                        bold: true,
                        align: HudAlign::Center,
                    });
                    scene.hud_text(HudText {
                        x: sx + sw * 0.5,
                        y: sy + 0.185,
                        text: jk.desc_lang(lang).into(),
                        color: th.text,
                        size: 10.5,
                        bold: false,
                        align: HudAlign::Center,
                    });
                    scene.hud_button(
                        sx + 0.03,
                        sy + sh - 0.075,
                        sw - 0.06,
                        0.056,
                        format!("{} ${}", tr(lang, "КУПИТЬ", "BUY"), jk.price()),
                        HitAction::Custom(200 + i as u32),
                        if can_buy { th.gold } else { th.bad },
                        sel && can_buy,
                    );
                } else {
                    scene.hud_box(HudBox {
                        x: sx,
                        y: sy,
                        w: sw,
                        h: sh,
                        bg: rgb(16, 12, 18),
                        border: Some(th.border),
                        alpha: 0.75,
                        radius: 6.0,
                    });
                    scene.hud_text(HudText {
                        x: sx + sw * 0.5,
                        y: sy + sh * 0.5,
                        text: tr(lang, "КУПЛЕНО ✓", "SOLD ✓").into(),
                        color: th.good,
                        size: 13.0,
                        bold: true,
                        align: HudAlign::Center,
                    });
                }
            }

            // Tarot / Planet Ritual slot [4]
            let ty = 0.615f32;
            let th_box = 0.195f32;
            let t_sel = self.shop_cursor == 3;
            if let Some(tarot) = self.shop_tarot {
                let can_buy = self.money >= tarot.price();
                scene.hud_box(HudBox {
                    x: 0.10,
                    y: ty,
                    w: 0.80,
                    h: th_box,
                    bg: lerp_rgb(rgb(26, 16, 30), tarot.accent(), if t_sel { 0.24 } else { 0.10 }),
                    border: Some(if t_sel { th.gold } else { tarot.accent() }),
                    alpha: 0.95,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: 0.13,
                    y: ty + 0.055,
                    text: format!("[4] {}  ·  ${}", tarot.name_lang(lang), tarot.price()),
                    color: if t_sel { th.gold } else { tarot.accent() },
                    size: 14.0,
                    bold: true,
                    align: HudAlign::Left,
                });
                scene.hud_text(HudText {
                    x: 0.13,
                    y: ty + 0.125,
                    text: tarot.desc_lang(lang).into(),
                    color: th.text,
                    size: 12.0,
                    bold: false,
                    align: HudAlign::Left,
                });
                scene.hud_button(
                    0.70,
                    ty + 0.055,
                    0.175,
                    0.080,
                    format!("{} ${}", tr(lang, "РИТУАЛ", "RITUAL"), tarot.price()),
                    HitAction::Custom(203),
                    if can_buy { tarot.accent() } else { th.bad },
                    t_sel && can_buy,
                );
            } else {
                scene.hud_box(HudBox {
                    x: 0.10,
                    y: ty,
                    w: 0.80,
                    h: th_box,
                    bg: rgb(16, 12, 18),
                    border: Some(th.border),
                    alpha: 0.75,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: 0.5,
                    y: ty + th_box * 0.5,
                    text: tr(lang, "АРКАН ТАРО АКТИВИРОВАН ✓", "ARCANA ACTIVATED ✓").into(),
                    color: th.good,
                    size: 13.0,
                    bold: true,
                    align: HudAlign::Center,
                });
            }
        }

        // Bottom clickable controls & overlays
        match self.phase {
            Phase::Playing => {
                let n_sel = sel_cards.len();
                let play_lbl = if n_sel > 0 {
                    format!("{} ({}) [Space]", tr(lang, "СЫГРАТЬ", "PLAY"), n_sel)
                } else {
                    tr(lang, "СЫГРАТЬ РУКУ [Space]", "PLAY HAND [Space]").to_string()
                };
                let mut btns = vec![(play_lbl, HitAction::Custom(1), th.good, true)];
                if self.discards_left > 0 {
                    btns.push((
                        format!("{} ({}) [↓]", tr(lang, "СБРОС", "DISCARD"), self.discards_left),
                        HitAction::Custom(2),
                        th.warn,
                        false,
                    ));
                }
                if n_sel > 0 {
                    btns.push((
                        tr(lang, "СНЯТЬ ВЫБОР", "CLEAR").to_string(),
                        HitAction::Custom(3),
                        th.muted,
                        false,
                    ));
                }
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Shop => {
                let mut btns = vec![(
                    tr(lang, "К БЛАЙНДУ [Enter]", "NEXT BLIND [Enter]").to_string(),
                    HitAction::Key(Key::Enter),
                    th.good,
                    true,
                )];
                if self.money >= 2 {
                    btns.push((
                        tr(lang, "ОБНОВИТЬ $2 [X]", "REROLL $2 [X]").to_string(),
                        HitAction::Key(Key::Alt),
                        th.accent2,
                        false,
                    ));
                }
                if self.jokers.len() > 1 {
                    btns.push((
                        tr(lang, "ПРОДАТЬ ДЖОКЕРА [E]", "SELL JOKER [E]").to_string(),
                        HitAction::Key(Key::Action),
                        th.warn,
                        false,
                    ));
                }
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::GameOver => {
                emit_hud_banner(
                    scene,
                    th,
                    0.46,
                    tr(lang, "✕ БЛАЙНД НЕ ПРОБИТ!", "✕ BLIND FAILED!"),
                    format!(
                        "{}: {}  ·  {}: {}",
                        tr(lang, "СЧЁТ", "SCORE"),
                        fmt_num(self.total_score),
                        tr(lang, "РЕКОРД", "BEST"),
                        fmt_num(self.best_score)
                    ),
                    th.bad,
                );
                emit_button_row(
                    scene,
                    0.895,
                    0.074,
                    &[(
                        tr(lang, "НОВЫЙ ЗАБЕГ [Space]", "NEW RUN [Space]").to_string(),
                        HitAction::Key(Key::Space),
                        th.good,
                        true,
                    )],
                );
            }
            Phase::Start => {
                emit_start_modal(
                    scene,
                    th,
                    lang,
                    tr(lang, "♦ СТАВКА ДЬЯВОЛА", "♦ DEVIL'S ANTE"),
                    tr(
                        lang,
                        "Собирай покерные руки и разгоняй Фишки × Мульт Джокерами и Таро!",
                        "Play enhanced poker hands and stack Chips × Mult with cursed Jokers & Tarot!",
                    ),
                    &[
                        ("1-7 / Click", tr(lang, "Выбрать до 5 карт", "Toggle up to 5 cards")),
                        ("Space / Click", tr(lang, "Сыграть руку / Купить", "Play hand / Buy")),
                        ("↓ / X", tr(lang, "Сбросить карты / Обновить", "Discard / Reroll")),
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
                tr(lang, "ПРАВИЛА: DEVIL'S ANTE", "RULES: DEVIL'S ANTE"),
                &[
                    tr(lang, "Побей цель Блайнда за 4 руки, отмечая до 5 карт кликом или 1–7.", "Beat each Blind target in 4 hands by selecting up to 5 cards."),
                    tr(lang, "Джокеры усиливают Фишки и Мульт слева направо.", "Jokers trigger left-to-right to multiply Chips × Mult."),
                    tr(lang, "После победы открывается Магазин Джокеров и ритуалов Таро!", "Beat a Blind to shop for Jokers and permanent Tarot rituals!"),
                    tr(lang, "Каждый 3-й Блайнд — Босс с особым проклятием!", "Every 3rd Blind is a Boss with an occult debuff!"),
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
