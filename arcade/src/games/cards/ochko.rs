//! Очко 21 / Сека — Classic 36-card deck on warm sandstone felt:
//! Valet=2, Dama=3, Korol=4, Ace=11, and Golden Ochko (A+A = instant 2:1 win!).

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{deck_36, draw_chip_stack_px, pick_card_size, Card, Suit};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::mesh_box;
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
    hand_breakdown_lang(cards, Lang::Ru)
}

fn hand_breakdown_lang(cards: &[AnimCard], lang: Lang) -> String {
    let mut parts = Vec::new();
    for ac in cards.iter().filter(|c| !c.face_down) {
        let sym = match (ac.card.rank, lang) {
            (11, Lang::Ru) => "В=2".into(),
            (12, Lang::Ru) => "Д=3".into(),
            (13, Lang::Ru) => "К=4".into(),
            (14, Lang::Ru) => "Т=11".into(),
            (11, Lang::En) => "J=2".into(),
            (12, Lang::En) => "Q=3".into(),
            (13, Lang::En) => "K=4".into(),
            (14, Lang::En) => "A=11".into(),
            (r, _) => format!("{}", r),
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
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    banner_title_en: String,
    banner_sub_en: String,
    banner_col: Rgb,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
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
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            banner_title_en: String::new(),
            banner_sub_en: String::new(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
        self.banner_title_en.clear();
        self.banner_sub_en.clear();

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
                self.banner_title_en = "─ PUSH · DOUBLE GOLDEN OCHKO!".into();
                self.banner_sub_en = "Rare double A+A — stake returned".into();
                self.banner_col = self.theme.accent2;
                sfx.play(SfxKind::Chip);
            } else {
                let profit = self.bet * 2;
                self.bankroll += self.bet + profit;
                self.streak += 1;
                self.best_bank = self.best_bank.max(self.bankroll);
                self.banner_title = format!("★ ЗОЛОТОЕ ОЧКО (Т+Т)! +{} ₽", fmt_num(profit));
                self.banner_sub = "Два туза с раздачи — мгновенная победа 2 к 1!".into();
                self.banner_title_en = format!("★ GOLDEN OCHKO (A+A)! +{}", fmt_num(profit));
                self.banner_sub_en = "Two Aces dealt — instant 2:1 victory!".into();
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
                self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 34, self.theme.gold);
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
            self.banner_title_en = format!("✕ BUST ({}) · -{}", sum, fmt_num(self.bet));
            self.banner_sub_en = if self.bankroll < 25 {
                "Out of chips — press [Space] or [R] for fresh 1,000".into()
            } else {
                "Hand exceeded 21 points".into()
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
            self.banner_title_en = format!("✕ BANKER GOLDEN OCHKO · -{}", fmt_num(self.bet));
            self.banner_sub_en = "Banker revealed two Aces".into();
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
            self.banner_title_en = if psum == 21 {
                format!("★ OCHKO (21)! +{}", fmt_num(bonus))
            } else {
                format!("✓ YOU WIN! +{}", fmt_num(bonus))
            };
            self.banner_sub_en = if dsum > 21 {
                format!("Banker busted ({}) · You {}", dsum, psum)
            } else {
                format!("You: {}  vs  Banker: {}", psum, dsum)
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 26, self.theme.gold);
            sfx.play(SfxKind::Win);
        } else if psum == dsum {
            self.bankroll += self.bet;
            self.banner_title = "─ НИЧЬЯ · СТАВКА ВОЗВРАЩЕНА".into();
            self.banner_sub = format!("Ровно {} на {}", psum, dsum);
            self.banner_title_en = "─ PUSH · STAKE RETURNED".into();
            self.banner_sub_en = format!("Tied at {} vs {}", psum, dsum);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            self.streak = 0;
            self.banner_title = format!("✕ БАНКОМЁТ ВЫИГРАЛ · -{} ₽", fmt_num(self.bet));
            self.banner_sub = format!("Банкомёт: {}  против твоих {}", dsum, psum);
            self.banner_title_en = format!("✕ BANKER WINS · -{}", fmt_num(self.bet));
            self.banner_sub_en = format!("Banker {}  vs  your {}", dsum, psum);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
            self.banner_sub_en = "Out of chips — press [Space] or [R] for fresh 1,000".into();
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
            HitAction::Custom(2) => self.start_dealer(sfx),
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        // Atmospheric Soviet/noir green-baize Table3D
        setup_card_table(
            scene,
            th,
            rgb(24, 62, 40),
            rgb(98, 64, 36),
            rgb(255, 198, 104),
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );
        emit_table_arc_trim(scene, 0.25, 5.2, 2.2, rgb(216, 178, 92));

        // Vintage brass desk lamp at top-left casting warm amber noir pool
        let lamp_base_pos = Vec3::new(-4.8, 0.0, -2.8);
        let warm_flick = 0.94 + 0.06 * (self.t * 4.1).sin();
        scene.add_shadow(ShadowCaster {
            pos: lamp_base_pos,
            radius: 0.72,
            height: 1.5,
        });
        let base = mesh_box(0.85, 0.24, 0.85, 3, rgb(172, 134, 64), MaterialRamp::Metal, 0.14);
        scene.emit_mesh(&base, Vec3::new(lamp_base_pos.x, 0.12, lamp_base_pos.z), 0.2, 1.0, 0.82, None);
        let stem = mesh_box(0.20, 1.25, 0.20, 2, rgb(198, 158, 76), MaterialRamp::Metal, 0.18);
        scene.emit_mesh(&stem, Vec3::new(lamp_base_pos.x, 0.75, lamp_base_pos.z), 0.0, 1.0, 0.78, None);
        let shade = mesh_box(1.15, 0.44, 0.76, 3, rgb(42, 118, 72), MaterialRamp::Cloth, 0.32);
        scene.emit_mesh(&shade, Vec3::new(lamp_base_pos.x + 0.25, 1.48, lamp_base_pos.z + 0.15), -0.3, 1.0, 0.84, None);
        scene.add_light(PointLight {
            pos: Vec3::new(lamp_base_pos.x + 0.5, 1.8, lamp_base_pos.z + 0.5),
            color: rgb(255, 202, 108),
            radius: 9.0,
            intensity: 1.55 * warm_flick,
        });
        scene.emit_world_glow(
            Vec3::new(lamp_base_pos.x + 0.4, 1.2, lamp_base_pos.z + 0.3),
            2.8,
            rgb(255, 196, 98),
            0.26 * warm_flick,
        );

        // 36-card deck shoe + brass/wood bet & bankroll chips
        emit_card_shoe(
            scene,
            Vec3::new(5.1, 0.0, -2.9),
            -0.36,
            rgb(94, 56, 30),
            rgb(232, 188, 92),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(0.0, 0.0, -0.1),
            self.bet,
            rgb(236, 182, 82),
            rgb(198, 78, 66),
        );
        emit_chip_cluster(
            scene,
            Vec3::new(-4.8, 0.0, 2.5),
            self.bankroll,
            rgb(218, 168, 74),
            rgb(88, 178, 128),
        );
        emit_ambient_motes(scene, self.t, 16, 5.4, 3.3, rgb(255, 212, 122));
        self.particles3d.render(scene);

        // Top HUD bar
        CardHud::top_bar(
            scene,
            th,
            tr(lang, "♦ ОЧКО 21 (36 КАРТ)", "♦ OCHKO 21 (36-CARD)"),
            format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "БАНК", "BANK"),
                fmt_num(self.bankroll),
                tr(lang, "СТАВКА", "BET"),
                fmt_num(self.bet),
                tr(lang, "СЕРИЯ", "STREAK"),
                self.streak
            ),
            format!(
                "{}: {}  ·  {}: {}",
                tr(lang, "КОЛОДА", "DECK"),
                self.deck.len(),
                tr(lang, "РЕКОРД", "BEST"),
                fmt_num(self.best_bank)
            ),
        );

        // Card values legend strip
        emit_hud_pill(
            scene,
            0.5,
            0.104,
            0.78,
            0.036,
            tr(
                lang,
                "В=2 · Д=3 · К=4 · Т=11  │  Т+Т = ЗОЛОТОЕ ОЧКО (2:1)  │  НАТ. 21 = 3:2",
                "J=2 · Q=3 · K=4 · A=11  │  A+A = GOLDEN OCHKO (2:1)  │  NAT. 21 = 3:2",
            ),
            rgb(246, 212, 122),
            rgb(20, 32, 24),
            Some(rgb(102, 134, 96)),
            false,
        );

        // Banker (Dealer) zone
        let d_hidden = self.dealer.iter().any(|c| c.face_down);
        let dsum = hand_sum(&self.dealer);
        let d_lbl = if d_hidden {
            format!("{} · {} + ?", tr(lang, "БАНКОМЁТ", "BANKER"), dsum)
        } else if is_golden_ochko(&self.dealer) {
            tr(lang, "БАНКОМЁТ · ★ ЗОЛОТОЕ ОЧКО (Т+Т)!", "BANKER · ★ GOLDEN OCHKO (A+A)!").to_string()
        } else if dsum > 21 {
            format!("{} · ✕ {} ({})", tr(lang, "БАНКОМЁТ", "BANKER"), tr(lang, "ПЕРЕБОР", "BUST"), dsum)
        } else {
            format!("{} · {}", tr(lang, "БАНКОМЁТ", "BANKER"), dsum)
        };
        emit_hud_pill(
            scene,
            0.5,
            0.152,
            0.40,
            0.040,
            d_lbl,
            if !d_hidden && dsum > 21 { th.good } else { th.text },
            th.panel,
            Some(th.border),
            true,
        );
        emit_card_row_hud(
            scene,
            &self.dealer,
            0.16,
            0.68,
            0.184,
            0.094,
            0.20,
            0.018,
            |_| false,
            |_| None,
        );

        // Center Banner / Banker Status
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
            emit_hud_banner(scene, th, 0.455, bt, bs, self.banner_col);
        } else if self.phase == Phase::DealerTurn {
            emit_hud_pill(
                scene,
                0.5,
                0.455,
                0.32,
                0.046,
                tr(lang, "Банкомёт тянет карту...", "Banker is drawing..."),
                th.gold,
                th.panel,
                Some(th.gold),
                true,
            );
        }

        // Player zone
        let psum = hand_sum(&self.player);
        let p_gold = is_golden_ochko(&self.player);
        let brk = hand_breakdown_lang(&self.player, lang);
        let p_lbl = if p_gold {
            tr(lang, "★ ЗОЛОТОЕ ОЧКО (Т+Т = 2:1!)", "★ GOLDEN OCHKO (A+A = 2:1!)").to_string()
        } else if psum > 21 {
            format!("✕ {} ({}) [{}]", tr(lang, "ПЕРЕБОР", "BUST"), psum, brk)
        } else if psum == 21 {
            format!("★ {} 21! [{}]", tr(lang, "ОЧКО", "OCHKO"), brk)
        } else {
            format!("{} · {} / 21 [{}]", tr(lang, "ТВОИ КАРТЫ", "YOUR HAND"), psum, brk)
        };
        let p_col = if p_gold || psum == 21 {
            th.gold
        } else if psum > 21 {
            th.bad
        } else {
            th.accent
        };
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
        let can_hit = self.phase == Phase::PlayerTurn;
        emit_card_row_hud(
            scene,
            &self.player,
            0.12,
            0.76,
            0.602,
            0.098,
            0.22,
            0.018,
            |_| can_hit || p_gold || psum == 21,
            |_| if can_hit { Some(HitAction::Custom(1)) } else { None },
        );

        // Bottom controls
        match self.phase {
            Phase::PlayerTurn => {
                let btns = vec![
                    (tr(lang, "ЕЩЁ [Space]", "HIT [Space]").to_string(), HitAction::Custom(1), th.good, true),
                    (tr(lang, "ХВАТИТ [↓]", "STAND [↓]").to_string(), HitAction::Custom(2), th.accent, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::DealerTurn => {
                emit_button_row(
                    scene,
                    0.895,
                    0.074,
                    &[(
                        tr(lang, "УСКОРИТЬ [Space]", "SPEED UP [Space]").to_string(),
                        HitAction::Key(Key::Space),
                        th.muted,
                        false,
                    )],
                );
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
                    tr(lang, "♦ ОЧКО 21 (36 КАРТ)", "♦ OCHKO 21 (36-CARD)"),
                    tr(
                        lang,
                        "Классическое русское Очко на колоде из 36 карт!",
                        "Classic 36-card Ochko 21 with Two-Ace Golden Point!",
                    ),
                    &[
                        ("Space / Click", tr(lang, "Ещё карту / Раздать", "Hit / Deal")),
                        ("↓ / Click", tr(lang, "Хватит — ход банкомёта", "Stand — banker draws")),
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
                tr(lang, "ПРАВИЛА: ОЧКО 21 (36 КАРТ)", "RULES: OCHKO 21 (36-CARD)"),
                &[
                    tr(lang, "Колода из 36 карт (от 6 до Туза).", "36-card deck from 6 through Ace."),
                    tr(lang, "Валет = 2, Дама = 3, Король = 4, Туз = 11, 6–10 = номинал.", "Jack = 2, Queen = 3, King = 4, Ace = 11, 6–10 = face value."),
                    tr(lang, "Золотое Очко (Т+Т с раздачи) — мгновенная победа 2 к 1!", "Golden Ochko (A+A dealt) wins immediately at 2:1!"),
                    tr(lang, "Натуральные 21 с 2 карт оплачиваются 3 к 2. Банкомёт до 17.", "Natural 21 on 2 cards pays 3:2. Banker hits below 17."),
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
