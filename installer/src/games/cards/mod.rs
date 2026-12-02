//! Cards & Roguelike-Deckbuilder suite (8 native 60 FPS games):
//! Shared calm velvet felt styling, smooth card deal animations, poker evaluators,
//! clean Russian result banners, and factory exports.

mod baccarat;
mod blackjack;
mod devils_ante;
mod holdem;
mod ochko;
mod symbolic_debt;
mod three_card;
mod video_poker;

pub use baccarat::create_baccarat;
pub use blackjack::create_blackjack;
pub use devils_ante::create_devils_ante;
pub use holdem::create_texas_holdem;
pub use ochko::create_seka_ochko;
pub use symbolic_debt::create_symbolic_debt;
pub use three_card::create_three_card_poker;
pub use video_poker::create_video_poker;

use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_felt_table, HD_OUTLINE};
use crate::engine::kits::{draw_card, Card};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};

pub const BET_STEPS: &[i64] = &[25, 50, 100, 250, 500];

/// Calm luxury table felt palettes gently harmonized with the active Theme.
#[derive(Clone, Copy)]
pub enum FeltStyle {
    Emerald,
    Burgundy,
    Obsidian,
    Sandstone,
}

pub fn felt_colors(th: &Theme, style: FeltStyle) -> (Rgb, Rgb) {
    let (base_c, base_e) = match style {
        FeltStyle::Emerald => (rgb(18, 58, 44), rgb(7, 22, 17)),
        FeltStyle::Burgundy => (rgb(56, 20, 34), rgb(18, 8, 14)),
        FeltStyle::Obsidian => (rgb(24, 30, 46), rgb(9, 11, 18)),
        FeltStyle::Sandstone => (rgb(56, 42, 28), rgb(20, 15, 11)),
    };
    let center = lerp_rgb(base_c, th.bg2, 0.22);
    let edge = lerp_rgb(base_e, th.bg, 0.34);
    (center, edge)
}

fn rail_colors(style: FeltStyle) -> (Rgb, Rgb) {
    match style {
        FeltStyle::Emerald => (rgb(86, 48, 28), rgb(236, 198, 104)),
        FeltStyle::Burgundy => (rgb(74, 38, 30), rgb(242, 198, 106)),
        FeltStyle::Obsidian => (rgb(52, 60, 82), rgb(216, 188, 118)),
        FeltStyle::Sandstone => (rgb(98, 58, 30), rgb(244, 206, 112)),
    }
}

/// Clears canvas overlays and paints a 32/64-bit HD overhead-spotlight woven baize felt table
/// framed by a polished mahogany wood rail and gilded brass trim.
pub fn draw_felt_backdrop(canvas: &mut PixelCanvas, th: &Theme, style: FeltStyle) {
    canvas.clear(th.bg);
    let (center, edge) = felt_colors(th, style);
    let (rail_wood, gold_trim) = rail_colors(style);

    let top_y = 2i32; // starts right below row 0 top stats bar
    let bot_y = (play_bottom_row(canvas.h) * 2).min(canvas.hdh) as i32;
    if bot_y > top_y + 4 {
        draw_hd_felt_table(canvas, top_y, bot_y, center, edge, rail_wood, gold_trim);

        // Warm overhead studio lamp pool in center of table
        let hdw = canvas.hdw as i32;
        let mid_y = (top_y + bot_y) / 2;
        canvas.radial_glow_hd(
            hdw / 2,
            mid_y,
            (hdw / 3).max(16),
            ((bot_y - top_y) / 3).max(8),
            lerp_rgb(center, gold_trim, 0.14),
            0.14,
        );

        // Subtle curved inner casino rail corner inlays on generous viewports
        if canvas.w >= 110 && canvas.h >= 30 {
            let corner_col = scale_rgb(gold_trim, 0.45);
            let x0 = 10;
            let x1 = hdw - 11;
            let y0 = top_y + 5;
            let y1 = bot_y - 6;
            for &(cx, cy, dx, dy) in &[
                (x0, y0, 1, 1),
                (x1, y0, -1, 1),
                (x0, y1, 1, -1),
                (x1, y1, -1, -1),
            ] {
                canvas.line_hd(cx, cy, cx + dx * 10, cy, corner_col);
                canvas.line_hd(cx, cy, cx, cy + dy * 4, corner_col);
            }
        }
    }
}

