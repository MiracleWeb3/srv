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

use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_felt_table, HD_OUTLINE};
use crate::engine::kits::{draw_card, Card};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_chip_stack};
use crate::engine::scene::{AsciiScene, GlyphInstance, HudAlign, HudBox, HudText, MeshPoint};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, Key};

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

// ======================= SHARED 3D ASCII & BILINGUAL CARD HUD HELPERS =======================

pub fn rank_name_en(r: u8) -> &'static str {
    match r {
        14 => "ACE",
        13 => "KING",
        12 => "QUEEN",
        11 => "JACK",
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

pub fn rank_name_en_pl(r: u8) -> &'static str {
    match r {
        14 => "ACES",
        13 => "KINGS",
        12 => "QUEENS",
        11 => "JACKS",
        10 => "TENS",
        9 => "NINES",
        8 => "EIGHTS",
        7 => "SEVENS",
        6 => "SIXES",
        5 => "FIVES",
        4 => "FOURS",
        3 => "THREES",
        _ => "TWOS",
    }
}

pub fn describe_hand_lang(cat: PokerCat, tb: [u8; 5], lang: Lang) -> String {
    match lang {
        Lang::Ru => describe_hand_ru(cat, tb),
        Lang::En => match cat {
            PokerCat::RoyalFlush => "ROYAL FLUSH".into(),
            PokerCat::StraightFlush => format!("STRAIGHT FLUSH ({})", rank_name_en(tb[0])),
            PokerCat::FourOfKind => format!("FOUR OF A KIND ({})", rank_name_en_pl(tb[0])),
            PokerCat::FullHouse => format!("FULL HOUSE ({})", rank_name_en_pl(tb[0])),
            PokerCat::Flush => format!("FLUSH ({})", rank_name_en(tb[0])),
            PokerCat::Straight => format!("STRAIGHT ({})", rank_name_en(tb[0])),
            PokerCat::ThreeOfKind => format!("THREE OF A KIND ({})", rank_name_en_pl(tb[0])),
            PokerCat::TwoPair => format!("TWO PAIR ({} & {})", rank_name_en(tb[0]), rank_name_en(tb[1])),
            PokerCat::OnePair => format!("PAIR OF {}", rank_name_en_pl(tb[0])),
            PokerCat::HighCard => format!("HIGH CARD: {}", rank_name_en(tb[0])),
        },
    }
}

pub fn describe_3_card_lang(cat: u8, tb: [u8; 3], lang: Lang) -> String {
    match lang {
        Lang::Ru => match cat {
            5 => format!("СТРИТ-ФЛЕШ ДО {}", rank_name_nom(tb[0])),
            4 => format!("СЕТ {}", rank_name_gen_pl(tb[0])),
            3 => format!("СТРИТ ДО {}", rank_name_nom(tb[0])),
            2 => format!("ФЛЕШ ({})", rank_name_nom(tb[0])),
            1 => format!("ПАРА {}", rank_name_gen_pl(tb[0])),
            _ => format!("СТАРШАЯ: {}", rank_name_nom(tb[0])),
        },
        Lang::En => match cat {
            5 => format!("STRAIGHT FLUSH ({})", rank_name_en(tb[0])),
            4 => format!("THREE OF A KIND ({})", rank_name_en_pl(tb[0])),
            3 => format!("STRAIGHT ({})", rank_name_en(tb[0])),
            2 => format!("FLUSH ({})", rank_name_en(tb[0])),
            1 => format!("PAIR OF {}", rank_name_en_pl(tb[0])),
            _ => format!("HIGH CARD: {}", rank_name_en(tb[0])),
        },
    }
}

#[inline]
pub fn card_rank_suit(c: Card) -> String {
    format!("{}{}", c.rank_str(), c.suit.symbol())
}

#[inline]
pub fn handle_zoom_key(target_zoom: &mut f32, key: Key) -> bool {
    match key {
        Key::ZoomIn => {
            *target_zoom = (*target_zoom * 1.12).clamp(0.65, 1.8);
            true
        }
        Key::ZoomOut => {
            *target_zoom = (*target_zoom / 1.12).clamp(0.65, 1.8);
            true
        }
        _ => false,
    }
}

#[inline]
pub fn step_cam_zoom(zoom: &mut f32, target_zoom: f32, dt: f32) {
    let k = (dt * 9.0).clamp(0.0, 1.0);
    *zoom = (*zoom + (target_zoom - *zoom) * k).clamp(0.65, 1.8);
}

