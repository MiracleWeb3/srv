//! 6 Casino Table & Dice Games for SRV Arcade V3:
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
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};

pub const CHIP_STEPS: [i64; 6] = [10, 25, 50, 100, 250, 500];

/// Calm table felt/wood gradient harmonizing each game's signature surface with the active Theme.
pub fn draw_signature_table(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sig_center: Rgb,
    sig_edge: Rgb,
    rail_col: Rgb,
) {
    let center = lerp_rgb(sig_center, th.bg2, 0.24);
    let edge = lerp_rgb(sig_edge, th.bg, 0.34);
    canvas.clear(edge);
    crate::engine::ui::draw_calm_table_bg(canvas, center, edge);

    // Subtle wooden / brass perimeter rail framing the playing stage cleanly above action dock
    let top_py = 4;
    let bot_py = (canvas.h.saturating_sub(4) * 2).saturating_sub(2) as i32;
    let rail_w = canvas.pw as i32 - 4;
    let rail_h = (bot_py - top_py).max(4);
    if rail_w > 12 && rail_h > 8 {
        let trim = lerp_rgb(rail_col, th.border, 0.35);
        canvas.stroke_rect_px(2, top_py, rail_w, rail_h, trim);
        canvas.stroke_rect_px(3, top_py + 1, rail_w - 2, rail_h - 2, scale_rgb(trim, 0.55));
    }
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