/// Draws a delicate subtle golden casino felt arc in the center of the table on spacious screens.
pub fn draw_table_arc_hd(canvas: &mut PixelCanvas, center_row: usize, gold: Rgb, felt: Rgb) {
    if canvas.w < 110 || canvas.h < 30 {
        return;
    }
    let hcx = canvas.hdw as i32 / 2;
    let hcy = (center_row * 2) as i32;
    let rx = ((canvas.hdw as i32) * 34 / 100).clamp(48, 170);
    let ry = ((canvas.hdh as i32) * 14 / 100).clamp(6, 18);
    let col = lerp_rgb(felt, gold, 0.24);
    let steps = 72;
    for i in 0..=steps {
        let a = std::f32::consts::PI * (0.12 + 0.76 * (i as f32 / steps as f32));
        let x = hcx + (a.cos() * rx as f32).round() as i32;
        let y = hcy + ((a.sin() - 0.65) * ry as f32).round() as i32;
        canvas.blend_hd(x, y, col, 0.55);
    }
}

/// Draws a soft volumetric golden/accent halo on the felt beneath an active or winning card hand.
pub fn draw_hand_glow(
    canvas: &mut PixelCanvas,
    start_col: usize,
    row: usize,
    span_cols: usize,
    ch: usize,
    col: Rgb,
    strength: f32,
) {
    if span_cols == 0 || ch == 0 {
        return;
    }
    let hcx = ((start_col * 2) + span_cols) as i32;
    let hcy = ((row * 2) + ch) as i32;
    let rx = (span_cols as i32 + 12).max(16);
    let ry = (ch as i32 + 6).max(8);
    canvas.radial_glow_hd(hcx, hcy, rx, ry, col, strength);
}

/// Draws a crisp 32-bit studio beveled box in native HD subpixel space.
#[allow(clippy::too_many_arguments)]
pub fn draw_beveled_box_hd(
    canvas: &mut PixelCanvas,
    hx: i32,
    hy: i32,
    hw: i32,
    hh: i32,
    top_col: Rgb,
    bot_col: Rgb,
    bevel_hi: Rgb,
    bevel_lo: Rgb,
    outer_glow: Option<Rgb>,
) {
    if hw < 4 || hh < 3 {
        return;
    }
    // Soft grounded drop shadow
    canvas.fill_rect_alpha_hd(hx + 2, hy + 2, hw, hh, rgb(5, 7, 10), 0.58);
    // Gradient body
    canvas.fill_rect_grad_v_hd(hx, hy, hw, hh, top_col, bot_col);
    // Crisp 3D bevel edges
    canvas.fill_rect_hd(hx, hy, hw, 1, bevel_hi);
    canvas.fill_rect_hd(hx, hy, 1, hh, bevel_hi);
    canvas.fill_rect_hd(hx, hy + hh - 1, hw, 1, bevel_lo);
    canvas.fill_rect_hd(hx + hw - 1, hy, 1, hh, bevel_lo);
    if let Some(gl) = outer_glow {
        canvas.stroke_rect_hd(hx - 1, hy - 1, hw + 2, hh + 2, gl);
    } else {
        canvas.stroke_rect_hd(hx - 1, hy - 1, hw + 2, hh + 2, HD_OUTLINE);
    }
}