/// Initializes a tilted 3D casino/ritual tabletop with camera zoom applied.
#[allow(clippy::too_many_arguments)]
pub fn setup_card_table(
    scene: &mut AsciiScene,
    theme: Theme,
    felt_col: Rgb,
    rail_col: Rgb,
    lamp_col: Rgb,
    cam_zoom: f32,
    target_zoom: f32,
    half_x: i32,
    half_z: i32,
) {
    Table3D::setup(scene, theme, felt_col, rail_col, lamp_col, half_x, half_z);
    scene.camera.zoom = cam_zoom.clamp(0.65, 1.8);
    scene.camera.target_zoom = target_zoom.clamp(0.65, 1.8);
}

/// Emits a 3D angled casino card shoe (`mesh_box`) with ivory card stack & cast shadow.
pub fn emit_card_shoe(scene: &mut AsciiScene, pos: Vec3, yaw: f32, body_col: Rgb, trim_col: Rgb) {
    scene.add_shadow(ShadowCaster {
        pos: Vec3::new(pos.x, 0.0, pos.z),
        radius: 1.05,
        height: 0.75,
    });
    let housing = mesh_box(1.35, 0.56, 0.86, 4, body_col, MaterialRamp::Masonry, 0.08);
    scene.emit_mesh(&housing, Vec3::new(pos.x, pos.y + 0.30, pos.z), yaw, 1.0, 0.85, None);
    let deck_block = mesh_box(0.88, 0.36, 0.64, 3, rgb(236, 232, 218), MaterialRamp::Cloth, 0.14);
    scene.emit_mesh(&deck_block, Vec3::new(pos.x - 0.14, pos.y + 0.44, pos.z + 0.05), yaw, 1.0, 0.78, None);
    scene.emit_world_glow(Vec3::new(pos.x, pos.y + 0.52, pos.z), 1.4, trim_col, 0.14);
}

/// Emits 1..=3 stacked 3D casino chip towers scaled to `amount`, with cast shadows.
pub fn emit_chip_cluster(
    scene: &mut AsciiScene,
    origin: Vec3,
    amount: i64,
    primary_col: Rgb,
    secondary_col: Rgb,
) {
    let total_chips = match amount {
        a if a <= 0 => 1,
        1..=50 => 3,
        51..=150 => 5,
        151..=400 => 8,
        401..=1000 => 12,
        _ => 17,
    };
    let stacks: &[(f32, f32, usize, Rgb)] = if total_chips <= 5 {
        &[(0.0, 0.0, total_chips, primary_col)]
    } else if total_chips <= 10 {
        &[
            (-0.36, 0.12, (total_chips + 1) / 2, primary_col),
            (0.36, -0.10, total_chips / 2, secondary_col),
        ]
    } else {
        let a = (total_chips / 3 + 2).min(9);
        let b = (total_chips / 3 + 1).min(8);
        let c = (total_chips / 3).clamp(2, 7);
        &[
            (-0.46, 0.18, a, primary_col),
            (0.46, 0.14, b, secondary_col),
            (0.0, -0.34, c, rgb(242, 204, 108)),
        ]
    };
    for &(ox, oz, layers, col) in stacks {
        let p = Vec3::new(origin.x + ox, origin.y, origin.z + oz);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(p.x, 0.0, p.z),
            radius: 0.52,
            height: 0.12 * layers as f32 + 0.25,
        });
        let stack = mesh_chip_stack(layers, col);
        scene.emit_mesh(&stack, p, 0.0, 1.0, 0.88, None);
    }
}

/// Emits a flickering 3D wax candle (`mesh_box` + glowing flame + `PointLight` + `GlowQuad` + shadow).
pub fn emit_candle(scene: &mut AsciiScene, pos: Vec3, t: f32, phase: f32, flame_col: Rgb) {
    let flick = 0.88 + 0.12 * (t * 7.3 + phase).sin() * (t * 3.1 + phase * 1.7).cos();
    scene.add_shadow(ShadowCaster {
        pos: Vec3::new(pos.x, 0.0, pos.z),
        radius: 0.42,
        height: 1.05,
    });
    let wax = mesh_box(0.34, 0.88, 0.34, 3, rgb(228, 214, 192), MaterialRamp::Cloth, 0.10);
    scene.emit_mesh(&wax, Vec3::new(pos.x, pos.y + 0.44, pos.z), 0.0, 1.0, 0.78, None);

    let flame_pos = Vec3::new(pos.x + (t * 5.0 + phase).sin() * 0.03, pos.y + 1.04, pos.z);
    scene.add_light(PointLight {
        pos: Vec3::new(flame_pos.x, flame_pos.y + 0.2, flame_pos.z),
        color: flame_col,
        radius: 6.8,
        intensity: 1.35 * flick,
    });
    scene.emit_world_glow(flame_pos, 1.85 * flick, flame_col, 0.28 * flick);

    let (sx, sy, depth) = scene.camera.project(flame_pos, scene.view_w, scene.view_h);
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    scene.emit_glyph(GlyphInstance {
        sx,
        sy,
        depth: depth + 0.2,
        scale: (unit * 0.56 * flick).clamp(7.0, 32.0),
        rotation: 0.0,
        ch: if ((t * 9.0 + phase) as i32) & 1 == 0 { b'^' } else { b'*' },
        color: rgb(255, 246, 198),
        alpha: 255,
    });
}

