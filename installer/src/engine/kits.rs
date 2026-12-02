//! Shared High-Res Full-Axis Scaled Kits:
//! - CardKit: Warm-ivory illustrated playing cards scaling dynamically from 7×5 up to 21×15 + 3D chips!
//! - DiceKit: Crisp 3D tumbling scaled pixel dice (9×7 up to 21×15)!
//! - WheelKit: Anti-aliased half-block spinning circular wheel scaling to 80% of stage height!

use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suit {
    Spades,
    Hearts,
    Diamonds,
    Clubs,
}

impl Suit {
    pub const ALL: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];

    pub fn symbol(self) -> &'static str {
        match self {
            Suit::Spades => "♠",
            Suit::Hearts => "♥",
            Suit::Diamonds => "♦",
            Suit::Clubs => "♣",
        }
    }

    pub fn is_red(self) -> bool {
        matches!(self, Suit::Hearts | Suit::Diamonds)
    }

    pub fn ink(self) -> Rgb {
        if self.is_red() {
            rgb(196, 38, 56)
        } else {
            rgb(26, 32, 46)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Card {
    pub rank: u8, // 2..=14 (11=J, 12=Q, 13=K, 14=A)
    pub suit: Suit,
}

impl Card {
    pub fn rank_str(self) -> &'static str {
        match self.rank {
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            6 => "6",
            7 => "7",
            8 => "8",
            9 => "9",
            10 => "10",
            11 => "J",
            12 => "Q",
            13 => "K",
            14 => "A",
            _ => "?",
        }
    }

    pub fn bj_value(self) -> i32 {
        match self.rank {
            14 => 11,
            10..=13 => 10,
            v => v as i32,
        }
    }
}

pub fn standard_deck(decks: usize, rng: &mut crate::engine::Rng) -> Vec<Card> {
    let mut out = Vec::with_capacity(decks * 52);
    for _ in 0..decks {
        for &suit in &Suit::ALL {
            for rank in 2..=14 {
                out.push(Card { rank, suit });
            }
        }
    }
    rng.shuffle(&mut out);
    out
}

pub fn deck_36(rng: &mut crate::engine::Rng) -> Vec<Card> {
    let mut out = Vec::with_capacity(36);
    for &suit in &Suit::ALL {
        for rank in 6..=14 {
            out.push(Card { rank, suit });
        }
    }
    rng.shuffle(&mut out);
    out
}

/// Computes optimal playing card dimensions `(cw, ch)` in terminal cells for the current viewport!
/// Scales generously all the way up to `21×15` on big 270×65 monitors!
pub fn pick_card_size(avail_w: usize, avail_h: usize, max_cards_in_row: usize) -> (usize, usize) {
    let per_w = avail_w / max_cards_in_row.max(1);
    if avail_h >= 16 && per_w >= 23 {
        (21, 15)
    } else if avail_h >= 13 && per_w >= 17 {
        (15, 11)
    } else if avail_h >= 10 && per_w >= 13 {
        (11, 8)
    } else if avail_h >= 7 && per_w >= 9 {
        (9, 7)
    } else {
        (7, 5)
    }
}

/// Draws a clean, ultra-readable, eye-friendly warm-ivory playing card with crisp drop shadow,
/// bold corner rank+suit, and clean centered pixel-art emblem (ZERO noisy ASCII clutter!).
pub fn draw_card(
    canvas: &mut PixelCanvas,
    col: usize,
    row: usize,
    cw: usize,
    ch: usize,
    card: Card,
    face_down: bool,
    highlight: Option<Rgb>,
) {
    if cw < 5 || ch < 3 || col >= canvas.w || row >= canvas.h {
        return;
    }
    let px = col as i32;
    let py = (row * 2) as i32;
    let pw = cw as i32;
    let ph = (ch * 2) as i32;

    // Soft grounded shadow underneath card
    let shadow_col = rgb(8, 12, 11);
    canvas.fill_rect_px(px + 1, py + 2, pw, ph, shadow_col);

    if face_down {
        let back_bg = rgb(28, 44, 78);
        let back_in = rgb(38, 60, 104);
        let trim = highlight.unwrap_or(rgb(132, 168, 224));
        canvas.fill_rect_px(px, py, pw, ph, back_bg);
        canvas.stroke_rect_px(px, py, pw, ph, trim);
        if pw >= 9 && ph >= 10 {
            canvas.fill_rect_px(px + 2, py + 2, pw - 4, ph - 4, back_in);
            canvas.stroke_rect_px(px + 2, py + 2, pw - 4, ph - 4, rgb(212, 184, 112));
            // Subtle centered geometric diamond emblem
            let cx = px + pw / 2;
            let cy = py + ph / 2;
            let rad = (pw.min(ph) / 4).clamp(2, 5);
            for dy in -rad..=rad {
                let dx = rad - dy.abs();
                canvas.fill_rect_px(cx - dx, cy + dy, dx * 2 + 1, 1, rgb(228, 198, 118));
            }
            if rad >= 3 {
                for dy in -(rad - 2)..=(rad - 2) {
                    let dx = (rad - 2) - dy.abs();
                    canvas.fill_rect_px(cx - dx, cy + dy, dx * 2 + 1, 1, back_bg);
                }
            }
        }
        return;
    }

    // Crisp warm ivory face (far gentler on the eyes than harsh #FFFFFF!)
    let ivory = if highlight.is_some() {
        rgb(252, 247, 230)
    } else {
        rgb(242, 238, 226)
    };
    let border = highlight.unwrap_or(rgb(184, 176, 158));
    let ink = card.suit.ink();
    let gold = rgb(196, 146, 44);

    canvas.fill_rect_px(px, py, pw, ph, ivory);
    canvas.stroke_rect_px(px, py, pw, ph, border);
    if let Some(hi) = highlight {
        canvas.stroke_rect_px(px - 1, py - 1, pw + 2, ph + 2, hi);
    }

    // Corner rank + suit (razor sharp cell text)
    let rk = card.rank_str();
    let su = card.suit.symbol();
    let top_l = format!("{}{}", rk, su);
    canvas.put_text(col + 1, row + 1, &top_l, ink, Some(ivory), true);
    if ch >= 7 {
        let bot_r = format!("{}{}", su, rk);
        let bx = (col + cw).saturating_sub(bot_r.chars().count() + 1);
        canvas.put_text(bx, row + ch - 2, &bot_r, ink, Some(ivory), true);
    }

    // Center artwork scaled proportionally to card size!
    let cx = px + pw / 2;
    let cy = py + ph / 2;

    if cw >= 15 && ch >= 11 {
        // Large card: crisp sculpted pixel emblem or court crown + large rank!
        if card.rank >= 11 && card.rank <= 13 {
            // Subtle inner royal frame
            canvas.stroke_rect_px(px + 3, py + 5, pw - 6, ph - 10, rgb(216, 204, 176));
            // Crisp pixel crown above court letter
            let cr_y = cy - 6;
            canvas.fill_rect_px(cx - 4, cr_y + 2, 9, 2, gold);
            canvas.set_px(cx - 4, cr_y + 1, gold);
            canvas.set_px(cx - 4, cr_y, ink);
            canvas.set_px(cx, cr_y + 1, gold);
            canvas.set_px(cx, cr_y, ink);
            canvas.set_px(cx + 4, cr_y + 1, gold);
            canvas.set_px(cx + 4, cr_y, ink);
            draw_big_centered(canvas, cx, cy - 1, rk, 1, 1, ink, scale_rgb(ink, 0.8), false);
        } else if card.rank == 14 {
            draw_pixel_suit(canvas, cx, cy, (pw / 4).clamp(3, 5), card.suit, ink);
        } else {
            draw_big_centered(canvas, cx, cy - 6, rk, 1, 1, ink, scale_rgb(ink, 0.85), false);
            draw_pixel_suit(canvas, cx, cy + 5, 2, card.suit, ink);
        }
    } else if cw >= 9 && ch >= 7 {
        if card.rank >= 11 && card.rank <= 13 {
            canvas.fill_rect_px(cx - 2, cy - 3, 5, 1, gold);
            canvas.put_text(col + cw / 2, row + ch / 2, rk, ink, Some(ivory), true);
        } else {
            draw_pixel_suit(canvas, cx, cy, 2, card.suit, ink);
        }
    } else {
        canvas.put_text(col + cw / 2, row + ch / 2, su, ink, Some(ivory), true);
    }
}

/// Draws a crisp symmetric half-block pixel suit icon (`♠`, `♥`, `♦`, `♣`).
pub fn draw_pixel_suit(canvas: &mut PixelCanvas, cx: i32, cy: i32, rad: i32, suit: Suit, col: Rgb) {
    let r = rad.max(2);
    match suit {
        Suit::Diamonds => {
            for dy in -r..=r {
                let w = r - dy.abs();
                canvas.fill_rect_px(cx - w, cy + dy, w * 2 + 1, 1, col);
            }
        }
        Suit::Hearts => {
            let hr = (r / 2).max(1);
            canvas.fill_circle_px(cx - hr, cy - hr / 2, hr, col);
            canvas.fill_circle_px(cx + hr, cy - hr / 2, hr, col);
            for dy in 0..=r {
                let w = (r - dy).max(0);
                canvas.fill_rect_px(cx - w, cy + dy, w * 2 + 1, 1, col);
            }
        }
        Suit::Spades => {
            for dy in -r..=0 {
                let w = r + dy;
                canvas.fill_rect_px(cx - w, cy + dy, w * 2 + 1, 1, col);
            }
            let hr = (r / 2).max(1);
            canvas.fill_circle_px(cx - hr, cy + 1, hr, col);
            canvas.fill_circle_px(cx + hr, cy + 1, hr, col);
            canvas.fill_rect_px(cx - 1, cy + 1, 3, r, col);
            canvas.fill_rect_px(cx - hr, cy + r, hr * 2 + 1, 1, col);
        }
        Suit::Clubs => {
            let hr = (r / 2).max(1);
            canvas.fill_circle_px(cx, cy - hr, hr, col);
            canvas.fill_circle_px(cx - hr, cy + 1, hr, col);
            canvas.fill_circle_px(cx + hr, cy + 1, hr, col);
            canvas.fill_rect_px(cx - 1, cy + 1, 3, r, col);
            canvas.fill_rect_px(cx - hr, cy + r, hr * 2 + 1, 1, col);
        }
    }
}

/// Draws a clean stacked 3D casino chip pile in half-block pixels.
pub fn draw_chip_stack_px(canvas: &mut PixelCanvas, cx: i32, base_y: i32, amount: i64, label: &str) {
    let chips = [
        (500i64, rgb(148, 86, 198), rgb(242, 212, 128)),
        (100, rgb(44, 52, 68), rgb(238, 196, 102)),
        (50, rgb(64, 128, 206), rgb(236, 240, 246)),
        (25, rgb(54, 158, 104), rgb(236, 242, 232)),
        (5, rgb(194, 64, 76), rgb(242, 236, 226)),
    ];
    let mut rem = amount.max(0);
    let mut stack_idx = 0i32;
    for &(val, body, stripe) in &chips {
        if rem >= val && stack_idx < 3 {
            let cnt = ((rem / val) as i32).clamp(1, 5);
            rem %= val;
            let sx = cx + stack_idx * 9;
            for k in 0..cnt {
                let y = base_y - k * 2;
                canvas.fill_rect_px(sx - 3, y, 7, 2, scale_rgb(body, 0.78));
                canvas.set_px(sx - 2, y, stripe);
                canvas.set_px(sx, y, stripe);
                canvas.set_px(sx + 2, y, stripe);
            }
            let top_y = base_y - cnt * 2;
            canvas.fill_ellipse_px(sx, top_y, 3, 1, body);
            canvas.set_px(sx, top_y, stripe);
            stack_idx += 1;
        }
    }
    if !label.is_empty() {
        let r = ((base_y + 3) / 2) as usize;
        if r < canvas.h {
            canvas.put_text(
                (cx - 3).max(0) as usize,
                r,
                label,
                rgb(242, 206, 112),
                None,
                true,
            );
        }
    }
}

/// Draws a crisp 3D-shaded, full-axis-scaled pixel die (`size_px` = 9..22 pixels).
pub fn draw_die_px(
    canvas: &mut PixelCanvas,
    cx: i32,
    cy: i32,
    size_px: i32,
    value: u8,
    locked: bool,
    rolling: bool,
) {
    let s = size_px.clamp(7, 22);
    let x0 = cx - s / 2;
    let y0 = cy - s / 2;

    // Grounded drop shadow
    canvas.fill_rect_px(x0 + 2, y0 + 2, s, s, rgb(9, 11, 15));

    let face = if locked {
        rgb(252, 238, 196)
    } else if rolling {
        rgb(226, 224, 218)
    } else {
        rgb(242, 238, 228)
    };
    let border = if locked { rgb(236, 190, 84) } else { rgb(156, 150, 138) };
    let pip = if value == 1 || value == 4 {
        rgb(198, 48, 62)
    } else {
        rgb(28, 32, 44)
    };

    canvas.fill_rect_px(x0, y0, s, s, face);
    canvas.stroke_rect_px(x0, y0, s, s, border);
    if locked {
        canvas.stroke_rect_px(x0 - 1, y0 - 1, s + 2, s + 2, rgb(242, 206, 112));
    }

    let off = (s as f32 * 0.27).round() as i32;
    let pr = if s >= 15 { 2 } else { 1 };
    let mut dot = |dx: i32, dy: i32| {
        if pr == 2 {
            canvas.fill_rect_px(cx + dx - 1, cy + dy - 1, 3, 2, pip);
        } else {
            canvas.fill_rect_px(cx + dx, cy + dy, 2, 2, pip);
        }
    };
    match value {
        1 => dot(0, 0),
        2 => { dot(-off, -off); dot(off, off); }
        3 => { dot(-off, -off); dot(0, 0); dot(off, off); }
        4 => { dot(-off, -off); dot(off, -off); dot(-off, off); dot(off, off); }
        5 => { dot(-off, -off); dot(off, -off); dot(0, 0); dot(-off, off); dot(off, off); }
        _ => {
            dot(-off, -off); dot(off, -off);
            dot(-off, 0); dot(off, 0);
            dot(-off, off); dot(off, off);
        }
    }
}

/// Draws a large anti-aliased half-block spinning circular wheel (Roulette / Crazy Wheel)
/// dynamically scaled to `radius_px` in both X and Y!
pub fn draw_wheel_px(
    canvas: &mut PixelCanvas,
    cx: i32,
    cy: i32,
    radius_y: i32,
    sector_colors: &[Rgb],
    angle_rad: f32,
    ball_angle: Option<(f32, f32)>, // (angle, radius_frac)
    center_label: &str,
    center_bg: Rgb,
) {
    let ry = radius_y.clamp(8, 54);
    let rx = ((ry as f32) * 1.05).round() as i32; // half-block pixels are already ~square!
    let n = sector_colors.len().max(1);
    let wood_outer = rgb(78, 48, 30);
    let wood_inner = rgb(52, 32, 20);
    let brass = rgb(214, 174, 92);

    let y0 = (cy - ry - 3).max(0);
    let y1 = (cy + ry + 3).min(canvas.ph as i32 - 1);
    let x0 = (cx - rx - 3).max(0);
    let x1 = (cx + rx + 3).min(canvas.pw as i32 - 1);

    for y in y0..=y1 {
        let dy = (y - cy) as f32 / ry as f32;
        for x in x0..=x1 {
            let dx = (x - cx) as f32 / rx as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 1.08 {
                continue;
            }
            let col = if d > 0.94 {
                lerp_rgb(wood_outer, wood_inner, (d - 0.94) / 0.14)
            } else if d > 0.90 {
                brass
            } else if d > 0.50 {
                let mut a = dy.atan2(dx) - angle_rad;
                a = a.rem_euclid(std::f32::consts::TAU);
                let sec = ((a / std::f32::consts::TAU) * n as f32) as usize % n;
                let base = sector_colors[sec];
                let shade = if d < 0.56 { 0.82 } else if d > 0.85 { 1.10 } else { 1.0 };
                scale_rgb(base, shade)
            } else if d > 0.45 {
                brass
            } else {
                // Rotating brass turret spokes over mahogany hub
                let spoke_a = (dy.atan2(dx) - angle_rad * 0.7).rem_euclid(std::f32::consts::FRAC_PI_2);
                if d > 0.16 && (spoke_a < 0.12 || spoke_a > std::f32::consts::FRAC_PI_2 - 0.12) {
                    brass
                } else {
                    wood_inner
                }
            };
            canvas.set_px(x, y, col);
        }
    }

    // Center badge showing current/winning number
    if !center_label.is_empty() {
        let row = (cy / 2) as usize;
        let len = center_label.chars().count() + 2;
        let col = (cx - len as i32 / 2).max(0) as usize;
        canvas.put_pill(col, row, center_label, rgb(250, 246, 234), center_bg, true);
    }

    // Top golden pointer
    let ptr_r = ((cy - ry - 3).max(0) / 2) as usize;
    canvas.put_char(cx.max(0) as usize, ptr_r, '▼', rgb(246, 214, 112), None, true);

    // Orbiting ivory ball
    if let Some((ba, br)) = ball_angle {
        let bx = cx + (ba.cos() * rx as f32 * br).round() as i32;
        let by = cy + (ba.sin() * ry as f32 * br).round() as i32;
        canvas.fill_circle_px(bx, by, if ry >= 20 { 2 } else { 1 }, rgb(250, 248, 240));
    }
}
