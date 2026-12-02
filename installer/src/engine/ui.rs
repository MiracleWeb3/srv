//! ClarityKit — Eye-friendly Russian UI widgets enforced across all 37 SRV Arcade V3 games:
//! Big context-aware Russian Action Buttons, calm Start Card with "▼ ТЫ ЗДЕСЬ",
//! explicit Cause-of-Death / Result overlay, clean Top Stat Bar, Hearts & Progress Gauges.

use crate::engine::canvas::PixelCanvas;
use crate::engine::font::{draw_big_centered, measure_big};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};

pub struct ActionBtn<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub accent: Rgb,
    pub primary: bool,
    pub enabled: bool,
}

impl<'a> ActionBtn<'a> {
    pub fn primary(key: &'a str, label: &'a str, accent: Rgb) -> Self {
        Self { key, label, accent, primary: true, enabled: true }
    }
    pub fn normal(key: &'a str, label: &'a str, accent: Rgb) -> Self {
        Self { key, label, accent, primary: false, enabled: true }
    }
    pub fn disabled(key: &'a str, label: &'a str, muted: Rgb) -> Self {
        Self { key, label, accent: muted, primary: false, enabled: false }
    }
}

/// Draws clean, big, self-explanatory Russian on-screen buttons directly above the bottom edge.
/// Height consumed: 3 rows on `h >= 22`, or 1 compact row on tiny terminals.
pub fn draw_action_buttons(canvas: &mut PixelCanvas, th: &Theme, buttons: &[ActionBtn<'_>]) -> usize {
    if buttons.is_empty() || canvas.h < 6 {
        return 0;
    }
    let tall = canvas.h >= 22;
    let visible: Vec<&ActionBtn> = buttons.iter().filter(|b| b.enabled).collect();
    if visible.is_empty() {
        return 0;
    }

    if !tall {
        let r = canvas.h - 1;
        canvas.fill_cell_rect(0, r, canvas.w, 1, th.panel);
        let mut total_w = 0usize;
        for b in &visible {
            total_w += b.key.chars().count() + b.label.chars().count() + 6;
        }
        let mut cx = canvas.w.saturating_sub(total_w) / 2;
        for b in &visible {
            let w1 = canvas.put_pill(cx, r, b.key, th.bg, b.accent, true);
            cx += w1 + 1;
            canvas.put_text(cx, r, b.label, th.text, Some(th.panel), b.primary);
            cx += b.label.chars().count() + 3;
        }
        return 1;
    }

    let box_h = 3usize;
    let r0 = canvas.h.saturating_sub(box_h + 2);
    // Soft uncluttered dock bar behind buttons (leaves row h-1 free for bottom chrome!)
    canvas.fill_cell_rect(0, r0, canvas.w, box_h + 1, lerp_rgb(th.bg, th.bg2, 0.7));
    for c in 0..canvas.w {
        canvas.put_char(c, r0, '─', scale_rgb(th.border, 0.55), Some(lerp_rgb(th.bg, th.bg2, 0.7)), false);
    }

    let gap = 2usize;
    let widths: Vec<usize> = visible
        .iter()
        .map(|b| {
            let inner = b.key.chars().count() + b.label.chars().count() + 5;
            inner.clamp(14, 32)
        })
        .collect();
    let total_w: usize = widths.iter().sum::<usize>() + gap * visible.len().saturating_sub(1);
    let mut cx = canvas.w.saturating_sub(total_w) / 2;
    let btn_r = r0 + 1;

    for (b, &bw) in visible.iter().zip(widths.iter()) {
        if cx + bw > canvas.w.saturating_sub(1) {
            break;
        }
        let card_bg = if b.primary {
            lerp_rgb(th.panel, b.accent, 0.16)
        } else {
            th.panel
        };
        let bdr = if b.primary { b.accent } else { th.border };
        canvas.draw_panel(cx, btn_r, bw, 3, card_bg, bdr, None, false);

        let key_len = b.key.chars().count() + 2;
        let lbl_len = b.label.chars().count();
        let content_len = key_len + 1 + lbl_len;
        let start = cx + bw.saturating_sub(content_len) / 2;
        let used = canvas.put_pill(start, btn_r + 1, b.key, th.bg, b.accent, true);
        canvas.put_text_clipped(
            start + used + 1,
            btn_r + 1,
            (cx + bw - 1).saturating_sub(start + used + 1),
            b.label,
            if b.primary { th.text } else { lerp_rgb(th.text, th.muted, 0.15) },
            Some(card_bg),
            b.primary,
        );
        cx += bw + gap;
    }
    box_h + 1
}

/// Clean minimal single-row Top Stat Bar (3–4 high-clarity Russian metrics, zero visual noise).
pub fn draw_top_stats(
    canvas: &mut PixelCanvas,
    th: &Theme,
    left_title: &str,
    stats: &[(&str, String, Rgb)],
    hearts: Option<(i32, i32)>,
) {
    canvas.fill_cell_rect(0, 0, canvas.w, 1, th.panel);
    canvas.put_text(2, 0, left_title, th.accent, Some(th.panel), true);

    // Draw hearts neatly right after title if present
    let mut hx = 2 + left_title.chars().count() + 3;
    if let Some((hp, max_hp)) = hearts {
        for i in 0..max_hp {
            let (ch, col) = if i < hp { ('♥', th.bad) } else { ('♡', th.border) };
            if hx + 2 < canvas.w {
                canvas.put_char(hx, 0, ch, col, Some(th.panel), true);
                hx += 2;
            }
        }
    }

    // Right-aligned clean metric pills
    let mut total_r = 2usize;
    for (k, v, _) in stats {
        total_r += k.chars().count() + v.chars().count() + 5;
    }
    let mut rx = canvas.w.saturating_sub(total_r).max(hx + 2);
    for (k, v, col) in stats {
        if rx + k.chars().count() + v.chars().count() + 2 >= canvas.w {
            break;
        }
        canvas.put_text(rx, 0, k, th.muted, Some(th.panel), false);
        rx += k.chars().count() + 1;
        canvas.put_text(rx, 0, v, *col, Some(th.panel), true);
        rx += v.chars().count() + 4;
    }
}

/// Single clean centered Russian status/turn banner.
pub fn draw_turn_banner(canvas: &mut PixelCanvas, th: &Theme, row: usize, text: &str, accent: Rgb) {
    if row >= canvas.h {
        return;
    }
    let len = text.chars().count() + 4;
    let bx = canvas.w.saturating_sub(len) / 2;
    let bg = lerp_rgb(th.panel, accent, 0.16);
    canvas.put_pill(bx, row, &format!(" {} ", text), accent, bg, true);
}

/// Smooth pixel-art gradient progress / charge / HP bar.
pub fn draw_bar_px(
    canvas: &mut PixelCanvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    frac: f32,
    fill_left: Rgb,
    fill_right: Rgb,
    track: Rgb,
) {
    if w <= 2 || h <= 0 {
        return;
    }
    canvas.fill_rect_px(x, y, w, h, track);
    let fw = ((w as f32) * frac.clamp(0.0, 1.0)).round() as i32;
    for dx in 0..fw {
        let t = dx as f32 / (w - 1).max(1) as f32;
        let col = lerp_rgb(fill_left, fill_right, t);
        canvas.fill_rect_px(x + dx, y, 1, h, col);
    }
}

/// Floating "▼ ТЫ ЗДЕСЬ" callout marker above the player / active zone on the Start screen.
pub fn draw_here_marker(canvas: &mut PixelCanvas, th: &Theme, cx_cell: usize, row: usize, label: &str, pulse: f32) {
    let bob = if pulse > 0.5 { 0 } else { 1 };
    let r = row.saturating_sub(bob);
    if r + 1 >= canvas.h {
        return;
    }
    let lbl = format!(" {} ", label);
    let len = lbl.chars().count() + 2;
    let x0 = cx_cell.saturating_sub(len / 2).min(canvas.w.saturating_sub(len));
    canvas.put_pill(x0, r, &lbl, th.bg, th.accent, true);
    canvas.put_char(cx_cell.min(canvas.w - 1), r + 1, '▼', th.accent, None, true);
}

/// Calm, clean Russian Start Card displayed over the live animated game preview before gameplay starts.
pub fn draw_start_card(
    canvas: &mut PixelCanvas,
    th: &Theme,
    title: &str,
    goal_ru: &str,
    legend: &[(&str, Rgb, &str)],
    keys: &[(&str, &str)],
    t: f32,
) {
    let big_w = measure_big(title, 1) as usize;
    let desired_w = (big_w + 8).max(66);
    let mw = desired_w.min(canvas.w.saturating_sub(6)).clamp(44, 92);
    let mh = (9 + legend.len() + keys.len().min(4)).min(canvas.h.saturating_sub(4));
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);

    let card_bg = lerp_rgb(th.bg, th.panel, 0.92);
    canvas.draw_panel(x0, y0, mw, mh, card_bg, th.accent, None, false);

    // Big sculpted title or crisp header (guaranteed never to clip against border!)
    let mut r = y0 + 1;
    if mh >= 15 && big_w + 6 <= mw {
        draw_big_centered(
            canvas,
            (x0 + mw / 2) as i32,
            (r * 2) as i32,
            title,
            1,
            1,
            th.gold,
            th.accent,
            true,
        );
        r += 4;
    } else {
        canvas.put_text_centered(x0 + 2, mw - 4, r, title, th.gold, Some(card_bg), true);
        r += 2;
    }

    canvas.put_text_centered(x0 + 2, mw - 4, r, goal_ru, th.text, Some(card_bg), false);
    r += 2;

    for (icon, col, desc) in legend {
        if r + 3 >= y0 + mh {
            break;
        }
        canvas.put_pill(x0 + 4, r, icon, th.bg, *col, true);
        let desc_x = x0 + 4 + icon.chars().count() + 4;
        canvas.put_text_clipped(desc_x, r, (x0 + mw - 2).saturating_sub(desc_x), desc, th.text, Some(card_bg), false);
        r += 1;
    }

    if r + 3 < y0 + mh {
        r += 1;
    }
    for (k, desc) in keys.iter().take(4) {
        if r + 2 >= y0 + mh {
            break;
        }
        let used = canvas.put_pill(x0 + 4, r, k, th.bg, th.accent2, true);
        let dx = x0 + 4 + used + 2;
        canvas.put_text_clipped(dx, r, (x0 + mw - 2).saturating_sub(dx), desc, th.muted, Some(card_bg), false);
        r += 1;
    }

    let cta_r = (y0 + mh - 2).min(canvas.h - 2);
    let pulse = 0.5 + 0.5 * (t * 4.0).sin();
    let cta_bg = lerp_rgb(th.good, th.gold, pulse * 0.28);
    let cta = "  ▶  НАЖМИ [SPACE / ENTER] ЧТОБЫ НАЧАТЬ  ";
    let cx = x0 + mw.saturating_sub(cta.chars().count() + 2) / 2;
    canvas.put_pill(cx, cta_r, cta, th.bg, cta_bg, true);
}

