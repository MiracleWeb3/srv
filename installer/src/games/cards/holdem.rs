//! Texas Hold'em — Heads-Up No-Limit Poker vs Adaptive AI Shark with giant community cards,
//! live Russian hand-rank badge, 3D pot chip stack, and clear Russian betting buttons.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, draw_anim_card, draw_card_slot, draw_felt_backdrop,
    draw_hand_glow, draw_result_banner, draw_shoe, draw_table_arc_hd, eval_best_of, felt_colors,
    play_bottom_row, AnimCard, EvalHand, FeltStyle, PokerCat,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Street {
    PreFlop,
    Flop,
    Turn,
    River,
    Showdown,
}

impl Street {
    fn label_ru(self) -> &'static str {
        match self {
            Street::PreFlop => "ПРЕФЛОП",
            Street::Flop => "ФЛОП",
            Street::Turn => "ТЁРН",
            Street::River => "РИВЕР",
            Street::Showdown => "ВСКРЫТИЕ",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    PlayerTurn,
    AiTurn,
    Runout,
    RoundEnd,
}

pub struct HoldemGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    deck: Vec<Card>,
    hero: Vec<AnimCard>,
    ai: Vec<AnimCard>,
    board: Vec<AnimCard>,
    street: Street,
    phase: Phase,
    hero_stack: i64,
    ai_stack: i64,
    best_stack: i64,
    pot: i64,
    hero_street_bet: i64,
    ai_street_bet: i64,
    raises_this_street: u8,
    hero_acted: bool,
    ai_acted: bool,
    hero_is_dealer: bool,
    raise_preset: usize, // 0=min (+50), 1=half-pot, 2=all-in
    ai_status: String,
    banner_title: String,
    banner_sub: String,
    banner_col: Rgb,
    timer: f32,
    t: f32,
    hands_won: i32,
    ever_played: bool,
    show_help: bool,
    particles: ParticlePool,
    popups: PopupManager,
}

