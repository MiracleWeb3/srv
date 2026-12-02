//! Crypto & Totalisator genre (10 games) — pure-Rust std-only full-axis scaled implementations.

mod arena;
mod buckshot;
mod crash;
mod degen;
mod dice_limbo;
mod mines;
mod plinko;
mod roach;
mod scratch;
mod tower;

pub use arena::create_tty_arena;
pub use buckshot::create_tty_buckshot;
pub use crash::create_crash_ascent;
pub use degen::create_degen_tick;
pub use dice_limbo::create_dice_limbo;
pub use mines::create_mines_depth;
pub use plinko::create_plinko;
pub use roach::create_turbo_roach;
pub use scratch::create_scratch_tty;
pub use tower::create_tower_climb;

use crate::engine::canvas::PixelCanvas;
use crate::engine::ui::fmt_num;
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};

pub const BET_STEPS: &[i64] = &[10, 25, 50, 100, 250, 500, 1000, 2500];
pub const START_BANK: i64 = 1000;

/// Playfield rectangle between top stats/banner and bottom action dock.
#[derive(Clone, Copy)]
pub struct StageRect {
    pub x0: usize,
    pub y0: usize,
    pub w: usize,
    pub h: usize,
    pub px0: i32,
    pub py0: i32,
    pub pw: i32,
    pub ph: i32,
}

impl StageRect {
    /// Computes responsive playfield bounds leaving row 0 (stats), row 1..top_pad (banner),
    /// and bottom dock (`draw_action_buttons` + row `h-1` chrome strip) completely clear.
    pub fn compute(canvas_w: usize, canvas_h: usize, top_rows: usize) -> Self {
        let dock_rows = if canvas_h >= 22 { 4 } else { 2 };
        let y0 = top_rows.min(canvas_h.saturating_sub(dock_rows + 2));
        let y1 = canvas_h.saturating_sub(dock_rows).max(y0 + 2);
        let x0 = if canvas_w >= 110 { 2 } else { 1 };
        let w = canvas_w.saturating_sub(x0 * 2).max(16);
        let h = y1.saturating_sub(y0).max(4);
        Self {
            x0,
            y0,
            w,
            h,
            px0: x0 as i32,
            py0: (y0 * 2) as i32,
            pw: w as i32,
            ph: (h * 2) as i32,
        }
    }

    pub fn cx_px(&self) -> i32 {
        self.px0 + self.pw / 2
    }

    pub fn cy_px(&self) -> i32 {
        self.py0 + self.ph / 2
    }

    /// Native 2×2 Quadrant HD stage origin X (`= px0 * 2`).
    pub fn hx0(&self) -> i32 {
        self.px0 * 2
    }

    /// Native 2×2 Quadrant HD stage origin Y (`= py0`).
    pub fn hy0(&self) -> i32 {
        self.py0
    }

    /// Native 2×2 Quadrant HD stage width (`= pw * 2`).
    pub fn hdw(&self) -> i32 {
        self.pw * 2
    }

    /// Native 2×2 Quadrant HD stage height (`= ph`).
    pub fn hdh(&self) -> i32 {
        self.ph
    }

    /// Native 2×2 Quadrant HD horizontal center.
    pub fn hcx(&self) -> i32 {
        self.hx0() + self.hdw() / 2
    }

    /// Native 2×2 Quadrant HD vertical center.
    pub fn hcy(&self) -> i32 {
        self.hy0() + self.hdh() / 2
    }
}

/// Crisp 32-bit 3D beveled HD tile/panel with vertical gradient, top/left highlight bevel,
/// bottom/right shadow bevel, and optional outer border.
#[allow(clippy::too_many_arguments)]
pub fn draw_bevel_tile_hd(
    canvas: &mut PixelCanvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    top_col: Rgb,
    bot_col: Rgb,
    hi_edge: Rgb,
    lo_edge: Rgb,
    border: Option<Rgb>,
) {
    if w < 2 || h < 2 {
        return;
    }
    canvas.fill_rect_grad_v_hd(x, y, w, h, top_col, bot_col);
    // Top & left bright specular bevel
    canvas.fill_rect_hd(x + 1, y + 1, (w - 2).max(1), 1, hi_edge);
    canvas.fill_rect_hd(x + 1, y + 1, 1, (h - 2).max(1), hi_edge);
    // Bottom & right deep shadow bevel
    canvas.fill_rect_hd(x + 1, y + h - 2, (w - 2).max(1), 1, lo_edge);
    canvas.fill_rect_hd(x + w - 2, y + 1, 1, (h - 2).max(1), lo_edge);
    if let Some(bdr) = border {
        canvas.stroke_rect_hd(x, y, w, h, bdr);
    }
}

/// Crisp 4-point HD specular star glint for gems, foil sparkles, and jackpot wins.
pub fn draw_star_glint_hd(canvas: &mut PixelCanvas, hcx: i32, hcy: i32, r_y: i32, col: Rgb, alpha: f32) {
    if r_y <= 0 || alpha <= 0.02 {
        return;
    }
    let rx = (r_y * 2) as f32;
    let ry = r_y as f32;
    let cx = hcx as f32;
    let cy = hcy as f32;
    canvas.aa_line_hd(cx - rx, cy, cx + rx, cy, col, alpha);
    canvas.aa_line_hd(cx, cy - ry, cx, cy + ry, col, alpha);
    canvas.blend_hd(hcx, hcy, rgb(255, 255, 255), alpha.min(1.0));
}