/// Explicit Cause-of-Death / Round-Over Card with optional spotlight ring around the event.
pub fn draw_gameover_card(
    canvas: &mut PixelCanvas,
    th: &Theme,
    heading: &str,
    cause_ru: &str,
    tip_ru: &str,
    score_line: &str,
    won: bool,
    spotlight_px: Option<(i32, i32)>,
    t: f32,
) {
    let accent = if won { th.good } else { th.bad };
    if let Some((sx, sy)) = spotlight_px {
        let rad = 9 + ((t * 6.0).sin() * 2.0) as i32;
        canvas.stroke_circle_px(sx, sy, rad, accent);
        canvas.stroke_circle_px(sx, sy, rad + 1, th.gold);
    }

    let mw = canvas.w.saturating_sub(8).clamp(48, 74);
    let mh = 12usize.min(canvas.h.saturating_sub(4));
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);
    let bg = lerp_rgb(th.bg, th.panel, 0.94);

    canvas.draw_panel(x0, y0, mw, mh, bg, accent, None, true);
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 2, heading, accent, Some(bg), true);
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 4, cause_ru, th.text, Some(bg), true);
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 6, tip_ru, th.gold, Some(bg), false);
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 8, score_line, th.accent2, Some(bg), true);

    let cta_r = (y0 + mh - 2).min(canvas.h - 2);
    let cta = " [Space / Enter] Ещё раз   ·   [Tab] Другая игра ";
    let cx = x0 + mw.saturating_sub(cta.chars().count() + 2) / 2;
    canvas.put_pill(cx, cta_r, cta, th.bg, if won { th.good } else { th.accent }, true);
}