impl HoldemGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("velvet")];
        let mut rng = Rng::from_time();
        let deck = standard_deck(1, &mut rng);
        Self {
            w,
            h,
            theme: th,
            rng,
            deck,
            hero: vec![
                AnimCard::settled(Card { rank: 14, suit: Suit::Spades }, false),
                AnimCard::settled(Card { rank: 13, suit: Suit::Spades }, false),
            ],
            ai: vec![
                AnimCard::settled(Card { rank: 12, suit: Suit::Hearts }, true),
                AnimCard::settled(Card { rank: 12, suit: Suit::Diamonds }, true),
            ],
            board: vec![
                AnimCard::settled(Card { rank: 12, suit: Suit::Spades }, false),
                AnimCard::settled(Card { rank: 11, suit: Suit::Spades }, false),
                AnimCard::settled(Card { rank: 10, suit: Suit::Spades }, false),
            ],
            street: Street::Flop,
            phase: Phase::Start,
            hero_stack: 1500,
            ai_stack: 1500,
            best_stack: 1500,
            pot: 200,
            hero_street_bet: 0,
            ai_street_bet: 0,
            raises_this_street: 0,
            hero_acted: false,
            ai_acted: false,
            hero_is_dealer: true,
            raise_preset: 0,
            ai_status: "Ожидание раздачи".into(),
            banner_title: String::new(),
            banner_sub: String::new(),
            banner_col: th.gold,
            timer: 0.0,
            t: 0.0,
            hands_won: 0,
            ever_played: false,
            show_help: false,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        }
    }

    fn pull(&mut self) -> Card {
        self.deck.pop().unwrap_or(Card { rank: 7, suit: Suit::Clubs })
    }

    fn to_call_hero(&self) -> i64 {
        (self.ai_street_bet - self.hero_street_bet).max(0).min(self.hero_stack)
    }

    fn desired_raise_add(&self) -> i64 {
        let to_call = self.to_call_hero();
        let rem = (self.hero_stack - to_call).max(0);
        if rem <= 0 {
            return 0;
        }
        let target = match self.raise_preset {
            0 => 50,
            1 => (self.pot / 2).max(100),
            _ => rem,
        };
        target.min(rem).min(self.ai_stack + (self.ai_street_bet - self.hero_street_bet).max(0))
    }

    fn raise_preset_name(&self) -> &'static str {
        match self.raise_preset {
            0 => "Мин",
            1 => "Пол-банка",
            _ => "Ва-банк",
        }
    }

    fn start_hand(&mut self, sfx: &mut Sfx) {
        if self.hero_stack < 50 {
            self.hero_stack = 1500;
            self.ai_stack = 1500;
        }
        if self.ai_stack < 50 {
            self.ai_stack = 1500;
            self.popups.push(
                self.w as f32 * 0.5,
                4.0,
                "Новый соперник сел за стол!",
                self.theme.bg,
                self.theme.gold,
            );
        }
        self.ever_played = true;
        self.deck = standard_deck(1, &mut self.rng);
        self.hero_is_dealer = !self.hero_is_dealer;
        self.banner_title.clear();
        self.banner_sub.clear();
        self.board.clear();
        self.pot = 0;
        self.hero_street_bet = 0;
        self.ai_street_bet = 0;
        self.raises_this_street = 0;
        self.hero_acted = false;
        self.ai_acted = false;
        self.street = Street::PreFlop;

        // Post blinds (SB=25, BB=50)
        let (h_blind, a_blind) = if self.hero_is_dealer { (25, 50) } else { (50, 25) };
        let hb = h_blind.min(self.hero_stack);
        let ab = a_blind.min(self.ai_stack);
        self.hero_stack -= hb;
        self.ai_stack -= ab;
        self.hero_street_bet = hb;
        self.ai_street_bet = ab;
        self.pot = hb + ab;

        let h1 = self.pull();
        let a1 = self.pull();
        let h2 = self.pull();
        let a2 = self.pull();
        self.hero = vec![AnimCard::new(h1, false), AnimCard::new(h2, false)];
        self.ai = vec![AnimCard::new(a1, true), AnimCard::new(a2, true)];
        sfx.play(SfxKind::Card);

        if self.hero_stack == 0 || self.ai_stack == 0 {
            self.phase = Phase::Runout;
            self.timer = 0.45;
            self.ai_status = "ВА-БАНК!".into();
        } else if self.hero_is_dealer {
            self.phase = Phase::PlayerTurn;
            self.ai_status = "ББ 50 ₽".into();
        } else {
            self.phase = Phase::AiTurn;
            self.timer = 0.42;
            self.ai_status = "ДУМАЕТ...".into();
        }
    }

    fn hero_check_or_call(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        let call = self.to_call_hero();
        if call > 0 {
            self.hero_stack -= call;
            self.hero_street_bet += call;
            self.pot += call;
            sfx.play(SfxKind::Chip);
        } else {
            sfx.play(SfxKind::Select);
        }
        self.hero_acted = true;
        self.after_action(false, sfx);
    }

    fn hero_raise(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        let call = self.to_call_hero();
        let add = self.desired_raise_add();
        if add <= 0 || self.raises_this_street >= 2 || self.ai_stack == 0 {
            self.hero_check_or_call(sfx);
            return;
        }
        let total = (call + add).min(self.hero_stack);
        self.hero_stack -= total;
        self.hero_street_bet += total;
        self.pot += total;
        self.raises_this_street += 1;
        self.hero_acted = true;
        self.ai_acted = false;
        sfx.play(SfxKind::Chip);
        self.popups.push(
            self.w as f32 * 0.5,
            (self.h as f32 * 0.62).max(6.0),
            format!("РЕЙЗ +{} ₽", fmt_num(add)),
            self.theme.bg,
            self.theme.gold,
        );
        self.after_action(false, sfx);
    }

    fn hero_fold(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        self.ai_stack += self.pot;
        self.banner_title = "✕ ТЫ СБРОСИЛ КАРТЫ (ФОЛД)".into();
        self.banner_sub = format!("Соперник забирает банк {} ₽", fmt_num(self.pot));
        self.banner_col = self.theme.bad;
        self.ai_status = "Забрал банк без вскрытия".into();
        self.phase = Phase::RoundEnd;
        sfx.play(SfxKind::Hit);
    }

    fn ai_strength(&self) -> f32 {
        if self.board.is_empty() {
            let r0 = self.ai[0].card.rank as f32;
            let r1 = self.ai[1].card.rank as f32;
            let pair = if self.ai[0].card.rank == self.ai[1].card.rank { 0.36 } else { 0.0 };
            let suited = if self.ai[0].card.suit == self.ai[1].card.suit { 0.08 } else { 0.0 };
            let hi = r0.max(r1) / 14.0 * 0.32 + r0.min(r1) / 14.0 * 0.22;
            (hi + pair + suited).clamp(0.15, 0.98)
        } else {
            let mut all: Vec<Card> = self.ai.iter().map(|c| c.card).collect();
            all.extend(self.board.iter().map(|c| c.card));
            let ev = eval_best_of(&all);
            match ev.cat {
                PokerCat::HighCard => 0.22 + (ev.key.1[0] as f32 / 14.0) * 0.16,
                PokerCat::OnePair => 0.46 + (ev.key.1[0] as f32 / 14.0) * 0.20,
                PokerCat::TwoPair => 0.72,
                PokerCat::ThreeOfKind => 0.82,
                PokerCat::Straight => 0.88,
                PokerCat::Flush => 0.92,
                _ => 0.97,
            }
        }
    }

    fn execute_ai_turn(&mut self, sfx: &mut Sfx) {
        let to_call = (self.hero_street_bet - self.ai_street_bet).max(0).min(self.ai_stack);
        let str_val = self.ai_strength();
        let roll = self.rng.f32();

        // Fold only if facing a sizable bet with a weak hand
        if to_call > 0 {
            let pot_odds = to_call as f32 / (self.pot + to_call).max(1) as f32;
            if str_val + 0.14 * roll < pot_odds + 0.18 && to_call >= 75 {
                self.hero_stack += self.pot;
                self.best_stack = self.best_stack.max(self.hero_stack);
                self.hands_won += 1;
                self.ai_status = "ПАС".into();
                self.banner_title = format!("✓ СОПЕРНИК СБРОСИЛ! +{} ₽", fmt_num(self.pot));
                self.banner_sub = "Ты забрал банк уверенным давлением!".into();
                self.banner_col = self.theme.good;
                self.phase = Phase::RoundEnd;
                sfx.play(SfxKind::Win);
                return;
            }
        }

        // Raise if strong or occasional controlled bluff
        let want_raise = self.raises_this_street < 2
            && self.hero_stack > 0
            && self.ai_stack > to_call + 50
            && (str_val > 0.68 || (str_val > 0.48 && roll < 0.25) || roll < 0.08);

        if want_raise {
            let add = if str_val > 0.85 { 150 } else { 75 }
                .min(self.ai_stack - to_call)
                .min(self.hero_stack);
            let total = to_call + add;
            self.ai_stack -= total;
            self.ai_street_bet += total;
            self.pot += total;
            self.raises_this_street += 1;
            self.ai_acted = true;
            self.hero_acted = false;
            self.ai_status = format!("РЕЙЗ +{} ₽", fmt_num(add));
            sfx.play(SfxKind::Chip);
        } else if to_call > 0 {
            self.ai_stack -= to_call;
            self.ai_street_bet += to_call;
            self.pot += to_call;
            self.ai_acted = true;
            self.ai_status = format!("КОЛЛ {} ₽", fmt_num(to_call));
            sfx.play(SfxKind::Chip);
        } else {
            self.ai_acted = true;
            self.ai_status = "ЧЕК".into();
            sfx.play(SfxKind::Select);
        }

        self.after_action(true, sfx);
    }

    fn after_action(&mut self, ai_just_acted: bool, sfx: &mut Sfx) {
        let matched = self.hero_street_bet == self.ai_street_bet;
        let all_in = self.hero_stack == 0 || self.ai_stack == 0;

        if matched && self.hero_acted && self.ai_acted {
            if all_in && self.street != Street::River {
                self.phase = Phase::Runout;
                self.timer = 0.42;
            } else {
                self.advance_street(sfx);
            }
            return;
        }
        if all_in && ((ai_just_acted && self.ai_street_bet >= self.hero_street_bet)
            || (!ai_just_acted && self.hero_street_bet >= self.ai_street_bet))
        {
            if self.street != Street::River {
                self.phase = Phase::Runout;
                self.timer = 0.42;
            } else {
                self.do_showdown(sfx);
            }
            return;
        }

        if ai_just_acted {
            self.phase = Phase::PlayerTurn;
        } else {
            self.phase = Phase::AiTurn;
            self.timer = 0.44;
        }
    }

    fn advance_street(&mut self, sfx: &mut Sfx) {
        self.hero_street_bet = 0;
        self.ai_street_bet = 0;
        self.raises_this_street = 0;
        self.hero_acted = false;
        self.ai_acted = false;

        match self.street {
            Street::PreFlop => {
                for _ in 0..3 {
                    let c = self.pull();
                    self.board.push(AnimCard::new(c, false));
                }
                self.street = Street::Flop;
                sfx.play(SfxKind::Card);
            }
            Street::Flop => {
                let c = self.pull();
                self.board.push(AnimCard::new(c, false));
                self.street = Street::Turn;
                sfx.play(SfxKind::Card);
            }
            Street::Turn => {
                let c = self.pull();
                self.board.push(AnimCard::new(c, false));
                self.street = Street::River;
                sfx.play(SfxKind::Card);
            }
            Street::River | Street::Showdown => {
                self.do_showdown(sfx);
                return;
            }
        }

        if self.hero_stack == 0 || self.ai_stack == 0 {
            self.phase = Phase::Runout;
            self.timer = 0.45;
        } else if self.hero_is_dealer {
            self.phase = Phase::AiTurn;
            self.timer = 0.44;
        } else {
            self.phase = Phase::PlayerTurn;
        }
    }

    fn do_showdown(&mut self, sfx: &mut Sfx) {
        self.street = Street::Showdown;
        for c in &mut self.ai {
            c.face_down = false;
        }
        let mut h_all: Vec<Card> = self.hero.iter().map(|c| c.card).collect();
        h_all.extend(self.board.iter().map(|c| c.card));
        let mut a_all: Vec<Card> = self.ai.iter().map(|c| c.card).collect();
        a_all.extend(self.board.iter().map(|c| c.card));

        let hev = eval_best_of(&h_all);
        let aev = eval_best_of(&a_all);
        self.ai_status = format!("Вскрыл: {}", aev.label_ru);

        if hev.key > aev.key {
            self.hero_stack += self.pot;
            self.best_stack = self.best_stack.max(self.hero_stack);
            self.hands_won += 1;
            self.banner_title = format!("✓ ПОБЕДА! {} · +{} ₽", hev.label_ru, fmt_num(self.pot));
            self.banner_sub = format!("У соперника: {}", aev.label_ru);
            self.banner_col = self.theme.good;
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.9,
                32,
                28.0,
                self.theme.gold,
                self.theme.good,
                20.0,
            );
            sfx.play(SfxKind::Win);
        } else if hev.key < aev.key {
            self.ai_stack += self.pot;
            self.banner_title = format!("✕ СОПЕРНИК ВЫИГРАЛ ({})", aev.label_ru);
            self.banner_sub = format!("Твоя комбинация: {}", hev.label_ru);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else {
            let half = self.pot / 2;
            self.hero_stack += half;
            self.ai_stack += self.pot - half;
            self.banner_title = format!("─ ДЕЛЁЖ БАНКА · {}", hev.label_ru);
            self.banner_sub = "Равные комбинации — банк поделён пополам".into();
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        }

        if self.hero_stack < 50 {
            self.banner_sub = "Стек закончился — жми [Space] или [R] за новыми 1 500 ₽!".into();
        }
        self.phase = Phase::RoundEnd;
    }

    fn current_hero_eval(&self) -> EvalHand {
        let mut all: Vec<Card> = self.hero.iter().map(|c| c.card).collect();
        all.extend(self.board.iter().map(|c| c.card));
        eval_best_of(&all)
    }

    fn ai_speech_accent(&self) -> Rgb {
        if self.ai_status.starts_with("РЕЙЗ") || self.ai_status.starts_with("ВА-БАНК") {
            rgb(238, 92, 106)
        } else if self.ai_status.starts_with("КОЛЛ") || self.ai_status.starts_with("ББ") {
            rgb(104, 198, 246)
        } else if self.ai_status.starts_with("ПАС") {
            self.theme.muted
        } else if self.ai_status.starts_with("Вскрыл") {
            self.theme.gold
        } else {
            rgb(112, 218, 162)
        }
    }
}