/// Emits delicate floating ASCII light motes drifting through the overhead lamp pool.
pub fn emit_ambient_motes(scene: &mut AsciiScene, t: f32, count: usize, spread_x: f32, spread_z: f32, col: Rgb) {
    const CHARS: &[u8] = b".*+:";
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    for i in 0..count {
        let fi = i as f32;
        let phase = fi * 1.618_034;
        let x = ((t * 0.22 + phase).sin() * spread_x) + ((fi * 2.7).cos() * 0.6);
        let z = ((t * 0.17 + phase * 1.3).cos() * spread_z) + ((fi * 1.9).sin() * 0.4);
        let y = 0.25 + ((t * 0.35 + fi * 0.41).fract()) * 2.2;
        let fade = (1.0 - (y - 0.25) / 2.2).clamp(0.15, 0.85);
        let (sx, sy, depth) = scene.camera.project(Vec3::new(x, y, z), scene.view_w, scene.view_h);
        scene.emit_glyph(GlyphInstance {
            sx,
            sy,
            depth: depth + 0.08,
            scale: (unit * 0.28).clamp(5.0, 18.0),
            rotation: 0.0,
            ch: CHARS[i % CHARS.len()],
            color: col,
            alpha: (fade * 195.0) as u8,
        });
    }
}

/// Emits a semicircular row of subtle glowing brass trim glyphs on the table surface.
pub fn emit_table_arc_trim(scene: &mut AsciiScene, z_center: f32, radius_x: f32, radius_z: f32, col: Rgb) {
    let mut pts = Vec::with_capacity(25);
    for i in 0..=24 {
        let a = std::f32::consts::PI * (0.14 + 0.72 * (i as f32 / 24.0));
        let x = a.cos() * radius_x;
        let z = z_center + (a.sin() - 0.62) * radius_z;
        pts.push(MeshPoint {
            pos: Vec3::new(x, 0.04, z),
            normal: Vec3::UP,
            color: col,
            ramp: MaterialRamp::Metal,
            emissive: 0.28,
            scale_mul: 0.65,
            glyph_override: Some(if i % 6 == 0 { b'+' } else { b'-' }),
        });
    }
    scene.emit_mesh(&pts, Vec3::ZERO, 0.0, 1.0, 0.75, None);
}

/// Draws a crisp centered HUD status pill (`HudBox` + `HudText`).
#[allow(clippy::too_many_arguments)]
pub fn emit_hud_pill(
    scene: &mut AsciiScene,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    text: impl Into<String>,
    fg: Rgb,
    bg: Rgb,
    border: Option<Rgb>,
    bold: bool,
) {
    let x = (cx - w * 0.5).clamp(0.01, 0.99 - w.min(0.98));
    let y = (cy - h * 0.5).clamp(0.01, 0.99 - h.min(0.98));
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg,
        border,
        alpha: 0.88,
        radius: 5.0,
    });
    scene.hud_text(HudText {
        x: x + w * 0.5,
        y: y + h * 0.5,
        text: text.into(),
        color: fg,
        size: 13.0,
        bold,
        align: HudAlign::Center,
    });
}

/// Draws a centered result banner plaque over the mid-table.
pub fn emit_hud_banner(
    scene: &mut AsciiScene,
    theme: Theme,
    cy: f32,
    title: impl Into<String>,
    sub: impl Into<String>,
    accent: Rgb,
) {
    let title_s = title.into();
    let sub_s = sub.into();
    let w = 0.56f32;
    let h = if sub_s.is_empty() { 0.072 } else { 0.105 };
    let x = 0.5 - w * 0.5;
    let y = cy - h * 0.5;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: lerp_rgb(theme.bg, theme.panel, 0.94),
        border: Some(accent),
        alpha: 0.94,
        radius: 7.0,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: if sub_s.is_empty() { y + h * 0.5 } else { y + h * 0.34 },
        text: title_s,
        color: accent,
        size: 15.5,
        bold: true,
        align: HudAlign::Center,
    });
    if !sub_s.is_empty() {
        scene.hud_text(HudText {
            x: 0.5,
            y: y + h * 0.72,
            text: sub_s,
            color: theme.text,
            size: 12.5,
            bold: false,
            align: HudAlign::Center,
        });
    }
}

