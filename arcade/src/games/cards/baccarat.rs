//! Baccarat VIP (Punto Banco) — Official 3rd-card drawing tableau, huge side-by-side
//! Player vs Banker zones, sequential card reveal, clean bead-road history strip, and clear Russian buttons.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::kits::{draw_chip_stack_px, pick_card_size, standard_deck, Card, Suit};
use crate::engine::lighting::{MaterialRamp, PointLight, Vec3};
use crate::engine::mesh3d::mesh_box;
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudBox};
use crate::engine::sprite::ParticlePool;
use crate::engine::ui::{
    draw_action_buttons, draw_help_card, draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{
    card_row_layout, card_row_span, clamp_bet_to_bank, draw_anim_card, draw_beveled_box_hd,
    draw_card_slot, draw_felt_backdrop, draw_hand_glow, draw_result_banner, draw_shoe,
    emit_ambient_motes, emit_button_row, emit_card_row_hud, emit_card_shoe, emit_chip_cluster,
    emit_help_modal, emit_hud_banner, emit_hud_pill, emit_start_modal, emit_table_arc_trim,
    felt_colors, handle_zoom_key, play_bottom_row, setup_card_table, step_bet, step_cam_zoom,
    AnimCard, FeltStyle,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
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

    fn label_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.label_ru(),
            Lang::En => match self {
                BetSide::Player => "PLAYER (1:1)",
                BetSide::Banker => "BANKER (0.95:1)",
                BetSide::Tie => "TIE (8:1)",
            },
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
    lang: Lang,
    cam_zoom: f32,
    target_zoom: f32,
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
    banner_title_en: String,
    banner_sub_en: String,
    banner_col: Rgb,
    ever_played: bool,
    show_help: bool,
    t: f32,
    particles: ParticlePool,
    particles3d: ParticlePool3D,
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
            lang: Lang::Ru,
            cam_zoom: 1.0,
            target_zoom: 1.0,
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
            history: vec![
                BetSide::Player,
                BetSide::Banker,
                BetSide::Banker,
                BetSide::Player,
                BetSide::Tie,
                BetSide::Player,
                BetSide::Banker,
                BetSide::Player,
            ],
            banner_title: String::new(),
            banner_sub: String::new(),
            banner_title_en: String::new(),
            banner_sub_en: String::new(),
            banner_col: th.gold,
            ever_played: false,
            show_help: false,
            t: 0.0,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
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
        self.banner_title_en.clear();
        self.banner_sub_en.clear();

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
        if self.history.len() > 36 {
            self.history.remove(0);
        }

        let natural = self.player_cards.len() == 2
            && self.banker_cards.len() == 2
            && (p_tot >= 8 || b_tot >= 8);
        let nat_tag = if natural { " · НАТУРАЛЬНАЯ!" } else { "" };
        let nat_tag_en = if natural { " · NATURAL!" } else { "" };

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
            self.banner_title_en = format!("✓ YOU WIN! +{}{}", fmt_num(profit), nat_tag_en);
            self.banner_sub_en = format!("Player: {}  vs  Banker: {}", p_tot, b_tot);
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.5, 0.2), 26, self.theme.gold);
            sfx.play(SfxKind::Win);
        } else if winner == BetSide::Tie && self.active_side != BetSide::Tie {
            self.bankroll += self.active_bet;
            self.banner_title = "─ НИЧЬЯ · СТАВКА ВОЗВРАЩЕНА".into();
            self.banner_sub = format!("Обе стороны набрали по {}", p_tot);
            self.banner_title_en = "─ TIE · STAKE RETURNED".into();
            self.banner_sub_en = format!("Both sides scored {}", p_tot);
            self.banner_col = self.theme.accent2;
            sfx.play(SfxKind::Chip);
        } else {
            let w_ru = match winner {
                BetSide::Player => "ПОБЕДИЛ ИГРОК",
                BetSide::Banker => "ПОБЕДИЛ БАНКИР",
                BetSide::Tie => "НИЧЬЯ",
            };
            let w_en = match winner {
                BetSide::Player => "PLAYER WINS",
                BetSide::Banker => "BANKER WINS",
                BetSide::Tie => "TIE",
            };
            self.banner_title = format!("✕ {} · -{} ₽", w_ru, fmt_num(self.active_bet));
            self.banner_sub = format!("Игрок: {}  против  Банкира: {}", p_tot, b_tot);
            self.banner_title_en = format!("✕ {} · -{}", w_en, fmt_num(self.active_bet));
            self.banner_sub_en = format!("Player: {}  vs  Banker: {}", p_tot, b_tot);
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
        }

        if self.bankroll < 25 {
            self.banner_sub = "Банк пуст — жми [Space] или [R] за новыми 1 000 ₽".into();
            self.banner_sub_en = "Out of chips — press [Space] or [R] for fresh 1,000".into();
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => {
                self.selected_side = BetSide::Player;
                sfx.play(SfxKind::Select);
            }
            HitAction::Custom(2) => {
                self.selected_side = BetSide::Banker;
                sfx.play(SfxKind::Select);
            }
            HitAction::Custom(3) => {
                self.selected_side = BetSide::Tie;
                sfx.play(SfxKind::Select);
            }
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
        step_cam_zoom(&mut self.cam_zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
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

        let p_col = rgb(92, 188, 246);
        let b_col = rgb(236, 92, 108);
        let t_col = rgb(248, 210, 92);

        // --- BIG 3D BEAD ROAD / BIG ROAD HISTORY BOARD (with Phong `fill_sphere_hd` beads!) ---
        let p_cnt = self.history.iter().filter(|&&h| h == BetSide::Player).count();
        let b_cnt = self.history.iter().filter(|&&h| h == BetSide::Banker).count();
        let t_cnt = self.history.iter().filter(|&&h| h == BetSide::Tie).count();

        let big_road_mode = canvas.h >= 34 && canvas.w >= 96;
        let top_y: usize;
        if big_road_mode {
            let bw = (canvas.w.saturating_sub(34)).clamp(58, 128);
            let bh = 7usize; // 14 HD rows -> header + 3 rows of 3D spheres
            let bx = canvas.w.saturating_sub(bw) / 2;
            let by = 2usize;

            let bhx = (bx * 2) as i32;
            let bhy = (by * 2) as i32;
            let bhw = (bw * 2) as i32;
            let bhh = (bh * 2) as i32;
            draw_beveled_box_hd(
                canvas,
                bhx,
                bhy,
                bhw,
                bhh,
                rgb(16, 26, 24),
                rgb(9, 15, 14),
                rgb(192, 162, 88),
                rgb(54, 46, 28),
                None,
            );
            // Header tally inside Bead Road board
            let hdr = format!(
                "ТАБЛО ДОРОГ (BEAD + BIG ROAD)   ● ИГРОК: {}   ● БАНКИР: {}   ● НИЧЬЯ: {}",
                p_cnt, b_cnt, t_cnt
            );
            canvas.put_text_centered(bx + 2, bw - 4, by, &hdr, th.gold, None, true);

            // Split board into left Bead Road (grid of 3 rows) and right Big Road (streak columns)
            let split_x = bhx + bhw / 2;
            canvas.fill_rect_hd(split_x, bhy + 3, 1, bhh - 5, rgb(64, 86, 76));

            let grid_y0 = bhy + 4;
            let bead_cols = (((split_x - bhx - 8) / 8) as usize).clamp(4, 14);
            let bead_rows = 3usize;
            // Subtle Bead Road grid cells
            for r in 0..bead_rows {
                for c in 0..bead_cols {
                    let gx = bhx + 4 + (c as i32) * 8;
                    let gy = grid_y0 + (r as i32) * 3;
                    canvas.stroke_rect_hd(gx, gy, 8, 3, rgb(28, 44, 40));
                }
            }
            let max_beads = bead_cols * bead_rows;
            let start_i = self.history.len().saturating_sub(max_beads);
            for (idx, &side) in self.history[start_i..].iter().enumerate() {
                let col = idx / bead_rows;
                let row = idx % bead_rows;
                let cx = bhx + 8 + (col as i32) * 8;
                let cy = grid_y0 + 1 + (row as i32) * 3;
                let (base, spec, rim) = match side {
                    BetSide::Player => (p_col, rgb(230, 248, 255), rgb(34, 84, 148)),
                    BetSide::Banker => (b_col, rgb(255, 224, 228), rgb(138, 32, 46)),
                    BetSide::Tie => (t_col, rgb(255, 252, 214), rgb(164, 114, 30)),
                };
                canvas.fill_sphere_hd(cx, cy, 1.35, base, spec, rim, None);
            }

            // Right half: Authentic Big Road streak columns!
            let br_x0 = split_x + 4;
            let br_cols = (((bhx + bhw - br_x0 - 4) / 8) as usize).clamp(4, 14);
            for r in 0..bead_rows {
                for c in 0..br_cols {
                    let gx = br_x0 + (c as i32) * 8;
                    let gy = grid_y0 + (r as i32) * 3;
                    canvas.stroke_rect_hd(gx, gy, 8, 3, rgb(28, 44, 40));
                }
            }
            let mut streak_cols: Vec<(BetSide, usize, bool)> = Vec::new(); // (side, count, had_tie)
            for &h in &self.history {
                match h {
                    BetSide::Tie => {
                        if let Some(last) = streak_cols.last_mut() {
                            last.2 = true;
                        }
                    }
                    side => {
                        if let Some(last) = streak_cols.last_mut() {
                            if last.0 == side {
                                last.1 += 1;
                                continue;
                            }
                        }
                        streak_cols.push((side, 1, false));
                    }
                }
            }
            let s_start = streak_cols.len().saturating_sub(br_cols);
            for (ci, &(side, cnt, had_tie)) in streak_cols[s_start..].iter().enumerate() {
                let (base, spec, rim) = match side {
                    BetSide::Player => (p_col, rgb(230, 248, 255), rgb(34, 84, 148)),
                    _ => (b_col, rgb(255, 224, 228), rgb(138, 32, 46)),
                };
                for k in 0..cnt.min(bead_rows) {
                    let cx = br_x0 + 4 + (ci as i32) * 8;
                    let cy = grid_y0 + 1 + (k as i32) * 3;
                    canvas.fill_sphere_hd(cx, cy, 1.35, base, spec, rim, None);
                    if had_tie && k + 1 == cnt.min(bead_rows) {
                        canvas.set_hd(cx, cy, t_col);
                        canvas.set_hd(cx + 1, cy, t_col);
                    }
                }
            }

            top_y = by + bh + 1;
        } else {
            // Compact HD Bead Road strip with 3D mini spheres on smaller terminals
            let hist_r = 2usize;
            if !self.history.is_empty() && canvas.w >= 58 {
                let lbl = format!("ДОРОГА (И:{} Б:{} Н:{}):", p_cnt, b_cnt, t_cnt);
                let max_show = ((canvas.w.saturating_sub(lbl.chars().count() + 8)) / 3).min(self.history.len());
                let total_w = lbl.chars().count() + 2 + max_show * 3;
                let hx0 = canvas.w.saturating_sub(total_w) / 2;
                canvas.put_text(hx0, hist_r, &lbl, th.muted, None, false);
                let start_i = self.history.len().saturating_sub(max_show);
                let cy = (hist_r * 2 + 1) as i32;
                for (i, &side) in self.history[start_i..].iter().enumerate() {
                    let cx = ((hx0 + lbl.chars().count() + 2 + i * 3) * 2 + 1) as i32;
                    let (base, spec, rim) = match side {
                        BetSide::Player => (p_col, rgb(230, 248, 255), rgb(34, 84, 148)),
                        BetSide::Banker => (b_col, rgb(255, 224, 228), rgb(138, 32, 46)),
                        BetSide::Tie => (t_col, rgb(255, 252, 214), rgb(164, 114, 30)),
                    };
                    canvas.fill_sphere_hd(cx, cy, 1.15, base, spec, rim, None);
                }
            }
            top_y = 4usize;
        }

        let bot_y = play_bottom_row(canvas.h);
        let avail_h = bot_y.saturating_sub(top_y);
        let half_w = (canvas.w.saturating_sub(10)) / 2;
        let shoe_col = canvas.w.saturating_sub(14);
        let shoe_row = 3usize;

        // Reserve 5 rows at bottom of felt for the 3 clean betting boxes (ИГРОК / БАНКИР / НИЧЬЯ)
        let bet_box_h = if avail_h >= 22 { 5 } else { 3 };
        let cards_zone_h = avail_h.saturating_sub(bet_box_h + 6).max(6);
        let (cw, ch) = pick_card_size(half_w.saturating_sub(6), cards_zone_h, 3);
        let gap = if cw >= 15 { 3 } else if cw >= 11 { 2 } else { 1 };

        let card_r = top_y + 2;
        let p_tot = bac_total(&self.player_cards);
        let b_tot = bac_total(&self.banker_cards);
        let p_nat = self.player_cards.len() == 2 && p_tot >= 8;
        let b_nat = self.banker_cards.len() == 2 && b_tot >= 8;
        let p_wins = self.phase == Phase::Ready && p_tot > b_tot;
        let b_wins = self.phase == Phase::Ready && b_tot > p_tot;

        let mid_x = canvas.w / 2;
        let p_x0 = 5usize;
        let b_x0 = mid_x + 2;
        let b_w = canvas.w.saturating_sub(b_x0 + 5);

        // --- GLOWING ИГРОК (SAPPHIRE) vs БАНКИР (CRIMSON) TABLE ZONES ---
        let zone_hy = (top_y * 2) as i32 - 1;
        let zone_hh = ((ch + 3) * 2) as i32;
        let pulse = 0.78 + 0.22 * (self.t * 4.0).sin().abs();

        // Player zone spotlight & beveled zone frame
        let p_hx = (p_x0 * 2) as i32;
        let p_hw = ((half_w * 2) as i32 - 2).max(0);
        let p_glow = if p_wins { 0.30 * pulse } else if self.selected_side == BetSide::Player { 0.16 } else { 0.09 };
        if p_hw >= 8 && zone_hh >= 6 {
            canvas.radial_glow_hd(p_hx + p_hw / 2, zone_hy + zone_hh / 2, p_hw / 2, zone_hh / 2 + 4, p_col, p_glow);
            canvas.stroke_rect_hd(
                p_hx,
                zone_hy,
                p_hw,
                zone_hh,
                if p_wins { p_col } else { scale_rgb(p_col, 0.45) },
            );
        }

        // Banker zone spotlight & beveled zone frame
        let b_hx = (b_x0 * 2) as i32;
        let b_hw = (b_w * 2) as i32;
        let b_glow = if b_wins { 0.30 * pulse } else if self.selected_side == BetSide::Banker { 0.16 } else { 0.09 };
        if b_hw >= 8 && zone_hh >= 6 {
            canvas.radial_glow_hd(b_hx + b_hw / 2, zone_hy + zone_hh / 2, b_hw / 2, zone_hh / 2 + 4, b_col, b_glow);
            canvas.stroke_rect_hd(
                b_hx,
                zone_hy,
                b_hw,
                zone_hh,
                if b_wins { b_col } else { scale_rgb(b_col, 0.45) },
            );
        }

        // --- LEFT HALF: PLAYER ---
        let p_badge = if p_nat {
            format!(" ★ ИГРОК · {} (НАТУРАЛЬНАЯ!) ", p_tot)
        } else {
            format!(" ИГРОК  ·  {} ", p_tot)
        };
        let p_bx = p_x0 + half_w.saturating_sub(p_badge.chars().count() + 2) / 2;
        canvas.put_pill(p_bx, top_y, &p_badge, p_col, lerp_rgb(th.panel, p_col, if p_wins { 0.30 } else { 0.16 }), true);

        let (ps, pstep) = card_row_layout(p_x0, half_w, cw, gap, self.player_cards.len().max(2));
        if p_wins {
            draw_hand_glow(canvas, ps, card_r, card_row_span(self.player_cards.len(), cw, pstep), ch, p_col, 0.24);
        }
        for i in 0..self.player_cards.len().max(2) {
            if let Some(&ac) = self.player_cards.get(i) {
                let hi = if p_wins { Some(p_col) } else { None };
                draw_anim_card(canvas, ps + i * pstep, card_r, shoe_col, shoe_row, cw, ch, ac, hi);
            } else {
                draw_card_slot(canvas, ps + i * pstep, card_r, cw, ch, scale_rgb(p_col, 0.55), lerp_rgb(felt_e, felt_c, 0.3), "");
            }
        }

        // Crisp gilded VS emblem on center divider
        for r in top_y..(card_r + ch) {
            canvas.put_char(mid_x, r, '│', lerp_rgb(felt_c, th.gold, 0.35), None, false);
        }
        canvas.put_pill(mid_x.saturating_sub(2), card_r + ch / 2, "VS", th.bg, th.gold, true);

        // --- RIGHT HALF: BANKER ---
        let b_badge = if b_nat {
            format!(" ★ БАНКИР · {} (НАТУРАЛЬНАЯ!) ", b_tot)
        } else {
            format!(" БАНКИР  ·  {} ", b_tot)
        };
        let b_bx = b_x0 + b_w.saturating_sub(b_badge.chars().count() + 2) / 2;
        canvas.put_pill(b_bx, top_y, &b_badge, b_col, lerp_rgb(th.panel, b_col, if b_wins { 0.30 } else { 0.16 }), true);

        let (bs, bstep) = card_row_layout(b_x0, b_w, cw, gap, self.banker_cards.len().max(2));
        if b_wins {
            draw_hand_glow(canvas, bs, card_r, card_row_span(self.banker_cards.len(), cw, bstep), ch, b_col, 0.24);
        }
        for i in 0..self.banker_cards.len().max(2) {
            if let Some(&ac) = self.banker_cards.get(i) {
                let hi = if b_wins { Some(b_col) } else { None };
                draw_anim_card(canvas, bs + i * bstep, card_r, shoe_col, shoe_row, cw, ch, ac, hi);
            } else {
                draw_card_slot(canvas, bs + i * bstep, card_r, cw, ch, scale_rgb(b_col, 0.55), lerp_rgb(felt_e, felt_c, 0.3), "");
            }
        }

        // --- RESULT BANNER ---
        let boxes_r = bot_y.saturating_sub(bet_box_h);
        if self.phase == Phase::Ready && !self.banner_title.is_empty() {
            let br = ((card_r + ch) + boxes_r) / 2;
            draw_result_banner(canvas, th, br, &self.banner_title, &self.banner_sub, self.banner_col);
        }

        // --- 3 BIG BETTING BOXES (ИГРОК / БАНКИР / НИЧЬЯ) ---
        let box_w = ((canvas.w.saturating_sub(12)) / 3).clamp(14, 42);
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
            let bg = if sel { lerp_rgb(th.panel, col, 0.24) } else { lerp_rgb(th.bg2, th.panel, 0.65) };
            let bdr = if sel { th.gold } else { th.border };
            if sel {
                canvas.radial_glow_hd(((bx * 2) + box_w) as i32, ((boxes_r * 2) + bet_box_h) as i32, box_w as i32, bet_box_h as i32 + 2, col, 0.18);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        // Velvet crimson-gold VIP 3D table
        setup_card_table(
            scene,
            th,
            rgb(76, 20, 34),
            rgb(176, 134, 62),
            rgb(255, 222, 146),
            self.cam_zoom,
            self.target_zoom,
            12,
            8,
        );
        emit_table_arc_trim(scene, 0.2, 5.5, 2.3, rgb(244, 204, 108));

        // Glowing VIP chandelier multi-point lights & shimmer halos
        let shim = 0.92 + 0.08 * (self.t * 3.0).sin();
        for &lx in &[-2.8f32, 0.0, 2.8] {
            scene.add_light(PointLight {
                pos: Vec3::new(lx, 3.3, -0.8),
                color: rgb(255, 220, 140),
                radius: 7.5,
                intensity: 0.72 * shim,
            });
            scene.emit_world_glow(Vec3::new(lx, 0.15, -0.4), 2.3, rgb(255, 214, 128), 0.12 * shim);
        }

        // Central gilded brass tray divider on felt
        let divider = mesh_box(0.18, 0.16, 4.6, 3, rgb(232, 194, 96), MaterialRamp::Metal, 0.24);
        scene.emit_mesh(&divider, Vec3::new(0.0, 0.08, -0.3), 0.0, 1.0, 0.72, None);

        // 3D Baccarat Shoe + Chip stacks on selected bet zone + bankroll
        emit_card_shoe(
            scene,
            Vec3::new(5.3, 0.0, -3.0),
            -0.32,
            rgb(112, 46, 34),
            rgb(248, 212, 114),
        );
        let p_col = rgb(92, 188, 246);
        let b_col = rgb(236, 92, 108);
        let t_col = rgb(248, 210, 92);
        let (bet_pos, bet_c1, bet_c2) = match self.selected_side {
            BetSide::Player => (Vec3::new(-3.0, 0.0, 1.9), p_col, rgb(232, 244, 255)),
            BetSide::Banker => (Vec3::new(3.0, 0.0, 1.9), b_col, rgb(248, 208, 116)),
            BetSide::Tie => (Vec3::new(0.0, 0.0, 1.8), t_col, rgb(248, 174, 86)),
        };
        emit_chip_cluster(scene, bet_pos, self.bet, bet_c1, bet_c2);
        scene.emit_world_glow(Vec3::new(bet_pos.x, 0.25, bet_pos.z), 1.9, bet_c1, 0.18);
        emit_chip_cluster(
            scene,
            Vec3::new(-5.1, 0.0, 2.7),
            self.bankroll,
            rgb(238, 198, 92),
            rgb(198, 72, 92),
        );
        emit_ambient_motes(scene, self.t, 18, 5.5, 3.4, rgb(255, 224, 148));
        self.particles3d.render(scene);

        // Top bar
        CardHud::top_bar(
            scene,
            th,
            tr(lang, "♦ БАККАРА VIP", "♦ BACCARAT VIP"),
            format!(
                "{}: {}  ·  {}: {}  ·  {}",
                tr(lang, "БАНК", "BANK"),
                fmt_num(self.bankroll),
                tr(lang, "СТАВКА", "BET"),
                fmt_num(self.bet),
                self.selected_side.label_lang(lang)
            ),
            format!(
                "{}: {}  ·  {}: {}",
                tr(lang, "КОЛОДА", "SHOE"),
                self.shoe.len(),
                tr(lang, "РЕКОРД", "BEST"),
                fmt_num(self.best_bank)
            ),
        );

        // Compact Bead Road strip
        let p_cnt = self.history.iter().filter(|&&h| h == BetSide::Player).count();
        let b_cnt = self.history.iter().filter(|&&h| h == BetSide::Banker).count();
        let t_cnt = self.history.iter().filter(|&&h| h == BetSide::Tie).count();
        let mut road_str = format!(
            "{}: {}  {}: {}  {}: {}   │ ",
            tr(lang, "И", "P"),
            p_cnt,
            tr(lang, "Б", "B"),
            b_cnt,
            tr(lang, "Н", "T"),
            t_cnt
        );
        let start_i = self.history.len().saturating_sub(14);
        for &side in &self.history[start_i..] {
            road_str.push_str(match (side, lang) {
                (BetSide::Player, Lang::Ru) => " И",
                (BetSide::Banker, Lang::Ru) => " Б",
                (BetSide::Tie, Lang::Ru) => " Н",
                (BetSide::Player, Lang::En) => " P",
                (BetSide::Banker, Lang::En) => " B",
                (BetSide::Tie, Lang::En) => " T",
            });
        }
        emit_hud_pill(
            scene,
            0.5,
            0.112,
            0.74,
            0.042,
            road_str,
            th.gold,
            rgb(26, 14, 20),
            Some(rgb(142, 108, 56)),
            false,
        );

        // Player & Banker trays
        let p_tot = bac_total(&self.player_cards);
        let b_tot = bac_total(&self.banker_cards);
        let p_nat = self.player_cards.len() == 2 && p_tot >= 8;
        let b_nat = self.banker_cards.len() == 2 && b_tot >= 8;
        let p_wins = self.phase == Phase::Ready && p_tot > b_tot;
        let b_wins = self.phase == Phase::Ready && b_tot > p_tot;

        scene.hud_box(HudBox {
            x: 0.04,
            y: 0.16,
            w: 0.42,
            h: 0.34,
            bg: rgb(14, 24, 38),
            border: Some(if p_wins { p_col } else { scale_rgb(p_col, 0.55) }),
            alpha: 0.55,
            radius: 8.0,
        });
        scene.hud_box(HudBox {
            x: 0.54,
            y: 0.16,
            w: 0.42,
            h: 0.34,
            bg: rgb(38, 14, 22),
            border: Some(if b_wins { b_col } else { scale_rgb(b_col, 0.55) }),
            alpha: 0.55,
            radius: 8.0,
        });

        let p_lbl = if p_nat {
            format!("★ {} · {} ({})", tr(lang, "ИГРОК", "PLAYER"), p_tot, tr(lang, "НАТУР.", "NAT."))
        } else {
            format!("{} · {}", tr(lang, "ИГРОК", "PLAYER"), p_tot)
        };
        let b_lbl = if b_nat {
            format!("★ {} · {} ({})", tr(lang, "БАНКИР", "BANKER"), b_tot, tr(lang, "НАТУР.", "NAT."))
        } else {
            format!("{} · {}", tr(lang, "БАНКИР", "BANKER"), b_tot)
        };
        emit_hud_pill(
            scene,
            0.25,
            0.195,
            0.34,
            0.042,
            p_lbl,
            p_col,
            lerp_rgb(th.panel, p_col, if p_wins { 0.28 } else { 0.14 }),
            Some(p_col),
            true,
        );
        emit_hud_pill(
            scene,
            0.75,
            0.195,
            0.34,
            0.042,
            b_lbl,
            b_col,
            lerp_rgb(th.panel, b_col, if b_wins { 0.28 } else { 0.14 }),
            Some(b_col),
            true,
        );
        emit_hud_pill(scene, 0.50, 0.33, 0.056, 0.050, "VS", th.bg, th.gold, Some(th.gold), true);

        emit_card_row_hud(
            scene,
            &self.player_cards,
            0.06,
            0.38,
            0.245,
            0.095,
            0.215,
            0.014,
            |_| p_wins,
            |_| Some(HitAction::Custom(1)),
        );
        emit_card_row_hud(
            scene,
            &self.banker_cards,
            0.56,
            0.38,
            0.245,
            0.095,
            0.215,
            0.014,
            |_| b_wins,
            |_| Some(HitAction::Custom(2)),
        );

        // Result Banner
        if self.phase == Phase::Ready && !self.banner_title.is_empty() {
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
            emit_hud_banner(scene, th, 0.585, bt, bs, self.banner_col);
        }

        // Clickable Bet Side Cards (Player / Banker / Tie)
        let side_btns = [
            (
                format!("{} (1:1)", tr(lang, "[1] ИГРОК", "[1] PLAYER")),
                HitAction::Custom(1),
                p_col,
                self.selected_side == BetSide::Player,
            ),
            (
                format!("{} (0.95:1)", tr(lang, "[2] БАНКИР", "[2] BANKER")),
                HitAction::Custom(2),
                b_col,
                self.selected_side == BetSide::Banker,
            ),
            (
                format!("{} (8:1)", tr(lang, "[3] НИЧЬЯ", "[3] TIE")),
                HitAction::Custom(3),
                t_col,
                self.selected_side == BetSide::Tie,
            ),
        ];
        emit_button_row(scene, 0.72, 0.088, &side_btns);

        // Bottom controls
        match self.phase {
            Phase::Dealing => {
                emit_button_row(
                    scene,
                    0.895,
                    0.074,
                    &[(
                        tr(lang, "ОТКРЫТЬ СРАЗУ [Space]", "REVEAL NOW [Space]").to_string(),
                        HitAction::Key(Key::Space),
                        th.muted,
                        false,
                    )],
                );
            }
            Phase::Ready => {
                let deal_lbl = if self.bankroll < 25 {
                    tr(lang, "НОВЫЕ 1 000 [Space]", "FRESH 1,000 [Space]").to_string()
                } else {
                    tr(lang, "РАЗДАТЬ [Space]", "DEAL [Space]").to_string()
                };
                let btns = vec![
                    (tr(lang, "− СТАВКА [↓]", "− BET [↓]").to_string(), HitAction::Custom(10), th.accent2, false),
                    (deal_lbl, HitAction::Key(Key::Space), th.good, true),
                    (tr(lang, "+ СТАВКА [↑]", "+ BET [↑]").to_string(), HitAction::Custom(11), th.gold, false),
                ];
                emit_button_row(scene, 0.895, 0.074, &btns);
            }
            Phase::Start => {
                emit_start_modal(
                    scene,
                    th,
                    lang,
                    tr(lang, "♦ БАККАРА VIP", "♦ BACCARAT VIP"),
                    tr(
                        lang,
                        "Угадай, чья сумма окажется ближе к 9 — Игрока или Банкира!",
                        "Bet Player, Banker, or Tie — closest hand to 9 wins!",
                    ),
                    &[
                        ("1-3 / Click", tr(lang, "Выбрать Игрок / Банкир / Ничья", "Pick Player / Banker / Tie")),
                        ("↑ / ↓", tr(lang, "Изменить ставку", "Adjust stake")),
                        ("Space / Click", tr(lang, "Раздать карты", "Deal coup")),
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
                tr(lang, "ПРАВИЛА: BACCARAT VIP", "RULES: BACCARAT VIP"),
                &[
                    tr(lang, "2–9 = номинал; Туз = 1; 10, J, Q, K = 0.", "2–9 = face value; Ace = 1; 10, J, Q, K = 0."),
                    tr(lang, "Считается последняя цифра суммы (например, 8 + 7 = 5).", "Only the last digit counts (e.g. 8 + 7 = 5)."),
                    tr(lang, "Натуральные 8 или 9 с 2 карт сразу завершают раунд.", "Natural 8 or 9 on 2 cards ends the coup immediately."),
                    tr(lang, "Выплаты: Игрок 1:1 · Банкир 0.95:1 · Ничья 8:1.", "Payouts: Player 1:1 · Banker 0.95:1 · Tie 8:1."),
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
