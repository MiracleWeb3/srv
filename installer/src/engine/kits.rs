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

/// Draws a luxury 32-bit/64-bit HD playing card in `2×2` Quadrant space (`540×130` at `270×65`),
/// with soft drop shadow, subtle ivory linen sheen, crisp beveled border, sculpted HD suit pips,
/// and jeweled gold court crowns (J/Q/K).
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
    let hx = (col * 2) as i32;
    let hy = (row * 2) as i32;
    let hw = (cw * 2) as i32;
    let hh = (ch * 2) as i32;

    // Soft layered drop shadow underneath card
    canvas.fill_rect_alpha_hd(hx + 3, hy + 2, hw, hh, rgb(6, 9, 10), 0.72);
    canvas.fill_rect_alpha_hd(hx + 4, hy + 3, hw, hh, rgb(4, 6, 8), 0.38);

    if face_down {
        let back_top = rgb(34, 56, 98);
        let back_bot = rgb(20, 34, 64);
        let back_in = rgb(44, 70, 122);
        let gold = rgb(228, 196, 114);
        let trim = highlight.unwrap_or(rgb(148, 182, 232));
        canvas.fill_rect_grad_v_hd(hx, hy, hw, hh, back_top, back_bot);
        canvas.stroke_rect_hd(hx, hy, hw, hh, trim);
        if hw >= 14 && hh >= 10 {
            canvas.fill_rect_grad_v_hd(hx + 3, hy + 2, hw - 6, hh - 4, back_in, back_bot);
            canvas.stroke_rect_hd(hx + 3, hy + 2, hw - 6, hh - 4, gold);
            canvas.stroke_rect_hd(hx + 5, hy + 3, hw - 10, hh - 6, scale_rgb(gold, 0.55));
            // Ornate gilded diamond filigree emblem
            let hcx = hx + hw / 2;
            let hcy = hy + hh / 2;
            let ry = (hh / 4).clamp(2, 6) as f32;
            let rx = ry * 1.9;
            let outer = [
                (hcx as f32, hcy as f32 - ry),
                (hcx as f32 + rx, hcy as f32),
                (hcx as f32, hcy as f32 + ry),
                (hcx as f32 - rx, hcy as f32),
            ];
            canvas.fill_poly_grad_hd(&outer, rgb(248, 222, 138), rgb(178, 132, 52), Some(rgb(18, 28, 52)));
            if ry >= 3.0 {
                let iry = ry * 0.52;
                let irx = rx * 0.52;
                let inner = [
                    (hcx as f32, hcy as f32 - iry),
                    (hcx as f32 + irx, hcy as f32),
                    (hcx as f32, hcy as f32 + iry),
                    (hcx as f32 - irx, hcy as f32),
                ];
                canvas.fill_poly_hd(&inner, back_top);
            }
        }
        return;
    }

    // Subtle warm ivory vertical sheen (32-bit tactile linen feel)
    let ivory_top = if highlight.is_some() { rgb(254, 250, 236) } else { rgb(246, 242, 232) };
    let ivory_bot = if highlight.is_some() { rgb(242, 235, 212) } else { rgb(228, 222, 206) };
    let ivory_mid = lerp_rgb(ivory_top, ivory_bot, 0.35);
    let border_hi = highlight.unwrap_or(rgb(212, 204, 186));
    let border_lo = highlight.unwrap_or(rgb(142, 134, 118));
    let ink = card.suit.ink();
    let gold_hi = rgb(248, 212, 102);
    let gold_lo = rgb(174, 122, 34);

    canvas.fill_rect_grad_v_hd(hx, hy, hw, hh, ivory_top, ivory_bot);
    // 3D beveled edge (bright top/left, shaded bottom/right)
    canvas.fill_rect_hd(hx, hy, hw, 1, border_hi);
    canvas.fill_rect_hd(hx, hy, 1, hh, border_hi);
    canvas.fill_rect_hd(hx, hy + hh - 1, hw, 1, border_lo);
    canvas.fill_rect_hd(hx + hw - 1, hy, 1, hh, border_lo);
    if let Some(hi) = highlight {
        canvas.stroke_rect_hd(hx - 1, hy - 1, hw + 2, hh + 2, hi);
        canvas.stroke_rect_hd(hx - 2, hy - 1, hw + 4, hh + 2, scale_rgb(hi, 0.65));
    }

    // Corner rank + suit (razor sharp cell text)
    let rk = card.rank_str();
    let su = card.suit.symbol();
    let top_l = format!("{}{}", rk, su);
    canvas.put_text(col + 1, row + 1, &top_l, ink, Some(ivory_top), true);
    if ch >= 7 {
        let bot_r = format!("{}{}", su, rk);
        let bx = (col + cw).saturating_sub(bot_r.chars().count() + 1);
        canvas.put_text(bx, row + ch - 2, &bot_r, ink, Some(ivory_bot), true);
    }

    // Center HD artwork
    let cx_px = col as i32 + cw as i32 / 2;
    let hcx = hx + hw / 2;
    let hcy = hy + hh / 2;

    if cw >= 15 && ch >= 11 {
        if card.rank >= 11 && card.rank <= 13 {
            // Ornate double royal gilded inner court frame
            canvas.fill_rect_grad_v_hd(hx + 6, hy + 5, hw - 12, hh - 10, lerp_rgb(ivory_top, gold_hi, 0.08), lerp_rgb(ivory_bot, gold_lo, 0.08));
            canvas.stroke_rect_hd(hx + 6, hy + 5, hw - 12, hh - 10, rgb(206, 184, 134));
            canvas.stroke_rect_hd(hx + 8, hy + 6, hw - 16, hh - 12, rgb(228, 214, 178));
            // 32-bit HD jeweled gold crown above court letter!
            let cr_y = hcy as f32 - 6.0;
            let crown_pts = [
                (hcx as f32 - 9.0, cr_y + 3.0),
                (hcx as f32 - 10.0, cr_y - 2.0),
                (hcx as f32 - 4.0, cr_y + 0.5),
                (hcx as f32, cr_y - 3.5),
                (hcx as f32 + 4.0, cr_y + 0.5),
                (hcx as f32 + 10.0, cr_y - 2.0),
                (hcx as f32 + 9.0, cr_y + 3.0),
            ];
            canvas.fill_poly_grad_hd(&crown_pts, gold_hi, gold_lo, Some(rgb(72, 48, 18)));
            canvas.fill_circle_hd(hcx, (cr_y + 1.0) as i32, 1, ink);
            draw_big_centered(canvas, cx_px, hcy - 1, rk, 1, 1, ink, scale_rgb(ink, 0.72), false);
            draw_pixel_suit_hd(canvas, hcx, hcy + 7, 2.2, card.suit, ink);
        } else if card.rank == 14 {
            draw_pixel_suit_hd(canvas, hcx, hcy, ((hh / 4) as f32).clamp(3.5, 6.2), card.suit, ink);
        } else {
            draw_big_centered(canvas, cx_px, hcy - 6, rk, 1, 1, ink, scale_rgb(ink, 0.78), false);
            draw_pixel_suit_hd(canvas, hcx, hcy + 5, 2.8, card.suit, ink);
        }
    } else if cw >= 9 && ch >= 7 {
        if card.rank >= 11 && card.rank <= 13 {
            let cr_y = hcy as f32 - 4.0;
            let crown_pts = [
                (hcx as f32 - 5.0, cr_y + 2.0),
                (hcx as f32 - 5.0, cr_y - 1.0),
                (hcx as f32, cr_y - 2.0),
                (hcx as f32 + 5.0, cr_y - 1.0),
                (hcx as f32 + 5.0, cr_y + 2.0),
            ];
            canvas.fill_poly_grad_hd(&crown_pts, gold_hi, gold_lo, None);
            canvas.put_text(col + cw / 2, row + ch / 2, rk, ink, Some(ivory_mid), true);
        } else {
            draw_pixel_suit_hd(canvas, hcx, hcy, 2.5, card.suit, ink);
        }
    } else {
        canvas.put_text(col + cw / 2, row + ch / 2, su, ink, Some(ivory_mid), true);
    }
}