/// Draws a centered horizontal row of clickable `CardHud::playing_card` cards within `[x0, x0 + span_w]`.
#[allow(clippy::too_many_arguments)]
pub fn emit_card_row_hud<F>(
    scene: &mut AsciiScene,
    cards: &[AnimCard],
    x0: f32,
    span_w: f32,
    y: f32,
    card_w: f32,
    card_h: f32,
    gap: f32,
    selected_fn: impl Fn(usize) -> bool,
    hit_fn: F,
) where
    F: Fn(usize) -> Option<HitAction>,
{
    let n = cards.len();
    if n == 0 {
        return;
    }
    let full = n as f32 * card_w + (n.saturating_sub(1)) as f32 * gap;
    let (start_x, step) = if full <= span_w || n == 1 {
        (x0 + (span_w - full.min(span_w)) * 0.5, card_w + gap)
    } else {
        let s = ((span_w - card_w) / (n - 1) as f32).max(card_w * 0.42);
        let actual = (n - 1) as f32 * s + card_w;
        (x0 + (span_w - actual).max(0.0) * 0.5, s)
    };
    for (i, ac) in cards.iter().enumerate() {
        let cx = start_x + i as f32 * step;
        let rs = card_rank_suit(ac.card);
        let k = ease_out_cubic(ac.anim);
        let slide_x = 0.86 + (cx - 0.86) * k;
        let slide_y = 0.16 + (y - 0.16) * k;
        CardHud::playing_card(
            scene,
            slide_x,
            slide_y,
            card_w,
            card_h,
            &rs,
            ac.card.suit.is_red(),
            ac.face_down,
            selected_fn(i),
            hit_fn(i),
        );
    }
}

/// Draws a centered horizontal row of clickable `scene.hud_button` controls.
pub fn emit_button_row(
    scene: &mut AsciiScene,
    y: f32,
    h: f32,
    buttons: &[(String, HitAction, Rgb, bool)],
) {
    if buttons.is_empty() {
        return;
    }
    let gap = 0.014f32;
    let max_total = 0.94f32;
    let n = buttons.len() as f32;
    let w = (((max_total - gap * (n - 1.0)) / n).min(0.21)).max(0.095);
    let total = w * n + gap * (n - 1.0);
    let mut x = 0.5 - total * 0.5;
    for (label, action, accent, active) in buttons {
        scene.hud_button(x, y, w, h, label.clone(), *action, *accent, *active);
        x += w + gap;
    }
}

/// Draws a sleek translucent bilingual Start modal over the live 3D table with a clickable Play button.
pub fn emit_start_modal(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    subtitle: &str,
    hints: &[(&str, &str)],
) {
    let w = 0.58f32;
    let h = 0.42f32;
    let x = 0.5 - w * 0.5;
    let y = 0.26f32;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: lerp_rgb(theme.bg, theme.panel, 0.93),
        border: Some(theme.gold),
        alpha: 0.93,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: y + 0.06,
        text: title.into(),
        color: theme.gold,
        size: 18.0,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: y + 0.125,
        text: subtitle.into(),
        color: theme.text,
        size: 13.0,
        bold: false,
        align: HudAlign::Center,
    });
    for (i, &(k, desc)) in hints.iter().take(4).enumerate() {
        let ry = y + 0.19 + i as f32 * 0.036;
        scene.hud_text(HudText {
            x: 0.5,
            y: ry,
            text: format!("[{}]  {}", k, desc),
            color: theme.accent2,
            size: 12.0,
            bold: false,
            align: HudAlign::Center,
        });
    }
    scene.hud_button(
        0.5 - 0.14,
        y + h - 0.088,
        0.28,
        0.064,
        tr(lang, "▶ НАЧАТЬ ИГРУ [Space]", "▶ PLAY [Space]"),
        HitAction::Key(Key::Space),
        theme.good,
        true,
    );
}