/// Draws a crisp 3D mahogany & brass card shoe with stacked fanned cards in the top-right corner.
pub fn draw_shoe(canvas: &mut PixelCanvas, th: &Theme, cards_left: usize) {
    if canvas.w < 108 || canvas.h < 28 {
        return;
    }
    let col = canvas.w.saturating_sub(14);
    let hx = (col * 2) as i32;
    let hy = 6i32;
    let sw = 18i32;
    let sh = 11i32;

    // Grounded drop shadow
    canvas.fill_rect_alpha_hd(hx + 3, hy + 2, sw + 4, sh + 2, rgb(4, 6, 9), 0.65);

    // Polished mahogany shoe casing (angled trapezoid)
    let case_pts = [
        (hx as f32 + 2.0, hy as f32),
        ((hx + sw + 4) as f32, hy as f32 + 1.0),
        ((hx + sw + 2) as f32, (hy + sh + 2) as f32),
        (hx as f32 - 2.0, (hy + sh + 1) as f32),
    ];
    canvas.fill_poly_grad_hd(&case_pts, rgb(104, 60, 34), rgb(52, 28, 16), Some(HD_OUTLINE));

    // Stacked ivory card edges inside shoe
    let back_top = rgb(36, 60, 108);
    let back_bot = rgb(20, 34, 64);
    let gold = rgb(236, 200, 110);
    for layer in (0..4).rev() {
        let ox = hx + 2 + layer * 2;
        let oy = hy + 1 + layer;
        if layer > 0 {
            canvas.fill_rect_hd(ox, oy, 12, 8, rgb(228, 222, 206));
            canvas.stroke_rect_hd(ox, oy, 12, 8, rgb(134, 126, 112));
        } else {
            canvas.fill_rect_grad_v_hd(ox, oy, 12, 8, back_top, back_bot);
            canvas.stroke_rect_hd(ox, oy, 12, 8, gold);
            // Tiny gold center diamond emblem
            let dcx = (ox + 6) as f32;
            let dcy = (oy + 4) as f32;
            let d = [(dcx, dcy - 2.0), (dcx + 3.0, dcy), (dcx, dcy + 2.0), (dcx - 3.0, dcy)];
            canvas.fill_poly_hd(&d, gold);
        }
    }

    // Brass mouth lip at front of shoe
    canvas.fill_rect_hd(hx - 1, hy + sh, 16, 1, gold);

    let lbl = format!("КОЛОДА: {}", cards_left);
    let lbl_row = ((hy + sh + 4) / 2) as usize;
    canvas.put_text_centered(
        col.saturating_sub(2),
        14,
        lbl_row,
        &lbl,
        lerp_rgb(th.muted, gold, 0.35),
        None,
        false,
    );
}

/// Card paired with smooth deal slide-in interpolation (`0.0 -> 1.0` over ~0.20s).
#[derive(Clone, Copy)]
pub struct AnimCard {
    pub card: Card,
    pub anim: f32,
    pub face_down: bool,
}

impl AnimCard {
    pub fn new(card: Card, face_down: bool) -> Self {
        Self { card, anim: 0.0, face_down }
    }

    pub fn settled(card: Card, face_down: bool) -> Self {
        Self { card, anim: 1.0, face_down }
    }

