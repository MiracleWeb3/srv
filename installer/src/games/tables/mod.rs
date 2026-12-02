//! 6 Casino Table & Dice Games for SRV Arcade V3 (64-bit HD Quadrant Edition):
//! - European Roulette (`create_roulette`)
//! - Vegas Craps (`create_craps`)
//! - Golden Sic Bo (`create_sic_bo`)
//! - Crazy Wheel Show (`create_crazy_tty`)
//! - Liar's Dice / Перудо (`create_liars_dice`)
//! - Farkle // Zonk (`create_farkle_zonk`)

mod crazy_tty;
mod craps;
mod farkle_zonk;
mod liars_dice;
mod roulette;
mod sic_bo;

pub use crazy_tty::create_crazy_tty;
pub use craps::create_craps;
pub use farkle_zonk::create_farkle_zonk;
pub use liars_dice::create_liars_dice;
pub use roulette::create_roulette;
pub use sic_bo::create_sic_bo;

use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::draw_hd_felt_table;
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};

pub const CHIP_STEPS: [i64; 6] = [10, 25, 50, 100, 250, 500];

/// Safe `(stage_top, stage_bot)` cell rows sitting cleanly between the top banner and bottom action dock.
#[inline]
pub fn stage_bounds(h: usize) -> (usize, usize) {
    let top = 4usize;
    let bot = if h >= 22 {
        h.saturating_sub(5)
    } else {
        h.saturating_sub(2)
    }
    .max(top + 8);
    (top, bot)
}

/// Luxury 64-bit HD Monte Carlo casino felt table with overhead studio spotlight,
/// polished mahogany wood rail, gilded brass inlay trim, and subtle corner rivets.
pub fn draw_signature_table(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sig_center: Rgb,
    sig_edge: Rgb,
    rail_col: Rgb,
) {
    let center = lerp_rgb(sig_center, th.bg2, 0.20);
    let edge = lerp_rgb(sig_edge, th.bg, 0.30);
    let wood = lerp_rgb(rail_col, WOOD_RAIL, 0.45);
    let gold = lerp_rgb(GOLD_TRIM, th.gold, 0.50);

    canvas.clear(edge);

    let top_hd = 2i32;
    let (_, stage_bot) = stage_bounds(canvas.h);
    let bot_hd = ((stage_bot * 2) as i32).min(canvas.hdh as i32).max(top_hd + 12);

    // Rich overhead-lit baize center + mahogany wood rail + gilded brass inlay trim
    let lit_center = lerp_rgb(center, gold, 0.08);
    draw_hd_felt_table(canvas, top_hd, bot_hd, lit_center, edge, wood, gold);

    let hdw = canvas.hdw as i32;
    let stage_hd_h = (bot_hd - top_hd).max(8);

    // Subtle brass corner rivets & inner rail sheen
    if hdw >= 48 && stage_hd_h >= 20 {
        let rivet = lerp_rgb(gold, rgb(255, 248, 212), 0.35);
        for &(rx, ry) in &[
            (7, top_hd + 4),
            (hdw - 8, top_hd + 4),
            (7, bot_hd - 5),
            (hdw - 8, bot_hd - 5),
        ] {
            canvas.fill_ellipse_hd(rx, ry, 2, 1, rivet);
        }
    }
}

/// Crisp 3D HD casino chip marker placed directly onto a betting cell (`hcx`, `hcy` in HD space).
pub fn draw_mini_chip_hd(canvas: &mut PixelCanvas, hcx: i32, hcy: i32, amount: i64) {
    if amount <= 0 {
        return;
    }
    let (body, stripe) = if amount >= 500 {
        (rgb(154, 88, 206), rgb(252, 224, 134))
    } else if amount >= 100 {
        (rgb(44, 52, 70), rgb(246, 208, 112))
    } else if amount >= 50 {
        (rgb(62, 134, 214), rgb(244, 246, 252))
    } else if amount >= 25 {
        (rgb(52, 168, 108), rgb(244, 248, 238))
    } else {
        (rgb(206, 66, 78), rgb(250, 244, 234))
    };

    // Soft cast shadow + stacked chip edge rim
    canvas.fill_ellipse_hd(hcx + 2, hcy + 2, 5, 2, rgb(7, 10, 12));
    canvas.fill_ellipse_hd(hcx, hcy + 1, 5, 2, scale_rgb(body, 0.52));
    canvas.fill_ellipse_hd(hcx, hcy, 5, 2, lerp_rgb(body, rgb(255, 255, 255), 0.14));
    // Edge clay inlay stripes
    canvas.fill_rect_hd(hcx - 4, hcy, 2, 1, stripe);
    canvas.fill_rect_hd(hcx + 3, hcy, 2, 1, stripe);
    canvas.fill_rect_hd(hcx - 1, hcy - 2, 2, 1, stripe);
    canvas.fill_rect_hd(hcx - 1, hcy + 1, 2, 1, stripe);
    // Center metallic inlay dot
    canvas.fill_rect_hd(hcx - 1, hcy, 2, 1, lerp_rgb(stripe, GOLD_TRIM, 0.4));
}

/// Unicode die pip glyph for crisp inline Russian banners (`⚀..⚅`).
pub fn die_glyph(v: u8) -> &'static str {
    match v {
        1 => "⚀",
        2 => "⚁",
        3 => "⚂",
        4 => "⚃",
        5 => "⚄",
        _ => "⚅",
    }
}

/// Clean ruble formatting (`1 250 ₽`).
pub fn fmt_rub(v: i64) -> String {
    format!("{} ₽", crate::engine::ui::fmt_num(v))
}

/// Soft casino colors that stay calm on all monitors.
pub const CASINO_RED: Rgb = rgb(186, 48, 60);
pub const CASINO_BLACK: Rgb = rgb(28, 32, 42);
pub const CASINO_GREEN: Rgb = rgb(38, 148, 88);
pub const WOOD_RAIL: Rgb = rgb(94, 62, 38);
pub const GOLD_TRIM: Rgb = rgb(228, 190, 96);
