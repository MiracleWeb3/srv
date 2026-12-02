//! Three Card Poker — Fast 3-card showdown vs Dealer on deep burgundy velvet felt:
//! Authentic Straight > Flush rules, Dealer Q-high qualification, Ante Bonus & Pair Plus!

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
    draw_felt_backdrop, draw_hand_glow, draw_result_banner, draw_shoe, draw_table_arc_hd,
    eval_3_card, felt_colors, play_bottom_row, step_bet, AnimCard, FeltStyle,
};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Decision,
    Reveal,
    Result,
}

const PAIR_PLUS_STEPS: &[i64] = &[0, 25, 50, 100, 250];

fn pair_plus_mult(cat: u8) -> i64 {
    match cat {
        5 => 40, // Straight Flush
        4 => 30, // Three of a Kind
        3 => 6,  // Straight (> Flush!)
        2 => 3,  // Flush
        1 => 1,  // Pair
        _ => 0,
    }
}

fn ante_bonus_mult(cat: u8) -> i64 {
    match cat {
        5 => 5,
        4 => 4,
        3 => 1,
        _ => 0,
    }
}

pub struct ThreeCardPokerGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    deck: Vec<Card>,
    dealer: [AnimCard; 3],
    player: [AnimCard; 3],
    reveal_idx: usize,
    reveal_timer: f32,
    phase: Phase,
    bankroll: i64,
    ante: i64,
    pair_plus: i64,
    active_ante: i64,
    active_pp: i64,
    best_bank: i64,
    ever_played: bool,
    show_help: bool,
    t: f32,
    banner_title: String,
    banner_sub: String,
    banner_col: Rgb,
    particles: ParticlePool,
}