/// Clean Russian Help Modal (`[?]` / `[F1]`).
pub fn draw_help_card(canvas: &mut PixelCanvas, th: &Theme, title: &str, lines: &[&str]) {
    let mw = canvas.w.saturating_sub(8).clamp(48, 76);
    let mh = (lines.len() + 6).min(canvas.h.saturating_sub(4));
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);
    let bg = lerp_rgb(th.bg, th.panel, 0.96);

    canvas.draw_panel(x0, y0, mw, mh, bg, th.accent, Some((title, th.gold)), false);
    for (i, line) in lines.iter().enumerate() {
        let r = y0 + 2 + i;
        if r + 2 >= y0 + mh {
            break;
        }
        canvas.put_text_clipped(x0 + 3, r, mw - 6, line, th.text, Some(bg), false);
    }
    canvas.put_text_centered(
        x0 + 2,
        mw - 4,
        y0 + mh - 2,
        "Нажми [?], [Space] или [Esc] чтобы закрыть",
        th.muted,
        Some(bg),
        false,
    );
}

/// Crisp pulsing spotlight / `[!]` telegraph icon before an enemy strikes.
pub fn draw_telegraph(canvas: &mut PixelCanvas, th: &Theme, cell_x: usize, cell_y: usize, progress: f32) {
    let col = if progress > 0.65 { th.bad } else { th.warn };
    canvas.put_pill(cell_x.saturating_sub(1), cell_y, "!", th.bg, col, true);
}

/// Draws a soft dark vignette frame around a table / arena at full 2×2 HD resolution.
#[allow(dead_code)]
pub fn draw_calm_table_bg(canvas: &mut PixelCanvas, felt_center: Rgb, felt_edge: Rgb) {
    let cx = canvas.hdw as f32 * 0.5;
    let cy = canvas.hdh as f32 * 0.5;
    let max_d = ((cx * 0.5) * (cx * 0.5) + cy * cy).sqrt().max(1.0);
    for y in 0..canvas.hdh {
        let dy = y as f32 - cy;
        let off = y * canvas.hdw;
        for x in 0..canvas.hdw {
            let dx = (x as f32 - cx) * 0.36;
            let d = ((dx * dx + dy * dy).sqrt() / max_d).clamp(0.0, 1.0);
            canvas.hd_pixels[off + x] = lerp_rgb(felt_center, felt_edge, d * d);
        }
    }
}

/// Convenience helper for clear thousands formatting (`1 250`).
pub fn fmt_num(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    if neg {
        out.push('-');
    }
    let len = s.len();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

#[allow(dead_code)]
pub fn neutral_white() -> Rgb {
    rgb(246, 244, 236)
}