pub fn fmt_rub(n: i64) -> String {
    format!("{} ₽", fmt_num(n))
}

pub fn fmt_signed_rub(n: i64) -> String {
    if n > 0 {
        format!("+{} ₽", fmt_num(n))
    } else if n < 0 {
        format!("-{} ₽", fmt_num(n.abs()))
    } else {
        "0 ₽".to_string()
    }
}

pub fn clamp_bet(bet: i64, bank: i64) -> i64 {
    if bank <= 0 {
        return BET_STEPS[0];
    }
    if bet <= bank {
        return bet.max(BET_STEPS[0].min(bank));
    }
    for &b in BET_STEPS.iter().rev() {
        if b <= bank {
            return b;
        }
    }
    bank.max(1)
}

pub fn step_bet(current: i64, dir: i32, bank: i64) -> i64 {
    if bank <= 0 {
        return BET_STEPS[0];
    }
    let idx = BET_STEPS
        .iter()
        .position(|&b| b >= current)
        .unwrap_or(BET_STEPS.len() - 1);
    let next_idx = if dir > 0 {
        (idx + 1).min(BET_STEPS.len() - 1)
    } else {
        idx.saturating_sub(1)
    };
    let cand = BET_STEPS[next_idx];
    if cand <= bank {
        cand
    } else {
        clamp_bet(cand, bank)
    }
}

/// Calm subtle dark backdrop gradient tailored to the active theme.
pub fn clear_calm_stage(canvas: &mut PixelCanvas, th: &Theme) {
    let top = scale_rgb(th.bg, 0.92);
    let bot = lerp_rgb(th.bg, th.bg2, 0.72);
    canvas.clear_grad_v(top, bot);
}

/// Computes responsive BigFont integer scale `(sx, sy)` so headline numbers stay giant on 270×65
/// and fit cleanly on 80×24.
pub fn pick_big_scale(avail_w_px: i32, avail_h_px: i32, text: &str, max_sx: i32, max_sy: i32) -> (i32, i32) {
    let chars = text.chars().count().max(1) as i32;
    let mut sx = max_sx.max(1);
    while sx > 1 && chars * 6 * sx > avail_w_px {
        sx -= 1;
    }
    let mut sy = max_sy.max(1).min(sx);
    while sy > 1 && 7 * sy > avail_h_px {
        sy -= 1;
    }
    (sx.max(1), sy.max(1))
}

/// Deterministic decorative ambient starfield for space/crypto stages.
#[allow(dead_code)]
pub fn draw_starfield(canvas: &mut PixelCanvas, st: &StageRect, t: f32, speed: f32, th: &Theme) {
    let dim1 = lerp_rgb(th.bg2, th.muted, 0.35);
    let dim2 = lerp_rgb(th.bg2, th.accent2, 0.50);
    let count = ((st.pw * st.ph) / 260).clamp(18, 95) as u32;
    for i in 0..count {
        let mut h = i.wrapping_mul(2654435761).wrapping_add(1013904223);
        h ^= h >> 13;
        let fx = (h & 0xFFFF) as f32 / 65535.0;
        let fy = ((h >> 16) & 0xFFFF) as f32 / 65535.0;
        let layer = (i % 3) as f32 + 1.0;
        let sx = (fx - t * speed * 0.015 * layer).rem_euclid(1.0);
        let sy = (fy + t * speed * 0.010 * layer).rem_euclid(1.0);
        let px = st.px0 + 1 + (sx * (st.pw - 2).max(1) as f32) as i32;
        let py = st.py0 + 1 + (sy * (st.ph - 2).max(1) as f32) as i32;
        let col = if i % 5 == 0 { dim2 } else { dim1 };
        canvas.set_px(px, py, col);
        if i % 9 == 0 && st.pw > 130 {
            canvas.set_px(px + 1, py, scale_rgb(col, 0.7));
        }
    }
}

/// Common calm jewel/metallic palette accents.
pub const COL_GOLD_HI: Rgb = rgb(252, 224, 134);
pub const COL_GOLD_MID: Rgb = rgb(228, 178, 72);
pub const COL_GOLD_LO: Rgb = rgb(162, 114, 38);
pub const COL_SILVER_HI: Rgb = rgb(232, 238, 246);
pub const COL_SILVER_MID: Rgb = rgb(164, 174, 192);
pub const COL_SILVER_LO: Rgb = rgb(98, 108, 126);
pub const COL_EMERALD_HI: Rgb = rgb(144, 242, 186);
pub const COL_EMERALD_MID: Rgb = rgb(72, 196, 132);
pub const COL_EMERALD_LO: Rgb = rgb(36, 128, 84);
pub const COL_RUBY_HI: Rgb = rgb(246, 126, 138);
pub const COL_RUBY_MID: Rgb = rgb(206, 66, 82);
pub const COL_RUBY_LO: Rgb = rgb(134, 34, 48);
pub const COL_CYAN_HI: Rgb = rgb(172, 242, 252);
pub const COL_CYAN_MID: Rgb = rgb(92, 198, 232);
#[allow(dead_code)]
pub const COL_CYAN_LO: Rgb = rgb(44, 122, 158);