/// Sculpted 2×2 Quadrant HD suit emblem (`♠`, `♥`, `♦`, `♣`) with top-left specular bevel!
pub fn draw_pixel_suit_hd(canvas: &mut PixelCanvas, hcx: i32, hcy: i32, rad_y: f32, suit: Suit, col: Rgb) {
    let r = rad_y.max(2.0);
    let rx = r * 2.0;
    let cx = hcx as f32;
    let cy = hcy as f32;
    let hi = lerp_rgb(col, rgb(255, 240, 236), 0.25);
    let lo = scale_rgb(col, 0.68);
    let out = Some(scale_rgb(col, 0.42));

    match suit {
        Suit::Diamonds => {
            let pts = [(cx, cy - r), (cx + rx * 0.85, cy), (cx, cy + r), (cx - rx * 0.85, cy)];
            canvas.fill_poly_grad_hd(&pts, hi, lo, out);
            canvas.line_hd((cx - rx * 0.25) as i32, (cy - r * 0.45) as i32, (cx - rx * 0.05) as i32, (cy - r * 0.72) as i32, lerp_rgb(hi, rgb(255, 255, 255), 0.45));
        }
        Suit::Hearts => {
            let hr = (r * 0.52).max(1.2);
            canvas.fill_sphere_hd((cx - rx * 0.36) as i32, (cy - r * 0.28) as i32, hr, col, hi, lo, None);
            canvas.fill_sphere_hd((cx + rx * 0.36) as i32, (cy - r * 0.28) as i32, hr, col, hi, lo, None);
            let tri = [(cx - rx * 0.84, cy - r * 0.14), (cx + rx * 0.84, cy - r * 0.14), (cx, cy + r * 0.98)];
            canvas.fill_poly_grad_hd(&tri, col, lo, None);
        }
        Suit::Spades => {
            let tri = [(cx, cy - r * 0.98), (cx + rx * 0.84, cy + r * 0.16), (cx - rx * 0.84, cy + r * 0.16)];
            canvas.fill_poly_grad_hd(&tri, hi, col, None);
            let hr = (r * 0.46).max(1.2);
            canvas.fill_sphere_hd((cx - rx * 0.36) as i32, (cy + r * 0.24) as i32, hr, col, hi, lo, None);
            canvas.fill_sphere_hd((cx + rx * 0.36) as i32, (cy + r * 0.24) as i32, hr, col, hi, lo, None);
            let stem = [(cx - rx * 0.16, cy + r * 0.25), (cx + rx * 0.16, cy + r * 0.25), (cx + rx * 0.42, cy + r * 0.96), (cx - rx * 0.42, cy + r * 0.96)];
            canvas.fill_poly_grad_hd(&stem, col, lo, None);
        }
        Suit::Clubs => {
            let hr = (r * 0.46).max(1.2);
            canvas.fill_sphere_hd(hcx, (cy - r * 0.44) as i32, hr, col, hi, lo, None);
            canvas.fill_sphere_hd((cx - rx * 0.42) as i32, (cy + r * 0.14) as i32, hr, col, hi, lo, None);
            canvas.fill_sphere_hd((cx + rx * 0.42) as i32, (cy + r * 0.14) as i32, hr, col, hi, lo, None);
            let stem = [(cx - rx * 0.16, cy + r * 0.18), (cx + rx * 0.16, cy + r * 0.18), (cx + rx * 0.42, cy + r * 0.96), (cx - rx * 0.42, cy + r * 0.96)];
            canvas.fill_poly_grad_hd(&stem, col, lo, None);
        }
    }
}

