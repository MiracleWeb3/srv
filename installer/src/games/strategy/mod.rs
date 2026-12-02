//! Strategy & Roguelike games (6 native Rust pixel-art games for SRV Arcade V3).

mod ashen_colony;
mod autowar_cell;
mod bureau_ash;
mod cargo_rust;
mod chrono_diff;
mod depth;

pub use ashen_colony::create_ashen_colony;
pub use autowar_cell::create_autowar_cell;
pub use bureau_ash::create_bureau_ash;
pub use cargo_rust::create_cargo_rust;
pub use chrono_diff::create_chrono_diff;
pub use depth::create_depth;

/// Shared safe playable viewport metrics in terminal cells and half-block pixels.
/// Keeps row 0 (`draw_top_stats`), row 1 (`draw_turn_banner`), and the bottom action-button
/// dock + installer chrome cleanly separated across 80x24, 140x40, and 270x65 viewports.
#[derive(Clone, Copy)]
pub(crate) struct Stage {
    pub top_row: usize,
    pub bot_row: usize,
    pub cell_h: usize,
    pub px_x0: i32,
    pub px_y0: i32,
    pub px_w: i32,
    pub px_h: i32,
}

impl Stage {
    pub(crate) fn compute(canvas_w: usize, canvas_h: usize) -> Self {
        let top_row = 2usize.min(canvas_h.saturating_sub(1));
        let bottom_reserve = if canvas_h >= 22 { 4usize } else { 2usize };
        let bot_row = canvas_h.saturating_sub(bottom_reserve).max(top_row + 2);
        let cell_h = bot_row.saturating_sub(top_row);
        Self {
            top_row,
            bot_row,
            cell_h,
            px_x0: 0,
            px_y0: (top_row * 2) as i32,
            px_w: canvas_w as i32,
            px_h: (cell_h * 2) as i32,
        }
    }
}

/// Word-wraps UTF-8 Russian/Latin text cleanly into lines fitting `max_chars`.
pub(crate) fn wrap_text(text: &str, max_chars: usize) -> Vec<String> {
    let lim = max_chars.max(8);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in text.split_whitespace() {
        let wl = word.chars().count();
        if cur_len == 0 {
            cur.push_str(word);
            cur_len = wl;
        } else if cur_len + 1 + wl <= lim {
            cur.push(' ');
            cur.push_str(word);
            cur_len += 1 + wl;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur.push_str(word);
            cur_len = wl;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}