    pub fn step(&mut self, dt: f32) {
        if self.anim < 1.0 {
            self.anim = (self.anim + dt * 5.0).min(1.0);
        }
    }
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Renders an animated card gliding smoothly from the shoe to its target slot.
#[allow(clippy::too_many_arguments)]
pub fn draw_anim_card(
    canvas: &mut PixelCanvas,
    target_col: usize,
    target_row: usize,
    shoe_col: usize,
    shoe_row: usize,
    cw: usize,
    ch: usize,
    ac: AnimCard,
    highlight: Option<Rgb>,
) {
    let k = ease_out_cubic(ac.anim);
    let col = (shoe_col as f32 + (target_col as f32 - shoe_col as f32) * k)
        .round()
        .clamp(0.0, canvas.w.saturating_sub(cw).max(0) as f32) as usize;
    let row = (shoe_row as f32 + (target_row as f32 - shoe_row as f32) * k)
        .round()
        .clamp(1.0, canvas.h.saturating_sub(ch + 1).max(1) as f32) as usize;
    draw_card(canvas, col, row, cw, ch, ac.card, ac.face_down, highlight);
}

/// Computes centered `(start_col, step_x)` for `count` cards inside `[avail_x, avail_x + avail_w)`.
/// Guarantees cards stay cleanly inside bounds even with long hands.
pub fn card_row_layout(avail_x: usize, avail_w: usize, cw: usize, gap: usize, count: usize) -> (usize, usize) {
    if count == 0 {
        return (avail_x + avail_w / 2, cw + gap);
    }
    if count == 1 {
        return (avail_x + avail_w.saturating_sub(cw) / 2, cw + gap);
    }
    let full = count * cw + (count - 1) * gap;
    if full <= avail_w {
        let start = avail_x + (avail_w - full) / 2;
        (start, cw + gap)
    } else {
        let step = (avail_w.saturating_sub(cw) / (count - 1)).max(4);
        let span = (count - 1) * step + cw;
        let start = avail_x + avail_w.saturating_sub(span) / 2;
        (start, step)
    }
}

/// Total column span occupied by `count` cards laid out with `(cw, step)`.
pub fn card_row_span(count: usize, cw: usize, step: usize) -> usize {
    if count == 0 {
        0
    } else {
        (count - 1) * step + cw
    }
}

/// Draws a recessed HD luxury card slot on the felt (e.g. unrevealed Hold'em community cards).
pub fn draw_card_slot(
    canvas: &mut PixelCanvas,
    col: usize,
    row: usize,
    cw: usize,
    ch: usize,
    border: Rgb,
    fill: Rgb,
    label: &str,
) {
    if cw < 5 || ch < 3 || col >= canvas.w || row >= canvas.h {
        return;
    }
    let hx = (col * 2) as i32;
    let hy = (row * 2) as i32;
    let hw = (cw * 2) as i32;
    let hh = (ch * 2) as i32;
    let fill_top = scale_rgb(fill, 0.85);
    let fill_bot = lerp_rgb(fill, border, 0.08);
    canvas.fill_rect_grad_v_hd(hx, hy, hw, hh, fill_top, fill_bot);
    canvas.stroke_rect_hd(hx, hy, hw, hh, border);
    if hw >= 12 && hh >= 8 {
        let inner = scale_rgb(border, 0.60);
        canvas.stroke_rect_hd(hx + 3, hy + 2, hw - 6, hh - 4, inner);
    }
    if !label.is_empty() && ch >= 5 {
        canvas.put_text_centered(col + 1, cw.saturating_sub(2), row + ch / 2, label, border, Some(fill), false);
    }
}

/// Crisp centered Russian result banner with volumetric accent halo & HD shadow.
pub fn draw_result_banner(
    canvas: &mut PixelCanvas,
    th: &Theme,
    row: usize,
    headline: &str,
    subline: &str,
    accent: Rgb,
) {
    if row >= canvas.h.saturating_sub(1) {
        return;
    }
    let h_len = headline.chars().count();
    let s_len = subline.chars().count();
    if canvas.h < 26 || subline.is_empty() {
        let combined = if subline.is_empty() {
            format!(" {} ", headline)
        } else {
            format!(" {}  ·  {} ", headline, subline)
        };
        let w = combined.chars().count() + 2;
        let x = canvas.w.saturating_sub(w) / 2;
        let bg = lerp_rgb(th.panel, accent, 0.22);
        canvas.radial_glow_hd((canvas.hdw / 2) as i32, (row * 2 + 1) as i32, (w as i32).max(20), 4, accent, 0.24);
        canvas.put_pill(x, row, &combined, accent, bg, true);
        return;
    }
    let max_bw = canvas.w.saturating_sub(6).max(16);
    let bw = (h_len.max(s_len) + 8).clamp(16, max_bw);
    let bx = canvas.w.saturating_sub(bw) / 2;
    let bg = lerp_rgb(th.bg, th.panel, 0.94);
    let r0 = row.saturating_sub(1);
    let bh = if r0 + 4 < canvas.h.saturating_sub(4) { 4 } else { 3 };
    // Soft volumetric glow & grounded shadow behind result plaque
    canvas.radial_glow_hd(
        ((bx + bw / 2) * 2) as i32,
        ((r0 + bh / 2) * 2) as i32,
        (bw as i32 + 10).min(canvas.hdw as i32 / 2),
        (bh as i32 + 5).max(8),
        accent,
        0.22,
    );
    canvas.fill_rect_alpha_hd((bx * 2 + 3) as i32, (r0 * 2 + 2) as i32, (bw * 2) as i32, (bh * 2) as i32, rgb(4, 6, 9), 0.65);
    canvas.draw_panel(bx, r0, bw, bh, bg, accent, None, false);
    canvas.put_text_centered(bx + 2, bw - 4, r0 + 1, headline, accent, Some(bg), true);
    if bh >= 4 {
        canvas.put_text_centered(bx + 2, bw - 4, r0 + 2, subline, th.text, Some(bg), false);
    }
}

/// Safe content height above the Action Buttons + bottom chrome bar.
pub fn play_bottom_row(h: usize) -> usize {
    if h >= 22 {
        h.saturating_sub(5)
    } else {
        h.saturating_sub(2)
    }
}

/// Adjusts a bet along `BET_STEPS` clamped to `[min_bet, bankroll]`.
pub fn step_bet(current: i64, dir: i32, bankroll: i64) -> i64 {
    let max_b = bankroll.max(25);
    let mut idx = BET_STEPS
        .iter()
        .position(|&b| b >= current)
        .unwrap_or(BET_STEPS.len() - 1);
    if dir > 0 {
        if idx + 1 < BET_STEPS.len() {
            idx += 1;
        }
    } else if dir < 0 {
        idx = idx.saturating_sub(1);
    }
    let chosen = BET_STEPS[idx];
    if chosen > max_b {
        BET_STEPS
            .iter()
            .copied()
            .rev()
            .find(|&b| b <= max_b)
            .unwrap_or(25)
    } else {
        chosen
    }
}

pub fn clamp_bet_to_bank(bet: i64, bankroll: i64) -> i64 {
    if bankroll < 25 {
        return 25;
    }
    if bet <= bankroll {
        bet.max(25)
    } else {
        BET_STEPS
            .iter()
            .copied()
            .rev()
            .find(|&b| b <= bankroll)
            .unwrap_or(bankroll)
    }
}

// ======================= SHARED POKER EVALUATORS =======================

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PokerCat {
    HighCard = 0,
    OnePair = 1,
    TwoPair = 2,
    ThreeOfKind = 3,
    Straight = 4,
    Flush = 5,
    FullHouse = 6,
    FourOfKind = 7,
    StraightFlush = 8,
    RoyalFlush = 9,
}

#[derive(Clone, Debug)]
pub struct EvalHand {
    pub cat: PokerCat,
    pub key: (u8, [u8; 5]),
    pub label_ru: String,
}

pub fn rank_name_gen_pl(r: u8) -> &'static str {
    match r {
        14 => "ТУЗОВ",
        13 => "КОРОЛЕЙ",
        12 => "ДАМ",
        11 => "ВАЛЕТОВ",
        10 => "ДЕСЯТОК",
        9 => "ДЕВЯТОК",
        8 => "ВОСЬМЁРОК",
        7 => "СЕМЁРОК",
        6 => "ШЕСТЁРОК",
        5 => "ПЯТЁРОК",
        4 => "ЧЕТВЁРОК",
        3 => "ТРОЕК",
        _ => "ДВОЕК",
    }
}