/// Backward-compatible wrapper routing `draw_pixel_suit` straight into 2×2 HD sculpted rendering!
#[allow(dead_code)]
pub fn draw_pixel_suit(canvas: &mut PixelCanvas, cx: i32, cy: i32, rad: i32, suit: Suit, col: Rgb) {
    draw_pixel_suit_hd(canvas, cx * 2 + 1, cy, rad.max(2) as f32, suit, col);
}

/// Draws a 32-bit HD stacked 3D casino chip pile with edge inlay stripes and metallic rim sheen.
pub fn draw_chip_stack_px(canvas: &mut PixelCanvas, cx: i32, base_y: i32, amount: i64, label: &str) {
    let chips = [
        (500i64, rgb(148, 86, 198), rgb(246, 218, 134)),
        (100, rgb(46, 54, 72), rgb(242, 200, 108)),
        (50, rgb(64, 132, 210), rgb(240, 244, 250)),
        (25, rgb(54, 164, 108), rgb(240, 246, 236)),
        (5, rgb(202, 66, 78), rgb(246, 240, 230)),
    ];
    let mut rem = amount.max(0);
    let mut stack_idx = 0i32;
    let hcx0 = cx * 2 + 1;
    for &(val, body, stripe) in &chips {
        if rem >= val && stack_idx < 3 {
            let cnt = ((rem / val) as i32).clamp(1, 5);
            rem %= val;
            let sx = hcx0 + stack_idx * 18;
            canvas.fill_ellipse_hd(sx + 2, base_y + 2, 7, 2, rgb(7, 10, 11));
            for k in 0..cnt {
                let y = base_y - k * 2;
                canvas.fill_rect_grad_h_hd(sx - 6, y, 13, 2, scale_rgb(body, 0.92), scale_rgb(body, 0.54));
                canvas.fill_rect_hd(sx - 4, y, 2, 1, stripe);
                canvas.fill_rect_hd(sx, y, 2, 1, stripe);
                canvas.fill_rect_hd(sx + 4, y, 2, 1, stripe);
            }
            let top_y = base_y - cnt * 2;
            canvas.fill_ellipse_hd(sx, top_y, 7, 2, lerp_rgb(body, rgb(255, 255, 255), 0.14));
            canvas.stroke_ellipse_hd(sx, top_y, 5, 1, stripe);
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

/// Draws a 32-bit/64-bit HD 3D beveled ivory die with rounded corners, specular bevels,
/// soft shadow, and recessed 3D circular shaded pips (`size_px` = 7..22 visual rows).
pub fn draw_die_px(
    canvas: &mut PixelCanvas,
    cx: i32,
    cy: i32,
    size_px: i32,
    value: u8,
    locked: bool,
    rolling: bool,
) {
    let sh = size_px.clamp(7, 22);
    let sw = sh * 2;
    let hcx = cx * 2 + 1;
    let x0 = hcx - sw / 2;
    let y0 = cy - sh / 2;

    // Grounded soft 3D shadow
    canvas.fill_rect_alpha_hd(x0 + 3, y0 + 2, sw, sh, rgb(6, 8, 12), 0.72);
    canvas.fill_rect_alpha_hd(x0 + 4, y0 + 3, sw, sh, rgb(4, 6, 9), 0.35);

    let (top_face, bot_face, bevel_hi, bevel_lo) = if locked {
        (rgb(255, 244, 206), rgb(228, 204, 148), rgb(252, 226, 134), rgb(186, 142, 54))
    } else if rolling {
        (rgb(232, 232, 228), rgb(192, 194, 198), rgb(246, 246, 248), rgb(124, 128, 138))
    } else {
        (rgb(250, 247, 238), rgb(218, 212, 198), rgb(255, 254, 248), rgb(146, 140, 128))
    };
    let pip_col = if value == 1 || value == 4 {
        rgb(206, 48, 62)
    } else {
        rgb(26, 30, 44)
    };

    // Main beveled die body (softened 1px rounded corners)
    canvas.fill_rect_grad_v_hd(x0 + 1, y0, sw - 2, sh, top_face, bot_face);
    canvas.fill_rect_grad_v_hd(x0, y0 + 1, sw, sh - 2, top_face, bot_face);
    // 3D studio top-left specular bevel + bottom-right shadow bevel
    canvas.fill_rect_hd(x0 + 1, y0, sw - 2, 1, bevel_hi);
    canvas.fill_rect_hd(x0, y0 + 1, 1, sh - 2, bevel_hi);
    canvas.fill_rect_hd(x0 + 1, y0 + sh - 1, sw - 2, 1, bevel_lo);
    canvas.fill_rect_hd(x0 + sw - 1, y0 + 1, 1, sh - 2, bevel_lo);

    if locked {
        canvas.stroke_rect_hd(x0 - 1, y0 - 1, sw + 2, sh + 2, rgb(246, 208, 108));
    }

    let off_y = (sh as f32 * 0.27).round() as i32;
    let off_x = off_y * 2;
    let pr = (sh as f32 * 0.115).clamp(1.1, 2.3);
    let mut dot = |dx: i32, dy: i32| {
        let px = hcx + dx;
        let py = cy + dy;
        // Recessed dimple rim highlight on lower-right
        canvas.fill_ellipse_hd(px + 1, py + 1, (pr * 1.9) as i32, pr as i32, bevel_hi);
        // Glossy recessed pip core
        canvas.fill_sphere_hd(px, py, pr, pip_col, lerp_rgb(pip_col, rgb(255, 240, 236), 0.35), scale_rgb(pip_col, 0.5), None);
    };
    match value {
        1 => dot(0, 0),
        2 => { dot(-off_x, -off_y); dot(off_x, off_y); }
        3 => { dot(-off_x, -off_y); dot(0, 0); dot(off_x, off_y); }
        4 => { dot(-off_x, -off_y); dot(off_x, -off_y); dot(-off_x, off_y); dot(off_x, off_y); }
        5 => { dot(-off_x, -off_y); dot(off_x, -off_y); dot(0, 0); dot(-off_x, off_y); dot(off_x, off_y); }
        _ => {
            dot(-off_x, -off_y); dot(off_x, -off_y);
            dot(-off_x, 0); dot(off_x, 0);
            dot(-off_x, off_y); dot(off_x, off_y);
        }
    }
}

/// Draws a 64-bit HD glossy mahogany & brass circular wheel (Roulette / Crazy Wheel) directly in
/// `2×2` Quadrant HD space (`540×130` at `270×65`) with 2× smoother edges, radial gold pocket frets,
/// directional studio wood lighting, diamond deflectors, metallic turret speculars, and a 3D Phong ivory ball!
pub fn draw_wheel_px(
    canvas: &mut PixelCanvas,
    cx: i32,
    cy: i32,
    radius_y: i32,
    sector_colors: &[Rgb],
    angle_rad: f32,
    ball_angle: Option<(f32, f32)>,
    center_label: &str,
    center_bg: Rgb,
) {
    let ry = radius_y.clamp(8, 54);
    let rx = ((ry as f32) * 2.08).round() as i32; // 2× horizontal HD density for razor-smooth circles!
    let hcx = cx * 2 + 1;
    let n = sector_colors.len().max(1);
    let wood_hi = rgb(104, 62, 36);
    let wood_mid = rgb(72, 42, 24);
    let wood_lo = rgb(38, 22, 13);
    let brass_hi = rgb(252, 224, 132);
    let brass_lo = rgb(146, 108, 44);

    let y0 = (cy - ry - 4).max(0);
    let y1 = (cy + ry + 4).min(canvas.hdh as i32 - 1);
    let x0 = (hcx - rx - 6).max(0);
    let x1 = (hcx + rx + 6).min(canvas.hdw as i32 - 1);

    for y in y0..=y1 {
        let dy = (y - cy) as f32 / ry as f32;
        let off = y as usize * canvas.hdw;
        for x in x0..=x1 {
            let dx = (x - hcx) as f32 / rx as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 1.12 {
                continue;
            }
            // Directional top-left studio lighting factor
            let light = (0.78 - 0.34 * (dx * 0.65 + dy * 0.75)).clamp(0.45, 1.25);

            if d > 1.07 {
                // Soft ambient shadow rim underneath wheel bowl
                canvas.hd_pixels[off + x as usize] = lerp_rgb(canvas.hd_pixels[off + x as usize], rgb(6, 8, 9), 0.65);
                continue;
            }
            let ang = dy.atan2(dx);
            let col = if d > 0.93 {
                // Polished mahogany bowl with woodgrain ring + 8 brass diamond deflectors!
                let defl_a = (ang + std::f32::consts::PI).rem_euclid(std::f32::consts::FRAC_PI_4);
                let on_deflector = d > 0.96 && d < 1.02 && (defl_a < 0.06 || defl_a > std::f32::consts::FRAC_PI_4 - 0.06);
                if on_deflector {
                    scale_rgb(brass_hi, light)
                } else {
                    let grain = ((d * 48.0).sin() * 0.5 + 0.5) * 0.14;
                    let wbase = lerp_rgb(wood_hi, wood_lo, ((d - 0.93) / 0.14).clamp(0.0, 1.0) + grain);
                    scale_rgb(wbase, light)
                }
            } else if d > 0.89 {
                // Gleaming outer brass track lip
                let spec = ((dx + dy + 0.6).abs() < 0.42) as i32;
                let b = if spec != 0 { brass_hi } else { lerp_rgb(brass_lo, brass_hi, 0.55) };
                scale_rgb(b, light)
            } else if d > 0.49 {
                // Crisp radial pockets with golden fret separators!
                let a = (ang - angle_rad).rem_euclid(std::f32::consts::TAU);
                let sec_f = (a / std::f32::consts::TAU) * n as f32;
                let sec = (sec_f as usize) % n;
                let frac = sec_f.fract();
                let fret_w = (0.045 * (37.0 / n as f32).clamp(0.5, 1.4)).min(0.10);
                if frac < fret_w || frac > 1.0 - fret_w {
                    scale_rgb(brass_lo, light * 1.15)
                } else {
                    let base = sector_colors[sec];
                    let radial = if d < 0.56 {
                        0.76
                    } else if d > 0.83 {
                        1.12
                    } else {
                        1.0
                    };
                    scale_rgb(base, radial * (0.86 + 0.18 * light))
                }
            } else if d > 0.44 {
                scale_rgb(brass_hi, light * 0.92)
            } else {
                // Polished mahogany central cone + gleaming 4-spoke brass turret with specular highlight!
                let spoke_a = (ang - angle_rad * 0.72).rem_euclid(std::f32::consts::FRAC_PI_2);
                if d < 0.16 {
                    scale_rgb(brass_hi, light * 1.08)
                } else if spoke_a < 0.10 || spoke_a > std::f32::consts::FRAC_PI_2 - 0.10 {
                    scale_rgb(lerp_rgb(brass_lo, brass_hi, (1.0 - d * 1.6).clamp(0.2, 1.0)), light * 1.05)
                } else {
                    scale_rgb(lerp_rgb(wood_mid, wood_lo, (d / 0.44).clamp(0.0, 1.0)), light)
                }
            };
            canvas.hd_pixels[off + x as usize] = col;
        }
    }

    // Center badge showing current/winning number
    if !center_label.is_empty() {
        let row = (cy / 2) as usize;
        let len = center_label.chars().count() + 2;
        let col = (cx - len as i32 / 2).max(0) as usize;
        canvas.put_pill(col, row, center_label, rgb(250, 246, 234), center_bg, true);
    }

    // Top golden studio pointer
    let ptr_r = ((cy - ry - 3).max(0) / 2) as usize;
    canvas.put_char(cx.max(0) as usize, ptr_r, '▼', rgb(252, 220, 112), None, true);

    // 3D Phong-shaded glossy ivory ball with soft motion shadow!
    if let Some((ba, br)) = ball_angle {
        let bx = hcx + (ba.cos() * rx as f32 * br).round() as i32;
        let by = cy + (ba.sin() * ry as f32 * br).round() as i32;
        let ball_r = if ry >= 22 { 2.0 } else { 1.35 };
        canvas.fill_ellipse_hd(bx + 2, by + 1, (ball_r * 2.0) as i32, ball_r as i32, rgb(14, 10, 8));
        canvas.fill_sphere_hd(bx, by, ball_r, rgb(246, 242, 230), rgb(255, 255, 255), rgb(182, 168, 146), None);
    }
}
