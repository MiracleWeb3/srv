//! Three Card Poker — Fast 3-card showdown vs Dealer on deep burgundy velvet felt:
//! Authentic Straight > Flush rules, Dealer Q-high qualification, Ante Bonus & Pair Plus!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::lighting::Vec3;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::AsciiScene;
use crate::engine::sprite::ParticlePool;
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, clamp_bet_to_bank, describe_3_card_lang, draw_anim_card,
    draw_beveled_box_hd, draw_felt_backdrop, draw_hand_glow, draw_result_banner, draw_shoe,
    draw_table_arc_hd, emit_ambient_motes, emit_button_row, emit_card_row_hud, emit_card_shoe,
    emit_chip_cluster, emit_help_modal, emit_hud_banner, emit_hud_pill, emit_start_modal,
    emit_table_arc_trim, eval_3_card, felt_colors, handle_zoom_key, play_bottom_row,
    setup_card_table, step_bet, step_cam_zoom, AnimCard, FeltStyle,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    banner_title_en: String,
    banner_sub_en: String,
    banner_col: Rgb,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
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
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            banner_title_en: String::new(),
            banner_sub_en: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
        self.banner_title_en.clear();
        self.banner_sub_en.clear();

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
        self.banner_title_en = format!("✕ FOLDED · -{}", fmt_num(lost));
        self.banner_sub_en = "Ante and Pair+ stakes forfeited".into();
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

        let p_name_en = describe_3_card_lang(p_cat, p_tb, Lang::En);
        let d_name_en = describe_3_card_lang(d_cat, d_tb, Lang::En);

        // Main Ante + Play resolution
        let (outcome_tag, outcome_tag_en) = if !d_qualifies {
            // Dealer fails to qualify: Ante pays 1:1, Play pushes
            returned += self.active_ante * 3;
            ("ДИЛЕР НЕ ИГРАЕТ (НЕТ ДАМЫ)", "DEALER NO QUALIFY (<Q)")
        } else if (p_cat, p_tb) > (d_cat, d_tb) {
            returned += self.active_ante * 4;
            ("ПОБЕДА!", "YOU WIN!")
        } else if (p_cat, p_tb) == (d_cat, d_tb) {
            returned += self.active_ante * 2;
            ("НИЧЬЯ", "PUSH")
        } else {
            ("ДИЛЕР СТАРШЕ", "DEALER WINS")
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
            self.banner_title_en = format!("✓ {} +{}", outcome_tag_en, fmt_num(net));
            self.banner_sub_en = if pp_win > 0 {
                format!("{} (Pair+ +{})  vs  {}", p_name_en, fmt_num(pp_win), d_name_en)
            } else {
                format!("You: {}  vs  Dealer: {}", p_name_en, d_name_en)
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 26, self.theme.gold);
            sfx.play(SfxKind::Win);
        } else if net == 0 {
            self.banner_title = format!("─ {} · ВОЗВРАТ", outcome_tag);
            self.banner_sub = format!("Ты: {}  против  Дилера: {}", p_name, d_name);
            self.banner_title_en = format!("─ {} · PUSH", outcome_tag_en);
            self.banner_sub_en = format!("You: {}  vs  Dealer: {}", p_name_en, d_name_en);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.banner_title = format!("✕ {} · -{} ₽", outcome_tag, fmt_num(-net));
            self.banner_sub = format!("Дилер: {}  против твоих: {}", d_name, p_name);
            self.banner_title_en = format!("✕ {} · -{}", outcome_tag_en, fmt_num(-net));
            self.banner_sub_en = format!("Dealer: {}  vs  You: {}", d_name_en, p_name_en);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 50 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
            self.banner_sub_en = "Out of chips — press [Space] or [R] for fresh 1,000".into();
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => self.play_hand(sfx),
            HitAction::Custom(2) => self.fold_hand(sfx),
            HitAction::Custom(10) => {
                self.ante = step_bet(self.ante, -1, (self.bankroll / 2).max(25));
                sfx.play(SfxKind::Chip);
            }
            HitAction::Custom(11) => {
                self.ante = step_bet(self.ante, 1, (self.bankroll / 2).max(25));
                sfx.play(SfxKind::Chip);
            }
            HitAction::Custom(12) => {
                self.step_pair_plus(-1);
                sfx.play(SfxKind::Chip);
            }
            HitAction::Custom(13) => {
                self.step_pair_plus(1);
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        // Sleek burgundy-velvet casino 3D table
        setup_card_table(
            scene,
            th,
            rgb(64, 22, 42),
            rgb(148, 86, 62),
            rgb(252, 206, 134),
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );
        emit_table_arc_trim(scene, 0.2, 5.4, 2.3, rgb(244, 198, 114));
        emit_card_shoe(
            scene,
            Vec3::new(5.2, 0.0, -2.9),
            -0.36,
            rgb(96, 44, 48),
            rgb(246, 204, 112),
        );

        // 3D Ante, Play, Pair Plus, and Bankroll chip stacks
        emit_chip_cluster(
            scene,
            Vec3::new(-2.0, 0.0, 0.1),
            self.active_ante,
            rgb(244, 202, 98),
            rgb(236, 118, 148),
        );
        if self.phase == Phase::Reveal || self.phase == Phase::Result {
            emit_chip_cluster(
                scene,
                Vec3::new(0.0, 0.0, 0.35),
                self.active_ante,
                rgb(104, 218, 158),
                rgb(244, 202, 98),
            );
        }
        if self.active_pp > 0 {
            emit_chip_cluster(
                scene,
                Vec3::new(2.0, 0.0, 0.1),
                self.active_pp,
                rgb(112, 208, 242),
                rgb(218, 128, 242),
            );
            scene.emit_world_glow(Vec3::new(2.0, 0.25, 0.1), 1.6, th.accent2, 0.16);
        }
        emit_chip_cluster(
            scene,
            Vec3::new(-5.0, 0.0, 2.5),
            self.bankroll,
            rgb(228, 88, 118),
            rgb(242, 204, 108),
        );
        emit_ambient_motes(scene, self.t, 16, 5.4, 3.3, rgb(252, 212, 142));
        self.particles3d.render(scene);

        // Top HUD bar
        CardHud::top_bar(
            scene,
            th,
            tr(lang, "♠ 3-КАРТОЧНЫЙ ПОКЕР", "♠ THREE CARD POKER"),
            format!(
                "{}: {}  ·  {}: {}  ·  PAIR+: {}",
                tr(lang, "БАНК", "BANK"),
                fmt_num(self.bankroll),
                tr(lang, "АНТЕ", "ANTE"),
                fmt_num(self.ante),
                fmt_num(self.pair_plus)
            ),
            format!("{}: {}", tr(lang, "РЕКОРД", "BEST"), fmt_num(self.best_bank)),
        );

        // Pair+ reference pill
        emit_hud_pill(
            scene,
            0.5,
            0.104,
            0.84,
            0.036,
            tr(
                lang,
                "PAIR+: СФ 40:1 · Сет 30:1 · Стрит 6:1 · Флеш 3:1 · Пара 1:1  │  Дилер играет от Q+",
                "PAIR+: SF 40:1 · Trips 30:1 · Str 6:1 · Flush 3:1 · Pair 1:1  │  Dealer qualifies Q+",
            ),
            lerp_rgb(th.text, th.gold, 0.45),
            rgb(28, 14, 24),
            Some(rgb(114, 72, 92)),
            false,
        );

        // Dealer badge & 3 cards
        let d_open = self.dealer.iter().all(|c| !c.face_down);
        let (d_lbl, d_col) = if d_open {
            let d_raw = [self.dealer[0].card, self.dealer[1].card, self.dealer[2].card];
            let (d_cat, d_tb, _) = eval_3_card(&d_raw);
            let d_name = describe_3_card_lang(d_cat, d_tb, lang);
            let d_qual = d_cat >= 1 || d_tb[0] >= 12;
            if d_qual {
                (
                    format!("{} · {} · ✓ Q+", tr(lang, "ДИЛЕР", "DEALER"), d_name),
                    th.text,
                )
            } else {
                (
                    format!("{} · {} · ✕ <Q", tr(lang, "ДИЛЕР", "DEALER"), d_name),
                    th.gold,
                )
            }
        } else {
            (
                tr(lang, "ДИЛЕР · КВАЛИФИКАЦИЯ ОТ ДАМЫ (Q+)", "DEALER · QUALIFIES WITH Q-HIGH+").to_string(),
                th.text,
            )
        };
        emit_hud_pill(scene, 0.5, 0.152, 0.46, 0.040, d_lbl, d_col, th.panel, Some(th.border), true);
        emit_card_row_hud(
            scene,
            &self.dealer,
            0.22,
            0.56,
            0.184,
            0.098,
            0.20,
            0.022,
            |_| false,
            |_| None,
        );

        // Evaluate Player hand
        let p_raw = [self.player[0].card, self.player[1].card, self.player[2].card];
        let (p_cat, p_tb, _) = eval_3_card(&p_raw);
        let p_name = describe_3_card_lang(p_cat, p_tb, lang);
        let pp_m = pair_plus_mult(p_cat);
        let ab_m = ante_bonus_mult(p_cat);

        // Center Banner or Stakes summary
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
            emit_hud_banner(scene, th, 0.455, bt, bs, self.banner_col);
        } else {
            emit_hud_pill(
                scene,
                0.5,
                0.455,
                0.56,
                0.048,
                format!(
                    "{}: {}   ·   PLAY: {}   ·   PAIR+: {}",
                    tr(lang, "АНТЕ", "ANTE"),
                    fmt_num(self.active_ante),
                    fmt_num(self.active_ante),
                    fmt_num(self.active_pp)
                ),
                th.gold,
                rgb(32, 14, 24),
                Some(rgb(168, 122, 86)),
                true,
            );
        }

        // Player badge & 3 clickable cards
        let mut p_lbl = format!("{} · {}", tr(lang, "ТВОЯ РУКА", "YOUR HAND"), p_name);
        if pp_m > 0 && self.active_pp > 0 {
            p_lbl.push_str(&format!(" · PAIR+ ×{}", pp_m));
        }
        if ab_m > 0 {
            p_lbl.push_str(&format!(" · {} ×{}", tr(lang, "БОНУС", "BONUS"), ab_m));
        }
        let p_col = if p_cat >= 2 { th.gold } else if p_cat == 1 { th.good } else { th.accent };
        emit_hud_pill(
            scene,
            0.5,
            0.562,
            0.50,
            0.042,
            p_lbl,
            p_col,
            lerp_rgb(th.panel, p_col, 0.18),
            Some(p_col),
            true,
        );
        let in_dec = self.phase == Phase::Decision;
        emit_card_row_hud(
            scene,
            &self.player,
            0.20,
            0.60,
            0.602,
            0.104,
            0.22,
            0.024,
            |_| in_dec || p_cat >= 1,
            |_| if in_dec { Some(HitAction::Custom(1)) } else { None },
        );

        // Bottom controls
        match self.phase {
            Phase::Decision => {
                let btns = vec![
                    (
                        format!("{} (+{}) [Space]", tr(lang, "ИГРАТЬ", "PLAY"), fmt_num(self.active_ante)),
                        HitAction::Custom(1),
                        th.good,
                        true,
                    ),
                    (tr(lang, "ПАС [↓]", "FOLD [↓]").to_string(), HitAction::Custom(2), th.bad, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Reveal => {
                emit_button_row(
                    scene,
                    0.895,
                    0.074,
                    &[(
                        tr(lang, "ОТКРЫТЬ СРАЗУ [Space]", "REVEAL [Space]").to_string(),
                        HitAction::Key(Key::Space),
                        th.muted,
                        false,
                    )],
                );
            }
            Phase::Result => {
                let deal_lbl = if self.bankroll < 50 {
                    tr(lang, "НОВЫЕ 1 000 [Space]", "FRESH 1,000 [Space]").to_string()
                } else {
                    tr(lang, "РАЗДАТЬ [Space]", "DEAL [Space]").to_string()
                };
                let btns = vec![
                    (tr(lang, "АНТЕ −", "ANTE −").to_string(), HitAction::Custom(10), th.accent, false),
                    (tr(lang, "АНТЕ +", "ANTE +").to_string(), HitAction::Custom(11), th.gold, false),
                    (deal_lbl, HitAction::Key(Key::Space), th.good, true),
                    ("PAIR+ −".to_string(), HitAction::Custom(12), th.muted, false),
                    ("PAIR+ +".to_string(), HitAction::Custom(13), th.accent2, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Start => {
                emit_start_modal(
                    scene,
                    th,
                    lang,
                    tr(lang, "♠ 3-КАРТОЧНЫЙ ПОКЕР", "♠ THREE CARD POKER"),
                    tr(
                        lang,
                        "Быстрый 3-карточный покер против дилера — Стрит старше Флеша!",
                        "Fast 3-card showdown vs Dealer — Straight beats Flush!",
                    ),
                    &[
                        ("Space / Click", tr(lang, "Играть (Play) / Раздать", "Play / Deal")),
                        ("↓ / Click", tr(lang, "Пас (Fold)", "Fold")),
                        ("←→ / ↑↓", tr(lang, "Анте / Pair+ ставки", "Ante / Pair+ stakes")),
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
                tr(lang, "ПРАВИЛА: THREE CARD POKER", "RULES: THREE CARD POKER"),
                &[
                    tr(lang, "Старшинство: Стрит-Флеш > Сет > Стрит > Флеш > Пара > Старшая.", "Hand order: Straight Flush > Trips > Straight > Flush > Pair > High."),
                    tr(lang, "Дилер квалифицируется с Дамой-старшей (Q+).", "Dealer qualifies with Queen-high or better."),
                    tr(lang, "Если дилер не играет — Анте 1:1, ставка Play возвращается.", "If dealer fails to qualify: Ante pays 1:1, Play pushes."),
                    tr(lang, "Pair Plus платит до 40:1 независимо от дилера!", "Pair Plus pays up to 40:1 regardless of dealer hand!"),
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