pub fn rank_name_nom(r: u8) -> &'static str {
    match r {
        14 => "ТУЗ",
        13 => "КОРОЛЬ",
        12 => "ДАМА",
        11 => "ВАЛЕТ",
        10 => "10",
        9 => "9",
        8 => "8",
        7 => "7",
        6 => "6",
        5 => "5",
        4 => "4",
        3 => "3",
        _ => "2",
    }
}

fn describe_hand_ru(cat: PokerCat, tb: [u8; 5]) -> String {
    match cat {
        PokerCat::RoyalFlush => "РОЯЛ-ФЛЕШ".into(),
        PokerCat::StraightFlush => format!("СТРИТ-ФЛЕШ ДО {}", rank_name_nom(tb[0])),
        PokerCat::FourOfKind => format!("КАРЕ {}", rank_name_gen_pl(tb[0])),
        PokerCat::FullHouse => format!("ФУЛЛ-ХАУС ({})", rank_name_gen_pl(tb[0])),
        PokerCat::Flush => format!("ФЛЕШ ({})", rank_name_nom(tb[0])),
        PokerCat::Straight => format!("СТРИТ ДО {}", rank_name_nom(tb[0])),
        PokerCat::ThreeOfKind => format!("СЕТ {}", rank_name_gen_pl(tb[0])),
        PokerCat::TwoPair => format!("ДВЕ ПАРЫ ({} И {})", rank_name_nom(tb[0]), rank_name_nom(tb[1])),
        PokerCat::OnePair => format!("ПАРА {}", rank_name_gen_pl(tb[0])),
        PokerCat::HighCard => format!("СТАРШАЯ: {}", rank_name_nom(tb[0])),
    }
}

