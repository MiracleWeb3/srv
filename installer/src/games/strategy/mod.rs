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

/// Shared safe playable viewport metrics in terminal cells and native `2×2` Quadrant HD pixels.
/// Keeps row 0 (`draw_top_stats`), row 1 (`draw_turn_banner`), and the bottom action-button
/// dock + installer chrome cleanly separated across 80x24, 140x40, and 270x65 viewports.
#[derive(Clone, Copy)]
pub(crate) struct Stage {
    pub top_row: usize,
    pub bot_row: usize,
    pub cell_h: usize,
    pub hd_x0: i32,
    pub hd_y0: i32,
    pub hd_w: i32,
    pub hd_h: i32,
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
            hd_x0: 0,
            hd_y0: (top_row * 2) as i32,
            hd_w: (canvas_w * 2) as i32,
            hd_h: (cell_h * 2) as i32,
        }
    }
}

/// Crisp 32-bit HD beveled gradient bar (`2×2` Quadrant HD coordinates) with top specular sheen.
pub(crate) fn draw_bar_hd(
    canvas: &mut crate::engine::canvas::PixelCanvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    frac: f32,
    col_l: crate::engine::Rgb,
    col_r: crate::engine::Rgb,
    track: crate::engine::Rgb,
    border: Option<crate::engine::Rgb>,
) {
    if w <= 2 || h <= 0 {
        return;
    }
    canvas.fill_rect_hd(x, y, w, h, track);
    let inner_x = if border.is_some() && w >= 4 { x + 1 } else { x };
    let inner_w = if border.is_some() && w >= 4 { w - 2 } else { w };
    let inner_y = if border.is_some() && h >= 3 { y + 1 } else { y };
    let inner_h = if border.is_some() && h >= 3 { h - 2 } else { h };
    let fw = ((inner_w as f32) * frac.clamp(0.0, 1.0)).round() as i32;
    if fw > 0 {
        canvas.fill_rect_grad_h_hd(inner_x, inner_y, fw, inner_h, col_l, col_r);
        if inner_h >= 2 {
            let hi = crate::engine::lerp_rgb(col_r, crate::engine::rgb(252, 250, 240), 0.35);
            canvas.fill_rect_alpha_hd(inner_x, inner_y, fw, 1, hi, 0.55);
        }
    }
    if let Some(bdr) = border {
        canvas.stroke_rect_hd(x, y, w, h, bdr);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::canvas::PixelCanvas;
    use crate::engine::Game;
    use crate::term::Key;
    use std::time::Instant;

    #[test]
    fn all_strategy_games_smoke_and_perf() {
        let creators: [(&str, fn(usize, usize) -> Box<dyn Game>); 6] = [
            ("ashen_colony", create_ashen_colony),
            ("autowar_cell", create_autowar_cell),
            ("bureau_ash", create_bureau_ash),
            ("cargo_rust", create_cargo_rust),
            ("chrono_diff", create_chrono_diff),
            ("depth", create_depth),
        ];
        let mut sfx = Sfx::new(true);
        let keys = [
            Key::Space, Key::Right, Key::Up, Key::Alt, Key::Action,
            Key::Left, Key::Down, Key::Digit(2), Key::Space, Key::Help, Key::Esc,
        ];
        for (name, mk) in creators {
            let mut g = mk(80, 24);
            for &(w, h) in &[(52usize, 16usize), (80, 24), (140, 40), (270, 65)] {
                g.resize(w, h);
                let mut canvas = PixelCanvas::new(w, h);
                g.render(&mut canvas);
                for &k in &keys {
                    g.on_key(k, &mut sfx);
                    g.step(0.05, &mut sfx);
                    g.render(&mut canvas);
                }
            }
            // Benchmark 10 frames at 270×65
            let mut canvas = PixelCanvas::new(270, 65);
            g.resize(270, 65);
            let t0 = Instant::now();
            for _ in 0..10 {
                g.step(1.0 / 30.0, &mut sfx);
                g.render(&mut canvas);
            }
            let avg_ms = t0.elapsed().as_secs_f64() * 100.0;
            eprintln!("[strategy-perf] {}: {:.2} ms/frame @ 270x65", name, avg_ms);
        }
    }
}