/// Draws a clean bilingual Help modal with a clickable Close button.
pub fn emit_help_modal(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    lines: &[&str],
) {
    let w = 0.68f32;
    let h = 0.56f32;
    let x = 0.5 - w * 0.5;
    let y = 0.20f32;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: lerp_rgb(theme.bg, theme.panel, 0.96),
        border: Some(theme.gold),
        alpha: 0.96,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: y + 0.055,
        text: title.into(),
        color: theme.gold,
        size: 16.0,
        bold: true,
        align: HudAlign::Center,
    });
    for (i, &ln) in lines.iter().take(7).enumerate() {
        scene.hud_text(HudText {
            x: x + 0.035,
            y: y + 0.125 + i as f32 * 0.048,
            text: ln.into(),
            color: theme.text,
            size: 12.0,
            bold: false,
            align: HudAlign::Left,
        });
    }
    scene.hud_button(
        0.5 - 0.11,
        y + h - 0.082,
        0.22,
        0.058,
        tr(lang, "ЗАКРЫТЬ [Esc]", "CLOSE [Esc]"),
        HitAction::Key(Key::Esc),
        theme.accent,
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::{Game, THEMES};

    fn all_card_games() -> Vec<(&'static str, Box<dyn Game>)> {
        vec![
            ("blackjack", create_blackjack(120, 40)),
            ("texas-holdem", create_texas_holdem(120, 40)),
            ("baccarat", create_baccarat(120, 40)),
            ("video-poker", create_video_poker(120, 40)),
            ("three-card-poker", create_three_card_poker(120, 40)),
            ("seka-ochko", create_seka_ochko(120, 40)),
            ("symbolic-debt", create_symbolic_debt(120, 40)),
            ("devils-ante", create_devils_ante(120, 40)),
        ]
    }

    #[test]
    fn all_8_card_games_render_3d_ascii_ru_en_and_handle_hits() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();

        for lang in [Lang::Ru, Lang::En] {
            for (name, mut game) in all_card_games() {
                assert!(
                    game.supports_ascii_3d(),
                    "card game {} must report supports_ascii_3d() == true",
                    name
                );
                game.set_theme(THEMES[0]);
                game.set_lang(lang);

                // Start screen render + hit check
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();
                assert!(
                    scene.glyphs.len() >= 40,
                    "{} ({:?}) start glyphs too low: {}",
                    name,
                    lang,
                    scene.glyphs.len()
                );
                assert!(!scene.hud_texts.is_empty(), "{} ({:?}) missing hud_texts", name, lang);
                assert!(!scene.hits.is_empty(), "{} ({:?}) missing hits on start", name, lang);

                // Click first hit on start screen to start playing, then exercise zoom & keys
                let first_hit = scene.hits[0].action;
                game.on_hit(first_hit, &mut sfx);
                game.on_key(Key::Space, &mut sfx);
                game.on_key(Key::ZoomIn, &mut sfx);
                game.on_key(Key::ZoomIn, &mut sfx);
                game.on_key(Key::ZoomOut, &mut sfx);

                // Step 60 frames
                for frame in 0..60 {
                    game.step(1.0 / 60.0, &mut sfx);
                    if frame == 20 {
                        game.on_key(Key::Digit(1), &mut sfx);
                    }
                    if frame == 35 {
                        game.on_key(Key::Right, &mut sfx);
                    }
                }

                // Render active game scene & verify glyph budget, ASCII-only invariant, HUD, hits
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();

                assert!(
                    scene.glyphs.len() >= 600 && scene.glyphs.len() <= 2000,
                    "{} ({:?}) active glyph count out of 600..=2000 budget: {}",
                    name,
                    lang,
                    scene.glyphs.len()
                );
                assert!(
                    (scene.camera.zoom - 1.0).abs() > 0.01,
                    "{} ({:?}) camera zoom did not react to ZoomIn/ZoomOut: {}",
                    name,
                    lang,
                    scene.camera.zoom
                );
                for g in &scene.glyphs {
                    assert!(
                        (32..=126).contains(&g.ch),
                        "{} emitted non-ASCII glyph byte: {}",
                        name,
                        g.ch
                    );
                }
                assert!(
                    !scene.hud_texts.is_empty(),
                    "{} ({:?}) missing active hud_texts",
                    name,
                    lang
                );
                assert!(
                    !scene.hits.is_empty(),
                    "{} ({:?}) missing active hits",
                    name,
                    lang
                );

                // Exercise multiple active hit regions (cards + buttons) and verify stability
                let hit_sample: Vec<HitAction> = scene.hits.iter().take(3).map(|h| h.action).collect();
                for act in hit_sample {
                    game.on_hit(act, &mut sfx);
                    game.step(1.0 / 60.0, &mut sfx);
                }

                // Verify legacy PixelCanvas render still works without panic
                let mut canvas = PixelCanvas::new(120, 40);
                game.render(&mut canvas);
            }
        }
    }
}