/// Evaluates an exact 5-card poker hand.
pub fn eval_5(cards: &[Card; 5]) -> EvalHand {
    let mut counts = [0u8; 15];
    let first_suit = cards[0].suit;
    let is_flush = cards.iter().all(|c| c.suit == first_suit);
    let mut ranks = [0u8; 5];
    for (i, c) in cards.iter().enumerate() {
        counts[c.rank as usize] += 1;
        ranks[i] = c.rank;
    }
    ranks.sort_unstable_by(|a, b| b.cmp(a));

    // Check straight (unique 5 ranks)
    let unique = ranks[0] != ranks[1]
        && ranks[1] != ranks[2]
        && ranks[2] != ranks[3]
        && ranks[3] != ranks[4];
    let mut straight_high = 0u8;
    if unique {
        if ranks[0] - ranks[4] == 4 {
            straight_high = ranks[0];
        } else if ranks == [14, 5, 4, 3, 2] {
            straight_high = 5;
        }
    }

    // Group (count, rank) descending
    let mut groups: Vec<(u8, u8)> = Vec::with_capacity(5);
    for r in (2..=14u8).rev() {
        if counts[r as usize] > 0 {
            groups.push((counts[r as usize], r));
        }
    }
    groups.sort_unstable_by(|a, b| b.cmp(a));

    let (cat, tb) = if is_flush && straight_high == 14 {
        (PokerCat::RoyalFlush, [14, 13, 12, 11, 10])
    } else if is_flush && straight_high > 0 {
        (PokerCat::StraightFlush, [straight_high, 0, 0, 0, 0])
    } else if groups[0].0 == 4 {
        (PokerCat::FourOfKind, [groups[0].1, groups[1].1, 0, 0, 0])
    } else if groups[0].0 == 3 && groups[1].0 == 2 {
        (PokerCat::FullHouse, [groups[0].1, groups[1].1, 0, 0, 0])
    } else if is_flush {
        (PokerCat::Flush, ranks)
    } else if straight_high > 0 {
        (PokerCat::Straight, [straight_high, 0, 0, 0, 0])
    } else if groups[0].0 == 3 {
        (PokerCat::ThreeOfKind, [groups[0].1, groups[1].1, groups[2].1, 0, 0])
    } else if groups[0].0 == 2 && groups[1].0 == 2 {
        (PokerCat::TwoPair, [groups[0].1, groups[1].1, groups[2].1, 0, 0])
    } else if groups[0].0 == 2 {
        (
            PokerCat::OnePair,
            [groups[0].1, groups[1].1, groups[2].1, groups[3].1, 0],
        )
    } else {
        (PokerCat::HighCard, ranks)
    };

    EvalHand {
        cat,
        key: (cat as u8, tb),
        label_ru: describe_hand_ru(cat, tb),
    }
}