impl ThreeCardPokerGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("noir")];
        let mut rng = Rng::from_time();
        let deck = standard_deck(1, &mut rng);
        Self {
            w,
            h,
            theme: th,
            rng,
            deck,
            dealer: [
                AnimCard::settled(Card { rank: 12, suit: Suit::Clubs }, true),
                AnimCard::settled(Card { rank: 9, suit: Suit::Diamonds }, true),
                AnimCard::settled(Card { rank: 4, suit: Suit::Spades }, true),
            ],
            player: [
                AnimCard::settled(Card { rank: 14, suit: Suit::Hearts }, false),
                AnimCard::settled(Card { rank: 13, suit: Suit::Diamonds }, false),
                AnimCard::settled(Card { rank: 12, suit: Suit::Spades }, false),
            ],
            reveal_idx: 3,
            reveal_timer: 0.0,
            phase: Phase::Start,
            bankroll: 1000,
            ante: 100,
            pair_plus: 50,
            active_ante: 100,
            active_pp: 50,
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

    fn deal(&mut self, sfx: &mut Sfx) {
        if self.bankroll < 50 {
            self.bankroll = 1000;
            self.ante = 100;
            self.pair_plus = 50;
        }
        // Keep enough bankroll for Ante + Play (=Ante) + Pair+
        self.ante = clamp_bet_to_bank(self.ante, (self.bankroll / 2).max(25));
        let max_pp = (self.bankroll - self.ante * 2).max(0);
        if self.pair_plus > max_pp {
            self.pair_plus = PAIR_PLUS_STEPS
                .iter()
                .copied()
                .rev()
                .find(|&p| p <= max_pp)
                .unwrap_or(0);
        }

        self.active_ante = self.ante;
        self.active_pp = self.pair_plus;
        self.bankroll -= self.active_ante + self.active_pp;
        self.ever_played = true;
        self.banner_title.clear();
        self.banner_sub.clear();

        self.deck = standard_deck(1, &mut self.rng);
        for i in 0..3 {
            let pc = self.deck.pop().unwrap_or(Card { rank: 10, suit: Suit::Hearts });
            let dc = self.deck.pop().unwrap_or(Card { rank: 8, suit: Suit::Clubs });
            self.player[i] = AnimCard::new(pc, false);
            self.dealer[i] = AnimCard::new(dc, true);
        }
        self.reveal_idx = 0;
        self.phase = Phase::Decision;
        sfx.play(SfxKind::Card);
    }

    fn play_hand(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Decision {
            return;
        }
        let play_cost = self.active_ante.min(self.bankroll);
        self.bankroll -= play_cost;
        self.reveal_idx = 0;
        self.reveal_timer = 0.08;
        self.phase = Phase::Reveal;
        sfx.play(SfxKind::Chip);
    }

    fn fold_hand(&mut self, sfx: &mut Sfx) {
        if self.phase != Phase::Decision {
            return;
        }
        for d in &mut self.dealer {
            d.face_down = false;
        }
        let lost = self.active_ante + self.active_pp;
        self.banner_title = format!("✕ ПАС (ФОЛД) · -{} ₽", fmt_num(lost));
        self.banner_sub = "Ставки Анте и Pair+ сгорели".into();
        self.banner_col = self.theme.bad;
        self.phase = Phase::Result;
        sfx.play(SfxKind::Hit);
    }

    fn settle(&mut self, sfx: &mut Sfx) {
        let p_raw = [self.player[0].card, self.player[1].card, self.player[2].card];
        let d_raw = [self.dealer[0].card, self.dealer[1].card, self.dealer[2].card];
        let (p_cat, p_tb, p_name) = eval_3_card(&p_raw);
        let (d_cat, d_tb, d_name) = eval_3_card(&d_raw);

        let d_qualifies = d_cat >= 1 || d_tb[0] >= 12; // Queen-high or better
        let total_staked = self.active_ante * 2 + self.active_pp;
        let mut returned = 0i64;

        // Pair Plus (independent of dealer)
        let pp_m = pair_plus_mult(p_cat);
        let pp_win = if self.active_pp > 0 && pp_m > 0 {
            returned += self.active_pp * (pp_m + 1);
            self.active_pp * pp_m
        } else {
            0
        };

        // Ante Bonus (paid even if dealer wins)
        let ab_m = ante_bonus_mult(p_cat);
        if ab_m > 0 {
            returned += self.active_ante * ab_m;
        }

        // Main Ante + Play resolution
        let outcome_tag = if !d_qualifies {
            // Dealer fails to qualify: Ante pays 1:1, Play pushes
            returned += self.active_ante * 3;
            "ДИЛЕР НЕ ИГРАЕТ (НЕТ ДАМЫ)"
        } else if (p_cat, p_tb) > (d_cat, d_tb) {
            returned += self.active_ante * 4;
            "ПОБЕДА!"
        } else if (p_cat, p_tb) == (d_cat, d_tb) {
            returned += self.active_ante * 2;
            "НИЧЬЯ"
        } else {
            "ДИЛЕР СТАРШЕ"
        };

        self.bankroll += returned;
        self.best_bank = self.best_bank.max(self.bankroll);
        let net = returned - total_staked;

        if net > 0 {
            self.banner_title = format!("✓ {} +{} ₽", outcome_tag, fmt_num(net));
            self.banner_sub = if pp_win > 0 {
                format!("{} (Pair+ +{} ₽)  против  {}", p_name, fmt_num(pp_win), d_name)
            } else {
                format!("Ты: {}  против  Дилера: {}", p_name, d_name)
            };
            self.banner_col = if pp_m >= 6 { self.theme.gold } else { self.theme.good };
            self.particles.burst(
                &mut self.rng,
                self.w as f32 * 0.5,
                self.h as f32 * 0.82,
                28,
                26.0,
                self.theme.gold,
                self.theme.good,
                20.0,
            );
            sfx.play(SfxKind::Win);
        } else if net == 0 {
            self.banner_title = format!("─ {} · ВОЗВРАТ", outcome_tag);
            self.banner_sub = format!("Ты: {}  против  Дилера: {}", p_name, d_name);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.banner_title = format!("✕ {} · -{} ₽", outcome_tag, fmt_num(-net));
            self.banner_sub = format!("Дилер: {}  против твоих: {}", d_name, p_name);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 50 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
        }
        self.phase = Phase::Result;
    }

    fn step_pair_plus(&mut self, dir: i32) {
        let mut idx = PAIR_PLUS_STEPS
            .iter()
            .position(|&v| v >= self.pair_plus)
            .unwrap_or(0);
        if dir > 0 && idx + 1 < PAIR_PLUS_STEPS.len() {
            idx += 1;
        } else if dir < 0 {
            idx = idx.saturating_sub(1);
        }
        self.pair_plus = PAIR_PLUS_STEPS[idx];
    }
}

