//! Очко 21 / Сека — Classic 36-card deck on warm sandstone felt:
//! Valet=2, Dama=3, Korol=4, Ace=11, and Golden Ochko (A+A = instant 2:1 win!).

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{deck_36, draw_chip_stack_px, pick_card_size, Card, Suit};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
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

fn ochko_val(c: Card) -> i32 {
    match c.rank {
        11 => 2,  // Валет
        12 => 3,  // Дама
        13 => 4,  // Король
        14 => 11, // Туз
        r => r as i32,
    }
}

fn hand_sum(cards: &[AnimCard]) -> i32 {
    cards.iter().filter(|c| !c.face_down).map(|c| ochko_val(c.card)).sum()
}

fn hand_breakdown_ru(cards: &[AnimCard]) -> String {
    let mut parts = Vec::new();
    for ac in cards.iter().filter(|c| !c.face_down) {
        let sym = match ac.card.rank {
            11 => "В=2".into(),
            12 => "Д=3".into(),
            13 => "К=4".into(),
            14 => "Т=11".into(),
            r => format!("{}", r),
        };
        parts.push(sym);
    }
    parts.join(" + ")
}

fn is_golden_ochko(cards: &[AnimCard]) -> bool {
    cards.len() == 2
        && !cards[0].face_down
        && !cards[1].face_down
        && cards[0].card.rank == 14
        && cards[1].card.rank == 14
}

pub struct OchkoGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    deck: Vec<Card>,
    dealer: Vec<AnimCard>,
    player: Vec<AnimCard>,
    phase: Phase,
    bankroll: i64,
    bet: i64,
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