impl Game for HoldemGame {
    fn title(&self) -> &str {
        "Texas Hold'em"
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
            self.hero_stack = 1500;
            self.ai_stack = 1500;
            self.start_hand(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.start_hand(sfx);
                }
            }
            Phase::PlayerTurn => match key {
                Key::Space | Key::Enter => self.hero_check_or_call(sfx),
                Key::Up | Key::Action => self.hero_raise(sfx),
                Key::Right => {
                    self.raise_preset = (self.raise_preset + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Left => {
                    self.raise_preset = (self.raise_preset + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Down | Key::Alt => self.hero_fold(sfx),
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.raise_preset = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                _ => {}
            },
            Phase::AiTurn | Phase::Runout => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.timer = 0.0;
                }
            }
            Phase::RoundEnd => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.start_hand(sfx);
                }
            }
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        for c in &mut self.hero {
            c.step(dt);
        }
        for c in &mut self.ai {
            c.step(dt);
        }
        for c in &mut self.board {
            c.step(dt);
        }

        if self.phase == Phase::AiTurn {
            self.timer -= dt;
            if self.timer <= 0.0 {
                self.execute_ai_turn(sfx);
            }
        } else if self.phase == Phase::Runout {
            self.timer -= dt;
            if self.timer <= 0.0 {
                self.advance_street(sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Emerald);
        let (felt_c, felt_e) = felt_colors(th, FeltStyle::Emerald);

        let stats = [
            ("ТВОЙ СТЕК", format!("{} ₽", fmt_num(self.hero_stack)), th.gold),
            ("БАНК", format!("{} ₽", fmt_num(self.pot)), th.good),
            ("ЭТАП", self.street.label_ru().to_string(), th.accent2),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_stack)), th.accent),
        ];
        let title = if self.hands_won > 0 {
            format!("♥ TEXAS HOLD'EM · ПОБЕД: {}", self.hands_won)
        } else {
            "♥ TEXAS HOLD'EM".into()
        };
        draw_top_stats(canvas, th, &title, &stats, None);
        draw_shoe(canvas, th, self.deck.len());

        // --- CLEAR PHASE STEPPER STRIP (ПРЕФЛОП → ФЛОП → ТЁРН → РИВЕР) ---
        let has_phase_strip = canvas.h >= 24 && canvas.w >= 64;
        if has_phase_strip {
            let stages = [
                (Street::PreFlop, "ПРЕФЛОП"),
                (Street::Flop, "ФЛОП"),
                (Street::Turn, "ТЁРН"),
                (Street::River, "РИВЕР"),
            ];
            let cur_ord = match self.street {
                Street::PreFlop => 0usize,
                Street::Flop => 1,
                Street::Turn => 2,
                Street::River => 3,
                Street::Showdown => 4,
            };
            let mut total_w = 0usize;
            for (i, &(_, lbl)) in stages.iter().enumerate() {
                total_w += lbl.chars().count() + 2;
                if i + 1 < stages.len() {
                    total_w += 3; // " ▸ "
                }
            }
            let mut sx = canvas.w.saturating_sub(total_w) / 2;
            let sr = 1usize;
            for (i, &(_, lbl)) in stages.iter().enumerate() {
                let is_cur = i == cur_ord || (cur_ord == 4 && i == 3);
                let is_done = i < cur_ord;
                let used = if is_cur {
                    canvas.put_pill(sx, sr, lbl, th.bg, th.gold, true)
                } else if is_done {
                    canvas.put_pill(sx, sr, lbl, th.good, lerp_rgb(th.panel, th.good, 0.16), false)
                } else {
                    canvas.put_pill(sx, sr, lbl, th.muted, lerp_rgb(th.bg, th.panel, 0.65), false)
                };
                sx += used;
                if i + 1 < stages.len() {
                    canvas.put_text(sx, sr, " ▸ ", if is_done { th.good } else { th.muted }, None, false);
                    sx += 3;
                }
            }
        }

        let top_y = if has_phase_strip { 3usize } else { 2usize };
        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let avail_w = canvas.w.saturating_sub(10);
        let shoe_col = canvas.w.saturating_sub(14);
        let shoe_row = 3usize;
        let pill_bg = lerp_rgb(th.panel, th.bg, 0.28);

        // Adaptive 3-tier vertical layout (handles 80x24, 140x40, and 270x65 with zero overlap!)
        let compact_opp = avail_h < 28;
        let (opp_cw, opp_ch) = if compact_opp {
            (7, 5)
        } else {
            pick_card_size(avail_w, (avail_h / 4).max(7), 6)
        };
        let remain_h = if compact_opp {
            avail_h.saturating_sub(5)
        } else {
            avail_h.saturating_sub(opp_ch + 6)
        };
        let (cw, ch) = pick_card_size(avail_w, (remain_h / 2).max(5), 5);
        let gap = if cw >= 15 { 4 } else if cw >= 11 { 2 } else { 1 };

        // --- OPPONENT ZONE + SPEECH ACTION PILL ---
        let d_tag = if !self.hero_is_dealer { " ◉D" } else { "" };
        let opp_name = format!(" АКУЛА ВИКТОР{} · {} ₽ ", d_tag, fmt_num(self.ai_stack));
        let speech_txt = format!("💬 {}", self.ai_status);
        let speech_col = self.ai_speech_accent();
        let combined_opp_w = opp_name.chars().count() + 2 + 2 + speech_txt.chars().count() + 2;
        if combined_opp_w + 4 <= canvas.w {
            let ox = canvas.w.saturating_sub(combined_opp_w) / 2;
            let u = canvas.put_pill(ox, top_y, &opp_name, th.text, pill_bg, true);
            canvas.put_pill(ox + u + 2, top_y, &speech_txt, th.bg, speech_col, true);
        } else {
            let full = format!(" АКУЛА ВИКТОР{} · {} ₽ · {} ", d_tag, fmt_num(self.ai_stack), self.ai_status);
            let ox = canvas.w.saturating_sub(full.chars().count() + 2) / 2;
            canvas.put_pill(ox, top_y, &full, th.text, pill_bg, true);
        }

        let board_lbl_r;
        if compact_opp {
            let opp_r = top_y + 1;
            let mut txt = String::new();
            for ac in &self.ai {
                if ac.face_down {
                    txt.push_str(" [ ░░ ] ");
                } else {
                    txt.push_str(&format!(" [ {}{} ] ", ac.card.rank_str(), ac.card.suit.symbol()));
                }
            }
            canvas.put_text_centered(4, avail_w, opp_r, &txt, th.gold, None, true);
            board_lbl_r = opp_r + 2;
        } else {
            let opp_card_r = top_y + 1;
            let (os, ostep) = card_row_layout(5, avail_w, opp_cw, 2, self.ai.len());
            if self.phase == Phase::AiTurn {
                draw_hand_glow(canvas, os, opp_card_r, card_row_span(self.ai.len(), opp_cw, ostep), opp_ch, speech_col, 0.18);
            }
            for (i, &ac) in self.ai.iter().enumerate() {
                draw_anim_card(canvas, os + i * ostep, opp_card_r, shoe_col, shoe_row, opp_cw, opp_ch, ac, None);
            }
            board_lbl_r = opp_card_r + opp_ch + 1;
        }

        // --- CENTER COMMUNITY CARDS + CENTRAL POT CHIP PILE ---
        let board_r = board_lbl_r + 1;
        draw_table_arc_hd(canvas, board_r + ch / 2, th.gold, felt_c);

        let pot_lbl = format!(" БАНК: {} ₽  ·  {} ", fmt_num(self.pot), self.street.label_ru());
        let pot_x = canvas.w.saturating_sub(pot_lbl.chars().count() + 2) / 2;
        canvas.radial_glow_hd((canvas.hdw / 2) as i32, (board_lbl_r * 2 + 1) as i32, 34, 4, th.gold, 0.16);
        canvas.put_pill(pot_x, board_lbl_r, &pot_lbl, th.gold, lerp_rgb(th.panel, th.gold, 0.16), true);

        let (bs, bstep) = card_row_layout(5, avail_w, cw, gap, 5);
        let slot_fill = lerp_rgb(felt_e, felt_c, 0.35);
        let slot_bdr = lerp_rgb(felt_c, th.gold, 0.32);
        for i in 0..5 {
            let cx = bs + i * bstep;
            if let Some(&ac) = self.board.get(i) {
                draw_anim_card(canvas, cx, board_r, shoe_col, shoe_row, cw, ch, ac, None);
            } else {
                let sl = match i {
                    0..=2 => "ФЛОП",
                    3 => "ТЁРН",
                    _ => "РИВЕР",
                };
                draw_card_slot(canvas, cx, board_r, cw, ch, slot_bdr, slot_fill, sl);
            }
        }

        // Prominent 3D HD pot chip pile neatly in center felt (either right below board or flanking pot!)
        let hero_card_r = bot_y.saturating_sub(ch).max(board_r + ch + 2);
        let hero_lbl_r = hero_card_r.saturating_sub(1);
        let center_gap = hero_lbl_r.saturating_sub(board_r + ch);
        if self.phase != Phase::RoundEnd {
            if center_gap >= 4 {
                let chip_r = board_r + ch + center_gap / 2;
                canvas.radial_glow_hd((canvas.hdw / 2) as i32, (chip_r * 2) as i32, 28, 6, th.gold, 0.18);
                draw_chip_stack_px(
                    canvas,
                    (canvas.w / 2) as i32 - 4,
                    (chip_r * 2) as i32,
                    self.pot,
                    &format!("БАНК: {} ₽", fmt_num(self.pot)),
                );
            } else if bs >= 20 && avail_h >= 28 {
                let chip_cx = (bs / 2).max(9) as i32;
                let chip_py = ((board_r + ch / 2) * 2) as i32;
                canvas.radial_glow_hd(chip_cx * 2 + 10, chip_py, 24, 8, th.gold, 0.16);
                draw_chip_stack_px(canvas, chip_cx, chip_py, self.pot, &format!("{} ₽", fmt_num(self.pot)));
            }
        }

        // --- HERO HOLE CARDS + LIVE RUSSIAN BEST-HAND EVALUATOR BADGE ---
        let hero_ev = self.current_hero_eval();
        let hd_tag = if self.hero_is_dealer { " ◉D" } else { "" };
        let hero_lbl = format!(" У ВАС{}: {} ", hd_tag, hero_ev.label_ru);
        let rank_col = match hero_ev.cat {
            PokerCat::HighCard => th.accent2,
            PokerCat::OnePair => th.good,
            _ => th.gold,
        };
        let rank_bg = lerp_rgb(th.panel, rank_col, 0.20);
        let hx = canvas.w.saturating_sub(hero_lbl.chars().count() + 2) / 2;
        canvas.put_pill(hx, hero_lbl_r, &hero_lbl, rank_col, rank_bg, true);

        let (hs, hstep) = card_row_layout(5, avail_w, cw, gap + 2, self.hero.len());
        let h_span = card_row_span(self.hero.len(), cw, hstep);
        if self.phase == Phase::PlayerTurn {
            let pulse = 0.18 + 0.06 * (self.t * 3.5).sin().abs();
            draw_hand_glow(canvas, hs, hero_card_r, h_span, ch, th.gold, pulse);
        }
        let hi = if self.phase == Phase::PlayerTurn { Some(th.gold) } else { None };
        for (i, &ac) in self.hero.iter().enumerate() {
            draw_anim_card(canvas, hs + i * hstep, hero_card_r, shoe_col, shoe_row, cw, ch, ac, hi);
        }

        // Result Banner overlaid cleanly between Board and Hero if RoundEnd
        if self.phase == Phase::RoundEnd && !self.banner_title.is_empty() {
            let br = (board_r + ch).min(hero_lbl_r.saturating_sub(1)).max(board_r + 1);
            draw_result_banner(canvas, th, br, &self.banner_title, &self.banner_sub, self.banner_col);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        match self.phase {
            Phase::PlayerTurn => {
                let to_call = self.to_call_hero();
                let call_lbl = if to_call > 0 {
                    format!("КОЛЛ {} ₽", fmt_num(to_call))
                } else {
                    "ЧЕК".into()
                };
                let add = self.desired_raise_add();
                let raise_lbl = format!("ПОВЫСИТЬ ({} +{}₽)", self.raise_preset_name(), fmt_num(add));
                let mut btns = vec![ActionBtn::primary("Space", &call_lbl, th.good)];
                if add > 0 && self.raises_this_street < 2 && self.ai_stack > 0 {
                    btns.push(ActionBtn::normal("↑", &raise_lbl, th.gold));
                    btns.push(ActionBtn::normal("1-3", "РАЗМЕР", th.accent2));
                }
                btns.push(ActionBtn::normal("↓", "СБРОСИТЬ", th.bad));
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::AiTurn | Phase::Runout => {
                let btns = [ActionBtn::normal("Space", "УСКОРИТЬ", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::RoundEnd => {
                let lbl = if self.hero_stack < 50 {
                    "НОВЫЙ СТЕК 1 500 ₽"
                } else {
                    "СЛЕДУЮЩАЯ РАЗДАЧА"
                };
                let btns = [ActionBtn::primary("Space", lbl, th.good)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "TEXAS HOLD'EM",
                    "Собери сильнейшую 5-карточную комбинацию и обыграй Акулу!",
                    &[
                        ("2+5", th.gold, "2 твои карты + 5 общих карт стола (Флоп, Тёрн, Ривер)"),
                        ("РАНГИ", th.accent2, "Игра вживую показывает твою текущую комбинацию"),
                    ],
                    &[
                        ("Space", "Чек / Колл (уравнять ставку)"),
                        ("↑", "Повысить ставку (Рейз)"),
                        ("1-3 / ←→", "Размер рейза: Мин / Пол-банка / Ва-банк"),
                        ("↓", "Сбросить карты (Фолд)"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: TEXAS HOLD'EM",
                &[
                    "4 раунда торгов: Префлоп -> Флоп (3 карты) -> Тёрн (4-я) -> Ривер (5-я).",
                    "Сила комбинаций (от младшей): Старшая карта < Пара < Две пары < Сет",
                    "< Стрит < Флеш < Фулл-Хаус < Каре < Стрит-Флеш < Роял-Флеш.",
                    "[Space] — Чек (если нет ставки) или Колл (уравнять). [↓] — Фолд.",
                    "[↑] — Повысить ставку. [1/2/3] или [←/→] — выбрать размер рейза.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.hero_stack
    }

    fn best(&self) -> i64 {
        self.best_stack
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_texas_holdem(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(HoldemGame::new(w, h))
}