/// Evaluates the best poker hand from 1..=7 cards (used in Hold'em and Devil's Ante).
pub fn eval_best_of(cards: &[Card]) -> EvalHand {
    let n = cards.len();
    if n == 0 {
        return EvalHand {
            cat: PokerCat::HighCard,
            key: (0, [0; 5]),
            label_ru: "НЕТ КАРТ".into(),
        };
    }
    if n < 5 {
        let mut counts = [0u8; 15];
        for c in cards {
            counts[c.rank as usize] += 1;
        }
        let mut groups: Vec<(u8, u8)> = Vec::new();
        for r in (2..=14u8).rev() {
            if counts[r as usize] > 0 {
                groups.push((counts[r as usize], r));
            }
        }
        groups.sort_unstable_by(|a, b| b.cmp(a));
        let mut tb = [0u8; 5];
        for (i, &(_, r)) in groups.iter().take(5).enumerate() {
            tb[i] = r;
        }
        let cat = if groups[0].0 == 4 {
            PokerCat::FourOfKind
        } else if groups[0].0 == 3 {
            PokerCat::ThreeOfKind
        } else if groups[0].0 == 2 && groups.len() > 1 && groups[1].0 == 2 {
            PokerCat::TwoPair
        } else if groups[0].0 == 2 {
            PokerCat::OnePair
        } else {
            PokerCat::HighCard
        };
        return EvalHand {
            cat,
            key: (cat as u8, tb),
            label_ru: describe_hand_ru(cat, tb),
        };
    }
    if n == 5 {
        return eval_5(&[cards[0], cards[1], cards[2], cards[3], cards[4]]);
    }

    let mut best: Option<EvalHand> = None;
    for a in 0..n {
        for b in (a + 1)..n {
            for c in (b + 1)..n {
                for d in (c + 1)..n {
                    for e in (d + 1)..n {
                        let ev = eval_5(&[cards[a], cards[b], cards[c], cards[d], cards[e]]);
                        if best.as_ref().map(|cur| ev.key > cur.key).unwrap_or(true) {
                            best = Some(ev);
                        }
                    }
                }
            }
        }
    }
    best.unwrap()
}

/// Official Three Card Poker evaluator where Straight (3) > Flush (2)!
/// Returns `(rank_cat 0..=5, tiebreakers, Russian name)`.
pub fn eval_3_card(cards: &[Card; 3]) -> (u8, [u8; 3], String) {
    let mut r = [cards[0].rank, cards[1].rank, cards[2].rank];
    r.sort_unstable_by(|a, b| b.cmp(a));
    let flush = cards[0].suit == cards[1].suit && cards[1].suit == cards[2].suit;
    let trips = r[0] == r[1] && r[1] == r[2];
    let straight_hi = if r[0] != r[1] && r[1] != r[2] {
        if r[0] - r[2] == 2 {
            r[0]
        } else if r == [14, 3, 2] {
            3
        } else {
            0
        }
    } else {
        0
    };
    if flush && straight_hi > 0 {
        (5, [straight_hi, 0, 0], format!("СТРИТ-ФЛЕШ ДО {}", rank_name_nom(straight_hi)))
    } else if trips {
        (4, [r[0], 0, 0], format!("СЕТ {}", rank_name_gen_pl(r[0])))
    } else if straight_hi > 0 {
        (3, [straight_hi, 0, 0], format!("СТРИТ ДО {}", rank_name_nom(straight_hi)))
    } else if flush {
        (2, r, format!("ФЛЕШ ({})", rank_name_nom(r[0])))
    } else if r[0] == r[1] {
        (1, [r[0], r[2], 0], format!("ПАРА {}", rank_name_gen_pl(r[0])))
    } else if r[1] == r[2] {
        (1, [r[1], r[0], 0], format!("ПАРА {}", rank_name_gen_pl(r[1])))
    } else {
        (0, r, format!("СТАРШАЯ: {}", rank_name_nom(r[0])))
    }
}