impl OchkoGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("warm")];
        let mut rng = Rng::from_time();
        let deck = deck_36(&mut rng);
        Self {
            w,
            h,
            theme: th,
            rng,
            deck,
            dealer: vec![
                AnimCard::settled(Card { rank: 10, suit: Suit::Clubs }, false),
                AnimCard::settled(Card { rank: 8, suit: Suit::Spades }, true),
            ],
            player: vec![
                AnimCard::settled(Card { rank: 14, suit: Suit::Hearts }, false),
                AnimCard::settled(Card { rank: 14, suit: Suit::Diamonds }, false),
            ],
            phase: Phase::Start,
            bankroll: 1000,
            bet: 100,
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

    fn pull(&mut self) -> Card {
        if self.deck.len() < 10 {
            self.deck = deck_36(&mut self.rng);
            self.popups.push(
                self.w as f32 * 0.5,
                4.0,
                "Колода 36 перетасована",
                self.theme.bg,
                self.theme.accent,
            );
        }
        self.deck.pop().unwrap_or(Card { rank: 10, suit: Suit::Hearts })
    }

    fn deal(&mut self, sfx: &mut Sfx) {
        if self.bankroll < 25 {
            self.bankroll = 1000;
            self.bet = 100;
            self.streak = 0;
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.bankroll -= self.bet;
        self.ever_played = true;
        self.banner_title.clear();
        self.banner_sub.clear();

        let p1 = self.pull();
        let d1 = self.pull();
        let p2 = self.pull();
        let d2 = self.pull();

        self.player = vec![AnimCard::new(p1, false), AnimCard::new(p2, false)];
        self.dealer = vec![AnimCard::new(d1, false), AnimCard::new(d2, true)];
        self.phase = Phase::PlayerTurn;
        sfx.play(SfxKind::Card);

        // Check Golden Ochko (A+A = 22 instant 2:1 win!) or Natural 21
        if is_golden_ochko(&self.player) {
            self.dealer[1].face_down = false;
            if is_golden_ochko(&self.dealer) {
                self.bankroll += self.bet;
                self.banner_title = "─ НИЧЬЯ · ДВА ЗОЛОТЫХ ОЧКА!".into();
                self.banner_sub = "Невероятно! Ставка возвращена".into();
                self.banner_col = self.theme.accent2;
                sfx.play(SfxKind::Chip);
            } else {
                let profit = self.bet * 2;
                self.bankroll += self.bet + profit;
                self.streak += 1;
                self.best_bank = self.best_bank.max(self.bankroll);
                self.banner_title = format!("★ ЗОЛОТОЕ ОЧКО (Т+Т)! +{} ₽", fmt_num(profit));
                self.banner_sub = "Два туза с раздачи — мгновенная победа 2 к 1!".into();
                self.banner_col = self.theme.gold;
                self.particles.burst(
                    &mut self.rng,
                    self.w as f32 * 0.5,
                    self.h as f32 * 0.85,
                    38,
                    30.0,
                    self.theme.gold,
                    self.theme.accent,
                    20.0,
                );
                sfx.play(SfxKind::Win);
            }
            self.phase = Phase::RoundEnd;
            self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        } else if hand_sum(&self.player) == 21 {
            self.start_dealer(sfx);
        }
    }

    fn hit(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::PlayerTurn {
            return;
        }
        let c = self.pull();
        self.player.push(AnimCard::new(c, false));
        sfx.play(SfxKind::Card);
        let sum = hand_sum(&self.player);
        if sum > 21 {
            for d in &mut self.dealer {
                d.face_down = false;
            }
            self.streak = 0;
            self.banner_title = format!("✕ ПЕРЕБОР ({}) · -{} ₽", sum, fmt_num(self.bet));
            self.banner_sub = if self.bankroll < 25 {
                "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into()
            } else {
                "Сумма превысила 21 очко".into()
            };
            self.banner_col = self.theme.bad;
            self.phase = Phase::RoundEnd;
            self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
            sfx.play(SfxKind::Hit);
        } else if sum == 21 {
            self.start_dealer(sfx);
        }
    }

    fn start_dealer(&mut self, sfx: &mut Sfx) {
        for d in &mut self.dealer {
            d.face_down = false;
        }
        sfx.play(SfxKind::Select);
        if is_golden_ochko(&self.dealer) {
            self.settle(sfx);
        } else {
            self.phase = Phase::DealerTurn;
            self.dealer_timer = 0.36;
        }
    }

    fn settle(&mut self, sfx: &mut Sfx) {
        let psum = hand_sum(&self.player);
        let dsum = hand_sum(&self.dealer);
        let d_gold = is_golden_ochko(&self.dealer);

        if d_gold {
            self.streak = 0;
            self.banner_title = format!("✕ У БАНКОМЁТА ЗОЛОТОЕ ОЧКО · -{} ₽", fmt_num(self.bet));
            self.banner_sub = "Два туза у банкомёта".into();
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        } else if dsum > 21 || psum > dsum {
            let bonus = if psum == 21 && self.player.len() == 2 {
                self.bet * 3 / 2
            } else {
                self.bet
            };
            self.bankroll += self.bet + bonus;
            self.streak += 1;
            self.best_bank = self.best_bank.max(self.bankroll);
            self.banner_title = if psum == 21 {
                format!("★ ОЧКО (21)! +{} ₽", fmt_num(bonus))
            } else {
                format!("✓ ПОБЕДА! +{} ₽", fmt_num(bonus))
            };
            self.banner_sub = if dsum > 21 {
                format!("У банкомёта перебор ({}) · у тебя {}", dsum, psum)
            } else {
                format!("Ты: {}  против  Банкомёта: {}", psum, dsum)
            };
            self.banner_col = if psum == 21 { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.85,
                26,
                26.0,
                self.theme.gold,
                self.theme.good,
                20.0,
            );
            sfx.play(SfxKind::Win);
        } else if psum == dsum {
            self.bankroll += self.bet;
            self.banner_title = "─ НИЧЬЯ · СТАВКА ВОЗВРАЩЕНА".into();
            self.banner_sub = format!("Ровно {} на {}", psum, dsum);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.streak = 0;
            self.banner_title = format!("✕ БАНКОМЁТ ВЫИГРАЛ · -{} ₽", fmt_num(self.bet));
            self.banner_sub = format!("Банкомёт: {}  против твоих {}", dsum, psum);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
        }
        self.bet = clamp_bet_to_bank(self.bet, self.bankroll);
        self.phase = Phase::RoundEnd;
    }
}

impl Game for OchkoGame {
    fn title(&self) -> &str {
        "Очко 21 / Сека"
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
            self.deal(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.deal(sfx);
                }
            }
            Phase::PlayerTurn => match key {
                Key::Space | Key::Up | Key::Enter => self.hit(sfx),
                Key::Down | Key::Alt => self.start_dealer(sfx),
                _ => {}
            },
            Phase::DealerTurn => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.dealer_timer = 0.0;
                }
            }
            Phase::RoundEnd => match key {
                Key::Space | Key::Enter | Key::Up => self.deal(sfx),
                Key::Left => {
                    self.bet = step_bet(self.bet, -1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.bet = step_bet(self.bet, 1, self.bankroll);
                    sfx.play(SfxKind::Chip);
                }
                Key::Digit(d) if (1..=4).contains(&d) => {
                    self.bet = clamp_bet_to_bank(BET_STEPS[(d - 1) as usize], self.bankroll);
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
        for c in &mut self.player {
            c.step(dt);
        }

        if self.phase == Phase::DealerTurn {
            self.dealer_timer -= dt;
            if self.dealer_timer <= 0.0 {
                let dsum = hand_sum(&self.dealer);
                if dsum < 17 {
                    let c = self.pull();
                    self.dealer.push(AnimCard::new(c, false));
                    sfx.play(SfxKind::Card);
                    self.dealer_timer = 0.40;
                } else {
                    self.settle(sfx);
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Sandstone);
        let (felt_c, _) = felt_colors(th, FeltStyle::Sandstone);

        let stats = [
            ("БАНК", format!("{} ₽", fmt_num(self.bankroll)), th.gold),
            ("СТАВКА", format!("{} ₽", fmt_num(self.bet)), th.accent),
            ("СЕРИЯ", format!("{}", self.streak), if self.streak > 0 { th.good } else { th.muted }),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_bank)), th.accent2),
        ];
        draw_top_stats(canvas, th, "♦ ОЧКО 21 (36 КАРТ)", &stats, None);
        draw_shoe(canvas, th, self.deck.len());

        // Crisp 1-line card value key right below top bar
        if canvas.h >= 24 {
            let legend = "В=2 · Д=3 · К=4 · Т=11  │  Т+Т = ЗОЛОТОЕ ОЧКО (2:1)  │  НАТ. 21 = 3:2  │  БАНКОМЁТ ДО 17";
            canvas.put_text_centered(2, canvas.w.saturating_sub(4), 1, legend, lerp_rgb(th.muted, th.gold, 0.28), None, false);
        }

        let top_y = if canvas.h >= 24 { 3 } else { 2 };
        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let avail_w = canvas.w.saturating_sub(10);

        let max_cards = self.dealer.len().max(self.player.len()).max(5);
        let per_zone_h = avail_h.saturating_sub(5) / 2;
        let (cw, ch) = pick_card_size(avail_w, per_zone_h, max_cards);
        let gap = if cw >= 15 { 4 } else if cw >= 11 { 3 } else { 1 };
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = 3usize;

        let dealer_lbl_r = top_y;
        let dealer_card_r = dealer_lbl_r + 1;
        let player_card_r = bot_y.saturating_sub(ch + if avail_h >= 24 { 1 } else { 0 });
        let player_lbl_r = player_card_r.saturating_sub(1);
        let mid_r = (dealer_card_r + ch + player_lbl_r) / 2;
        let pill_bg = lerp_rgb(th.panel, th.bg, 0.25);

        draw_table_arc_hd(canvas, mid_r, th.gold, felt_c);

        // --- DEALER (БАНКОМЁТ) ---
        let d_hidden = self.dealer.iter().any(|c| c.face_down);
        let dsum = hand_sum(&self.dealer);
        let (d_lbl, d_fg, d_bg) = if d_hidden {
            (format!(" БАНКОМЁТ · {} + ? (ДОБИРАЕТ ДО 17) ", dsum), th.text, pill_bg)
        } else if is_golden_ochko(&self.dealer) {
            (" БАНКОМЁТ · ★ ЗОЛОТОЕ ОЧКО (Т+Т)! ".into(), th.bad, lerp_rgb(th.panel, th.bad, 0.22))
        } else if dsum > 21 {
            (format!(" БАНКОМЁТ · ✕ ПЕРЕБОР ({}) ", dsum), th.good, lerp_rgb(th.panel, th.good, 0.18))
        } else if self.phase == Phase::DealerTurn && dsum < 17 {
            (format!(" БАНКОМЁТ · {} (ТЯНЕТ ДО 17...) ", dsum), th.gold, lerp_rgb(th.panel, th.gold, 0.18))
        } else {
            (format!(" БАНКОМЁТ · {} (СТОИТ) ", dsum), th.text, pill_bg)
        };
        let dx = canvas.w.saturating_sub(d_lbl.chars().count() + 2) / 2;
        canvas.put_pill(dx, dealer_lbl_r, &d_lbl, d_fg, d_bg, true);

        let (ds, dstep) = card_row_layout(5, avail_w, cw, gap, self.dealer.len());
        if self.phase == Phase::DealerTurn {
            draw_hand_glow(canvas, ds, dealer_card_r, card_row_span(self.dealer.len(), cw, dstep), ch, th.gold, 0.18);
        }
        for (i, &ac) in self.dealer.iter().enumerate() {
            draw_anim_card(canvas, ds + i * dstep, dealer_card_r, shoe_col, shoe_row, cw, ch, ac, None);
        }

        // --- CENTER FELT: RESULT BANNER OR CHIPS ---
        if self.phase == Phase::RoundEnd && !self.banner_title.is_empty() {
            draw_result_banner(canvas, th, mid_r, &self.banner_title, &self.banner_sub, self.banner_col);
        } else if self.phase == Phase::DealerTurn {
            let msg = " Банкомёт тянет карту... ";
            let mx = canvas.w.saturating_sub(msg.chars().count() + 2) / 2;
            canvas.put_pill(mx, mid_r, msg, th.gold, th.panel, true);
        } else if self.phase == Phase::PlayerTurn && player_lbl_r > dealer_card_r + ch + 3 {
            let bl = format!("{} ₽", fmt_num(self.bet));
            canvas.radial_glow_hd((canvas.hdw / 2) as i32, (mid_r * 2) as i32, 24, 6, th.gold, 0.14);
            draw_chip_stack_px(canvas, (canvas.w / 2) as i32 - 3, (mid_r * 2) as i32, self.bet, &bl);
        }

        // --- PLAYER ZONE + LIVE 36-CARD BREAKDOWN & GOLDEN HALO ---
        let psum = hand_sum(&self.player);
        let p_gold = is_golden_ochko(&self.player);
        let brk = hand_breakdown_ru(&self.player);
        let p_lbl = if p_gold {
            " ★ ТВОИ КАРТЫ · ЗОЛОТОЕ ОЧКО (Т+Т = 2:1!) ".into()
        } else if psum > 21 {
            format!(" ✕ ТВОИ КАРТЫ · ПЕРЕБОР ({}) [{}] ", psum, brk)
        } else if psum == 21 {
            format!(" ★ ТВОИ КАРТЫ · ОЧКО 21! [{}] ", brk)
        } else {
            format!(" ТВОИ КАРТЫ · {} / 21 [{}] ", psum, brk)
        };
        let p_fg = if p_gold || psum == 21 {
            th.gold
        } else if psum > 21 {
            th.bad
        } else {
            th.accent
        };
        let p_bg = lerp_rgb(th.panel, p_fg, 0.20);
        let px = canvas.w.saturating_sub(p_lbl.chars().count() + 2) / 2;
        canvas.put_pill(px, player_lbl_r, &p_lbl, p_fg, p_bg, true);

        let (ps, pstep) = card_row_layout(5, avail_w, cw, gap, self.player.len());
        let p_span = card_row_span(self.player.len(), cw, pstep);
        if p_gold || psum == 21 {
            draw_hand_glow(canvas, ps, player_card_r, p_span, ch, th.gold, 0.26);
        } else if self.phase == Phase::PlayerTurn {
            let pulse = 0.16 + 0.05 * (self.t * 3.5).sin().abs();
            draw_hand_glow(canvas, ps, player_card_r, p_span, ch, th.gold, pulse);
        }
        let hi = if p_gold || psum == 21 {
            Some(th.gold)
        } else if self.phase == Phase::PlayerTurn {
            Some(th.accent)
        } else {
            None
        };
        for (i, &ac) in self.player.iter().enumerate() {
            draw_anim_card(canvas, ps + i * pstep, player_card_r, shoe_col, shoe_row, cw, ch, ac, hi);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        match self.phase {
            Phase::PlayerTurn => {
                let btns = [
                    ActionBtn::primary("Space", "ЕЩЁ КАРТУ", th.good),
                    ActionBtn::normal("↓", "ХВАТИТ", th.accent),
                ];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::DealerTurn => {
                let btns = [ActionBtn::normal("Space", "УСКОРИТЬ", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::RoundEnd => {
                if self.bankroll < 25 {
                    let btns = [ActionBtn::primary("Space / R", "НОВЫЕ 1 000 ₽", th.gold)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let bet_s = format!("СТАВКА: {} ₽", fmt_num(self.bet));
                    let btns = [
                        ActionBtn::primary("Space", "РАЗДАТЬ", th.good),
                        ActionBtn::normal("←/→", &bet_s, th.gold),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "ОЧКО 21",
                    "Классическое русское Очко на колоде из 36 карт!",
                    &[
                        ("Т+Т", th.gold, "Два туза = Золотое Очко (мгновенный выигрыш 2:1)"),
                        ("В Д К", th.accent, "Валет = 2, Дама = 3, Король = 4, Туз = 11"),
                    ],
                    &[
                        ("Space / ↑", "Ещё карту / Начать раздачу"),
                        ("↓", "Хватит — ход банкомёта"),
                        ("← / →", "Изменить размер ставки"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: ОЧКО 21 (36 КАРТ)",
                &[
                    "Игра ведётся колодой из 36 карт (от шестёрок до тузов).",
                    "Очки: 6–10 = по номиналу; Валет = 2; Дама = 3; Король = 4; Туз = 11.",
                    "Золотое Очко: два туза (22) с раздачи — мгновенная победа 2 к 1!",
                    "Натуральные 21 (Туз + 10) с 2 карт оплачиваются 3 к 2.",
                    "Банкомёт добирает карты до 17 и выше. Перебор свыше 21 — проигрыш.",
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

pub fn create_seka_ochko(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(OchkoGame::new(w, h))
}