impl Game for ThreeCardPokerGame {
    fn title(&self) -> &str {
        "Three Card Poker"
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
            self.ante = 100;
            self.pair_plus = 50;
            self.deal(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.deal(sfx);
                }
            }
            Phase::Decision => match key {
                Key::Space | Key::Enter | Key::Up => self.play_hand(sfx),
                Key::Down | Key::Alt => self.fold_hand(sfx),
                _ => {}
            },
            Phase::Reveal => {
                if matches!(key, Key::Space | Key::Enter) {
                    for d in &mut self.dealer {
                        d.face_down = false;
                    }
                    self.settle(sfx);
                }
            }
            Phase::Result => match key {
                Key::Space | Key::Enter => self.deal(sfx),
                Key::Left => {
                    self.ante = step_bet(self.ante, -1, (self.bankroll / 2).max(25));
                    sfx.play(SfxKind::Chip);
                }
                Key::Right => {
                    self.ante = step_bet(self.ante, 1, (self.bankroll / 2).max(25));
                    sfx.play(SfxKind::Chip);
                }
                Key::Up => {
                    self.step_pair_plus(1);
                    sfx.play(SfxKind::Chip);
                }
                Key::Down => {
                    self.step_pair_plus(-1);
                    sfx.play(SfxKind::Chip);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        for c in &mut self.dealer {
            c.step(dt);
        }
        for c in &mut self.player {
            c.step(dt);
        }

        if self.phase == Phase::Reveal {
            self.reveal_timer -= dt;
            if self.reveal_timer <= 0.0 {
                if self.reveal_idx < 3 {
                    self.dealer[self.reveal_idx].face_down = false;
                    self.reveal_idx += 1;
                    self.reveal_timer = 0.22;
                    sfx.play(SfxKind::Card);
                } else {
                    self.settle(sfx);
                }
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Burgundy);
        let (felt_c, _) = felt_colors(th, FeltStyle::Burgundy);

        let stats = [
            ("БАНК", format!("{} ₽", fmt_num(self.bankroll)), th.gold),
            ("АНТЕ", format!("{} ₽", fmt_num(self.ante)), th.accent),
            ("PAIR+", format!("{} ₽", fmt_num(self.pair_plus)), th.accent2),
            ("РЕКОРД", format!("{} ₽", fmt_num(self.best_bank)), th.good),
        ];
        draw_top_stats(canvas, th, "♠ THREE CARD POKER", &stats, None);
        draw_shoe(canvas, th, self.deck.len());

        // Compact Pair Plus & Ante Bonus payout ribbon
        if canvas.h >= 24 {
            let rib = "PAIR+: Стрит-Флеш 40:1 · Сет 30:1 · Стрит 6:1 · Флеш 3:1 · Пара 1:1  │  АНТЕ-БОНУС: Стрит 1:1 · Сет 4:1 · СФ 5:1";
            canvas.put_text_centered(2, canvas.w.saturating_sub(4), 1, rib, lerp_rgb(th.muted, th.gold, 0.25), None, false);
        }

        let top_y = if canvas.h >= 24 { 3 } else { 2 };
        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let avail_w = canvas.w.saturating_sub(10);
        let (cw, ch) = pick_card_size(avail_w, avail_h.saturating_sub(5) / 2, 3);
        let gap = if cw >= 15 { 4 } else if cw >= 11 { 3 } else { 2 };
        let shoe_col = canvas.w.saturating_sub(cw + 4);
        let shoe_row = 3usize;
        let pill_bg = lerp_rgb(th.panel, th.bg, 0.28);

        let dealer_lbl_r = top_y;
        let dealer_card_r = dealer_lbl_r + 1;
        let player_card_r = bot_y.saturating_sub(ch + if avail_h >= 24 { 1 } else { 0 });
        let player_lbl_r = player_card_r.saturating_sub(1);
        let mid_r = (dealer_card_r + ch + player_lbl_r) / 2;

        draw_table_arc_hd(canvas, mid_r, th.gold, felt_c);

        // --- DEALER ZONE + EXPLICIT QUALIFICATION INDICATOR (Q+) ---
        let d_open = self.dealer.iter().all(|c| !c.face_down);
        let (d_lbl, d_col, d_bg) = if d_open {
            let d_raw = [self.dealer[0].card, self.dealer[1].card, self.dealer[2].card];
            let (d_cat, d_tb, d_name) = eval_3_card(&d_raw);
            let d_qual = d_cat >= 1 || d_tb[0] >= 12;
            if d_qual {
                (
                    format!(" ДИЛЕР · {} · ✓ КВАЛИФИЦИРОВАН (Q+) ", d_name),
                    th.text,
                    lerp_rgb(th.panel, th.good, 0.14),
                )
            } else {
                (
                    format!(" ДИЛЕР · {} · ✕ НЕТ ДАМЫ (Q+) → PLAY ВОЗВРАТ ", d_name),
                    th.gold,
                    lerp_rgb(th.panel, th.gold, 0.22),
                )
            }
        } else {
            (
                " ДИЛЕР · КВАЛИФИКАЦИЯ ОТ ДАМЫ (Q+) ".into(),
                th.text,
                pill_bg,
            )
        };
        let dx = canvas.w.saturating_sub(d_lbl.chars().count() + 2) / 2;
        canvas.put_pill(dx, dealer_lbl_r, &d_lbl, d_col, d_bg, true);

        let (ds, dstep) = card_row_layout(5, avail_w, cw, gap, 3);
        for i in 0..3 {
            draw_anim_card(canvas, ds + i * dstep, dealer_card_r, shoe_col, shoe_row, cw, ch, self.dealer[i], None);
        }

        // Evaluate Player hand upfront for live Ante / Pair+ / Play plaques!
        let p_raw = [self.player[0].card, self.player[1].card, self.player[2].card];
        let (p_cat, _, p_name) = eval_3_card(&p_raw);
        let pp_m = pair_plus_mult(p_cat);
        let ab_m = ante_bonus_mult(p_cat);

        // --- CENTER FELT: RESULT BANNER OR ANTE / PLAY / PAIR+ BREAKDOWN PLAQUES ---
        if self.phase == Phase::Result && !self.banner_title.is_empty() {
            draw_result_banner(canvas, th, mid_r, &self.banner_title, &self.banner_sub, self.banner_col);
        } else if player_lbl_r > dealer_card_r + ch + 3 {
            let bw = 20usize.min((canvas.w.saturating_sub(14)) / 3).max(12);
            let total_bw = bw * 3 + 4;
            let bx0 = canvas.w.saturating_sub(total_bw) / 2;
            let box_r = mid_r.saturating_sub(1);
            let play_txt = match self.phase {
                Phase::Decision => format!("? +{} ₽", fmt_num(self.active_ante)),
                Phase::Reveal => format!("{} ₽", fmt_num(self.active_ante)),
                _ => format!("{} ₽", fmt_num(self.ante)),
            };
            let ante_sub = if ab_m > 0 {
                format!("{} ₽ (БОНУС ×{})", fmt_num(self.active_ante), ab_m)
            } else {
                format!("{} ₽", fmt_num(self.active_ante))
            };
            let pp_sub = if self.active_pp > 0 && pp_m > 0 {
                format!("{} ₽ (×{}!)", fmt_num(self.active_pp), pp_m)
            } else {
                format!("{} ₽", fmt_num(self.active_pp))
            };
            let plaques = [
                ("АНТЕ", ante_sub, if ab_m > 0 { th.gold } else { th.accent }),
                ("PLAY (ИГРА)", play_txt, if self.phase == Phase::Reveal { th.good } else { th.warn }),
                ("PAIR PLUS", pp_sub, if self.active_pp > 0 && pp_m > 0 { th.gold } else { th.accent2 }),
            ];
            for (k, (title, val, col)) in plaques.iter().enumerate() {
                let x = bx0 + k * (bw + 2);
                draw_beveled_box_hd(
                    canvas,
                    (x * 2) as i32,
                    (box_r * 2) as i32,
                    (bw * 2) as i32,
                    6,
                    lerp_rgb(rgb(42, 18, 28), *col, 0.16),
                    rgb(22, 10, 16),
                    *col,
                    scale_rgb(*col, 0.42),
                    None,
                );
                canvas.put_text_centered(x + 1, bw - 2, box_r, title, th.muted, None, false);
                canvas.put_text_centered(x + 1, bw - 2, box_r + 1, val, *col, None, true);
            }
            if bx0 >= 18 && canvas.w >= 110 {
                let tot = self.active_ante + self.active_pp;
                draw_chip_stack_px(canvas, (bx0 / 2).max(6) as i32, (mid_r * 2) as i32, tot, &format!("{} ₽", fmt_num(tot)));
            }
        }

        // --- PLAYER ZONE + LIVE HAND RANK BADGE & GLOW ---
        let p_lbl = if pp_m > 0 && self.active_pp > 0 && ab_m > 0 {
            format!(" ТВОЯ РУКА · {} · PAIR+ ×{} · АНТЕ-БОНУС ×{} ", p_name, pp_m, ab_m)
        } else if pp_m > 0 && self.active_pp > 0 {
            format!(" ТВОЯ РУКА · {} · PAIR+ ×{} ", p_name, pp_m)
        } else if ab_m > 0 {
            format!(" ТВОЯ РУКА · {} · АНТЕ-БОНУС ×{} ", p_name, ab_m)
        } else {
            format!(" ТВОЯ РУКА · {} ", p_name)
        };
        let p_fg = if p_cat >= 2 { th.gold } else if p_cat == 1 { th.good } else { th.accent };
        let p_bg = lerp_rgb(th.panel, p_fg, 0.20);
        let px = canvas.w.saturating_sub(p_lbl.chars().count() + 2) / 2;
        canvas.put_pill(px, player_lbl_r, &p_lbl, p_fg, p_bg, true);

        let (ps, pstep) = card_row_layout(5, avail_w, cw, gap, 3);
        let span = card_row_span(3, cw, pstep);
        if self.phase == Phase::Decision || p_cat >= 1 {
            let glow_col = if p_cat >= 2 { th.gold } else { th.accent };
            draw_hand_glow(canvas, ps, player_card_r, span, ch, glow_col, if p_cat >= 2 { 0.24 } else { 0.16 });
        }
        let hi = if p_cat >= 2 { Some(th.gold) } else if self.phase == Phase::Decision { Some(th.accent) } else { None };
        for i in 0..3 {
            draw_anim_card(canvas, ps + i * pstep, player_card_r, shoe_col, shoe_row, cw, ch, self.player[i], hi);
        }

        self.particles.render(canvas);

        match self.phase {
            Phase::Decision => {
                let play_lbl = format!("ИГРАТЬ (+{} ₽)", fmt_num(self.active_ante));
                let btns = [
                    ActionBtn::primary("Space / ↑", &play_lbl, th.good),
                    ActionBtn::normal("↓", "ПАС (СБРОСИТЬ)", th.bad),
                ];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Reveal => {
                let btns = [ActionBtn::normal("Space", "ОТКРЫТЬ СРАЗУ", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Result => {
                if self.bankroll < 50 {
                    let btns = [ActionBtn::primary("Space / R", "НОВЫЕ 1 000 ₽", th.gold)];
                    draw_action_buttons(canvas, th, &btns);
                } else {
                    let ante_s = format!("АНТЕ: {} ₽", fmt_num(self.ante));
                    let pp_s = format!("PAIR+: {} ₽", fmt_num(self.pair_plus));
                    let btns = [
                        ActionBtn::primary("Space", "РАЗДАТЬ", th.good),
                        ActionBtn::normal("←/→", &ante_s, th.gold),
                        ActionBtn::normal("↑/↓", &pp_s, th.accent2),
                    ];
                    draw_action_buttons(canvas, th, &btns);
                }
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "THREE CARD POKER",
                    "Быстрый 3-карточный покер против дилера — одно решение за раздачу!",
                    &[
                        ("СТРИТ > ФЛЕШ", th.gold, "В 3-карточном покере Стрит старше Флеша!"),
                        ("PAIR+", th.accent2, "Бонусная ставка платит до 40 к 1 независимо от дилера"),
                    ],
                    &[
                        ("Space / ↑", "Играть (Play) / Раздать"),
                        ("↓", "Пас (Fold)"),
                        ("← / →", "Изменить Анте между раздачами"),
                        ("↑ / ↓", "Настроить бонус Pair+ между раздачами"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: THREE CARD POKER",
                &[
                    "Ты и дилер получаете по 3 карты. Оцени свои карты: Играть или Пас.",
                    "Иерархия (от старшей): Стрит-Флеш > Сет > Стрит > Флеш > Пара > Старшая.",
                    "Дилер квалифицируется от Дамы-старшей и выше. Если слабее — Анте 1:1, Play возврат.",
                    "Pair Plus оплачивается при любой Паре и выше (до 40:1 за Стрит-Флеш).",
                    "Анте-бонус: Стрит (1:1), Сет (4:1), Стрит-Флеш (5:1) платятся всегда!",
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

pub fn create_three_card_poker(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(ThreeCardPokerGame::new(w, h))
}
