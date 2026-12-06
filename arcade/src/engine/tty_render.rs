//! Z-buffered TrueColor 3D ASCII terminal projector for `srv-installer` and headless visual QA.

use crate::engine::canvas::EncodedCell;
use crate::engine::scene::{AsciiScene, HudAlign};
use crate::engine::{lerp_rgb, rgb, unpack};
use std::fmt::Write;

/// Conservative terminal column width (handles emoji/CJK so wide glyphs never shift right box borders).
#[inline]
fn char_term_width(ch: char) -> usize {
    let cp = ch as u32;
    if cp < 0x1100 {
        return 1;
    }
    if (0x231A..=0x231B).contains(&cp)
        || (0x23E9..=0x23F3).contains(&cp)
        || (0x23F8..=0x23FA).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp) && matches!(cp, 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFF01..=0xFF60).contains(&cp)
    {
        2
    } else {
        1
    }
}

fn str_term_width(s: &str) -> usize {
    s.chars().map(char_term_width).sum()
}

/// Projects a finalized `AsciiScene` onto a terminal grid of `cols × rows` `EncodedCell`s.
/// Caller should call `scene.finalize()` beforehand so `world_cells` are projected & depth-sorted.
pub fn project_scene_to_cells(
    scene: &AsciiScene,
    cols: usize,
    rows: usize,
    out: &mut Vec<EncodedCell>,
) {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let total = cols * rows;
    out.clear();
    out.resize(
        total,
        EncodedCell {
            ch: ' ',
            fg: scene.bg,
            bg: scene.bg,
            bold: false,
        },
    );

    let vw = scene.view_w.max(1.0);
    let vh = scene.view_h.max(1.0);
    let sx_to_col = cols as f32 / vw;
    let sy_to_row = rows as f32 / vh;

    // 1. Soft radial glow quads accumulated with a smooth per-cell ceiling so overlapping
    //    sparks/windows create warm atmospheric pools instead of harsh bright square blocks.
    let mut glow_acc = vec![[0.0f32; 3]; total];
    for g in &scene.glows {
        if g.alpha <= 0.005 || g.radius_px <= 1.0 {
            continue;
        }
        let cx = g.sx * sx_to_col;
        let cy = g.sy * sy_to_row;
        let rx = (g.radius_px * sx_to_col).max(0.8);
        let ry = (g.radius_px * sy_to_row).max(0.6);
        let c0 = ((cx - rx).floor() as isize).max(0) as usize;
        let c1 = ((cx + rx).ceil() as isize).min(cols as isize - 1) as usize;
        let r0 = ((cy - ry).floor() as isize).max(0) as usize;
        let r1 = ((cy + ry).ceil() as isize).min(rows as isize - 1) as usize;
        if c0 > c1 || r0 > r1 {
            continue;
        }
        let (gr, gg, gb) = unpack(g.color);
        let (grf, ggf, gbf) = (gr as f32, gg as f32, gb as f32);
        for r in r0..=r1 {
            let dy = (r as f32 + 0.5 - cy) / ry;
            let dy2 = dy * dy;
            if dy2 >= 1.0 {
                continue;
            }
            let row_off = r * cols;
            for c in c0..=c1 {
                let dx = (c as f32 + 0.5 - cx) / rx;
                let d2 = dx * dx + dy2;
                if d2 < 1.0 {
                    let fall = ((1.0 - d2) * (1.0 - d2) * g.alpha * 0.36).min(0.22);
                    let acc = &mut glow_acc[row_off + c];
                    acc[0] += grf * fall;
                    acc[1] += ggf * fall;
                    acc[2] += gbf * fall;
                }
            }
        }
    }
    let (br0, bg0, bb0) = unpack(scene.bg);
    const MAX_GLOW_DELTA: f32 = 46.0;
    for (cell, acc) in out.iter_mut().zip(glow_acc.iter()) {
        if acc[0] > 0.5 || acc[1] > 0.5 || acc[2] > 0.5 {
            let dr = (acc[0] / (1.0 + acc[0] / MAX_GLOW_DELTA)).round() as u32;
            let dg = (acc[1] / (1.0 + acc[1] / MAX_GLOW_DELTA)).round() as u32;
            let db = (acc[2] / (1.0 + acc[2] / MAX_GLOW_DELTA)).round() as u32;
            cell.bg = rgb(
                (br0 as u32 + dr).min(255) as u8,
                (bg0 as u32 + dg).min(255) as u8,
                (bb0 as u32 + db).min(255) as u8,
            );
        }
    }

    // 2. Z-buffered 3D ASCII glyph splatting (larger `depth` is closer to the camera).
    let mut z_buf = vec![f32::NEG_INFINITY; total];
    for gl in &scene.glyphs {
        if gl.ch == b' ' || gl.alpha == 0 {
            continue;
        }
        let col_i = (gl.sx * sx_to_col).floor() as isize;
        let row_i = (gl.sy * sy_to_row).floor() as isize;
        if col_i < 0 || row_i < 0 || col_i >= cols as isize || row_i >= rows as isize {
            continue;
        }
        let idx = row_i as usize * cols + col_i as usize;
        if gl.depth < z_buf[idx] {
            continue;
        }
        z_buf[idx] = gl.depth;
        let cell = &mut out[idx];
        let fg = if gl.alpha == 255 {
            gl.color
        } else {
            lerp_rgb(cell.bg, gl.color, gl.alpha as f32 / 255.0)
        };
        cell.ch = gl.ch as char;
        cell.fg = fg;
        cell.bold = gl.scale >= 16.0;
    }

    // 3. Interleaved screen-space HUD boxes & crisp Unicode text in exact submission order
    //    so later modal overlays cleanly occlude earlier cards, buttons, and labels.
    let render_box = |b: &crate::engine::scene::HudBox, out: &mut [EncodedCell]| {
        if b.w <= 0.0 || b.h <= 0.0 {
            return;
        }
        let c0 = (b.x * cols as f32).round().clamp(0.0, cols as f32) as usize;
        let r0 = (b.y * rows as f32).round().clamp(0.0, rows as f32) as usize;
        let c1 = (((b.x + b.w) * cols as f32).round().clamp(0.0, cols as f32) as usize)
            .max(c0.saturating_add(1))
            .min(cols);
        let r1 = (((b.y + b.h) * rows as f32).round().clamp(0.0, rows as f32) as usize)
            .max(r0.saturating_add(1))
            .min(rows);
        if c0 >= c1 || r0 >= r1 {
            return;
        }
        let actual_w = c1 - c0;
        let actual_h = r1 - r0;
        let a = b.alpha.clamp(0.0, 1.0);
        for r in r0..r1 {
            let row_off = r * cols;
            for c in c0..c1 {
                let cell = &mut out[row_off + c];
                let new_bg = if a >= 0.99 {
                    b.bg
                } else {
                    lerp_rgb(cell.bg, b.bg, a)
                };
                cell.ch = ' ';
                cell.bg = new_bg;
                cell.fg = new_bg;
                cell.bold = false;
            }
        }
        if let Some(border_col) = b.border {
            if actual_w >= 2 && actual_h >= 3 {
                let last_c = c1 - 1;
                let last_r = r1 - 1;
                out[r0 * cols + c0].ch = '╭';
                out[r0 * cols + c0].fg = border_col;
                out[r0 * cols + last_c].ch = '╮';
                out[r0 * cols + last_c].fg = border_col;
                out[last_r * cols + c0].ch = '╰';
                out[last_r * cols + c0].fg = border_col;
                out[last_r * cols + last_c].ch = '╯';
                out[last_r * cols + last_c].fg = border_col;
                for c in (c0 + 1)..last_c {
                    out[r0 * cols + c].ch = '─';
                    out[r0 * cols + c].fg = border_col;
                    out[last_r * cols + c].ch = '─';
                    out[last_r * cols + c].fg = border_col;
                }
                for r in (r0 + 1)..last_r {
                    out[r * cols + c0].ch = '│';
                    out[r * cols + c0].fg = border_col;
                    out[r * cols + last_c].ch = '│';
                    out[r * cols + last_c].fg = border_col;
                }
            } else if actual_w >= 2 {
                // Thin 1-2 row pills/buttons: draw subtle side accents so centered text never collides with ─ borders.
                let last_c = c1 - 1;
                for r in r0..r1 {
                    out[r * cols + c0].ch = '▎';
                    out[r * cols + c0].fg = border_col;
                    out[r * cols + last_c].ch = '▕';
                    out[r * cols + last_c].fg = border_col;
                }
            }
        }
    };

    let render_text = |t: &crate::engine::scene::HudText, out: &mut [EncodedCell]| {
        if t.text.is_empty() {
            return;
        }
        let anchor_row = (t.y * rows as f32).floor() as isize;
        let lines: Vec<&str> = t.text.split('\n').collect();
        let start_row = anchor_row - (lines.len() as isize - 1) / 2;
        for (li, line_str) in lines.iter().enumerate() {
            let row_i = start_row + li as isize;
            if row_i < 0 || row_i >= rows as isize || line_str.is_empty() {
                continue;
            }
            let r = row_i as usize;
            let len = str_term_width(line_str) as isize;
            let anchor_col = (t.x * cols as f32).round() as isize;
            let start_col = match t.align {
                HudAlign::Left => anchor_col,
                HudAlign::Center => anchor_col - len / 2,
                HudAlign::Right => anchor_col - len,
            };
            let row_off = r * cols;
            let mut cur_c = start_col;
            for ch in line_str.chars() {
                let w = char_term_width(ch) as isize;
                if cur_c >= 0 && cur_c < cols as isize {
                    let cell = &mut out[row_off + cur_c as usize];
                    cell.ch = ch;
                    cell.fg = t.color;
                    cell.bold = t.bold;
                    if w == 2 && cur_c + 1 < cols as isize {
                        // Sentinel '\0' tells ANSI encoders not to emit an extra space after width-2 glyphs.
                        let next = &mut out[row_off + (cur_c + 1) as usize];
                        next.ch = '\0';
                    }
                }
                cur_c += w;
            }
        }
    };

    if !scene.hud_order.is_empty() {
        for &(is_text, idx) in &scene.hud_order {
            if is_text {
                if let Some(t) = scene.hud_texts.get(idx) {
                    render_text(t, out.as_mut_slice());
                }
            } else if let Some(b) = scene.hud_boxes.get(idx) {
                render_box(b, out.as_mut_slice());
            }
        }
    } else {
        for b in &scene.hud_boxes {
            render_box(b, out.as_mut_slice());
        }
        for t in &scene.hud_texts {
            render_text(t, out.as_mut_slice());
        }
    }
}

/// Renders a finalized `AsciiScene` into a newline-separated TrueColor ANSI string
/// for `--screenshot` previews and headless visual inspection.
pub fn render_scene_to_ansi(scene: &AsciiScene, cols: usize, rows: usize) -> String {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let mut cells = Vec::with_capacity(cols * rows);
    project_scene_to_cells(scene, cols, rows, &mut cells);

    let mut out = String::with_capacity(cols * rows * 18);
    for r in 0..rows {
        let mut cur_fg = u32::MAX;
        let mut cur_bg = u32::MAX;
        let mut cur_bold = false;
        let row_off = r * cols;
        for c in 0..cols {
            let cell = cells[row_off + c];
            if cell.ch == '\0' {
                continue;
            }
            if cur_bold && !cell.bold {
                out.push_str("\x1b[22m");
                cur_bold = false;
            }
            let need_bold = !cur_bold && cell.bold && cell.ch != ' ';
            let need_fg = cell.ch != ' ' && (cell.fg != cur_fg || need_bold);
            let need_bg = cell.bg != cur_bg;
            if need_bold || need_fg || need_bg {
                out.push_str("\x1b[");
                let mut first = true;
                if need_bold {
                    out.push('1');
                    cur_bold = true;
                    first = false;
                }
                if need_fg {
                    if !first {
                        out.push(';');
                    }
                    let (fr, fg, fb) = unpack(cell.fg);
                    let _ = write!(out, "38;2;{};{};{}", fr, fg, fb);
                    cur_fg = cell.fg;
                    first = false;
                }
                if need_bg {
                    if !first {
                        out.push(';');
                    }
                    let (br, bg, bb) = unpack(cell.bg);
                    let _ = write!(out, "48;2;{};{};{}", br, bg, bb);
                    cur_bg = cell.bg;
                }
                out.push('m');
            }
            out.push(cell.ch);
        }
        out.push_str("\x1b[0m");
        if r + 1 < rows {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::lobby::RoninDiorama;
    use crate::engine::THEMES;

    #[test]
    fn ronin_diorama_projects_to_nonempty_tty_cells_and_ansi() {
        let mut dio = RoninDiorama::new();
        dio.step(0.25);
        let mut scene = AsciiScene::new();
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        dio.render(&mut scene, THEMES[0]);
        scene.finalize();

        let mut cells = Vec::new();
        project_scene_to_cells(&scene, 120, 36, &mut cells);
        assert_eq!(cells.len(), 120 * 36);
        let visible = cells.iter().filter(|c| c.ch != ' ').count();
        assert!(visible > 200, "expected rich Ronin ASCII cells, got {}", visible);

        let ansi = render_scene_to_ansi(&scene, 80, 24);
        assert!(ansi.contains("\x1b["));
        assert_eq!(ansi.lines().count(), 24);
    }

    #[test]
    fn later_hud_modal_occludes_earlier_hud_text() {
        use crate::engine::rgb;
        use crate::engine::scene::{HudBox, HudText};
        let mut scene = AsciiScene::new();
        scene.begin_frame(800.0, 600.0, rgb(9, 9, 13));
        scene.hud_text(HudText {
            x: 0.5,
            y: 0.5,
            text: "UNDERNEATH".into(),
            color: rgb(255, 255, 255),
            size: 14.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_box(HudBox {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
            bg: rgb(20, 22, 32),
            border: Some(rgb(252, 184, 86)),
            alpha: 1.0,
            radius: 6.0,
        });
        let mut cells = Vec::new();
        project_scene_to_cells(&scene, 80, 24, &mut cells);
        let center = cells[12 * 80 + 40];
        assert_eq!(center.ch, ' ', "modal box must occlude earlier text");
    }

    #[test]
    fn all_37_games_emit_only_single_width_tty_hud_glyphs() {
        use crate::engine::{theme_index_by_key, THEMES};
        use crate::{create_game, Key, Lang, Sfx, GAMES};

        assert_eq!(GAMES.len(), 37);
        let cols = 180usize;
        let rows = 50usize;
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut cells = Vec::with_capacity(cols * rows);

        let strip_sgr = |line: &str| -> String {
            let mut out = String::with_capacity(line.len());
            let mut it = line.chars().peekable();
            while let Some(ch) = it.next() {
                if ch == '\x1b' && it.peek() == Some(&'[') {
                    it.next();
                    for c in it.by_ref() {
                        if c == 'm' {
                            break;
                        }
                    }
                } else {
                    out.push(ch);
                }
            }
            out
        };

        for meta in GAMES {
            let th = THEMES[theme_index_by_key(meta.default_theme)];
            for lang in [Lang::Ru, Lang::En] {
                let mut g = create_game(meta.slug, cols, rows);
                g.set_theme(th);
                g.set_lang(lang);

                let phases: [(&str, Option<Key>, usize); 3] = [
                    ("start", None, 4),
                    ("playing", Some(Key::Space), 12),
                    ("help", Some(Key::Help), 2),
                ];
                for (phase_name, trigger, steps) in phases {
                    if let Some(k) = trigger {
                        g.on_key(k, &mut sfx);
                    }
                    for _ in 0..steps {
                        g.step(1.0 / 60.0, &mut sfx);
                    }
                    scene.begin_frame(cols as f32 * 9.0, rows as f32 * 18.0, th.bg);
                    scene.tty_grid = Some((cols, rows));
                    g.render_scene(&mut scene);
                    scene.finalize();

                    for hud in &scene.hud_texts {
                        for ch in hud.text.chars() {
                            if ch == '\n' {
                                continue;
                            }
                            let cp = ch as u32;
                            assert!(
                                char_term_width(ch) == 1
                                    && !(0xFE00..=0xFE0F).contains(&cp)
                                    && cp != 0x200D,
                                "Game `{}` ({:?}, {}) emitted wide/emoji glyph '{}' (U+{:04X}) in HudText: {:?}",
                                meta.slug,
                                lang,
                                phase_name,
                                ch,
                                cp,
                                hud.text
                            );
                        }
                    }

                    for (test_cols, test_rows) in [(cols, rows), (80usize, 24usize)] {
                        project_scene_to_cells(&scene, test_cols, test_rows, &mut cells);
                        assert!(
                            !cells.iter().any(|c| c.ch == '\0'),
                            "Game `{}` ({:?}, {}, {}x{}) produced wide-char sentinel cell in TTY grid",
                            meta.slug,
                            lang,
                            phase_name,
                            test_cols,
                            test_rows
                        );

                        let ansi = render_scene_to_ansi(&scene, test_cols, test_rows);
                        let lines: Vec<&str> = ansi.lines().collect();
                        assert_eq!(lines.len(), test_rows);
                        for (r, line) in lines.iter().enumerate() {
                            let visible_len = strip_sgr(line).chars().count();
                            assert_eq!(
                                visible_len, test_cols,
                                "Game `{}` ({:?}, {}, {}x{}) row {} shifted ({} != {})",
                                meta.slug, lang, phase_name, test_cols, test_rows, r, visible_len, test_cols
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hud_box_and_text_stay_aligned_across_terminal_heights() {
        use crate::engine::builders::CardHud;
        use crate::input::HitAction;
        use crate::Key;

        let th = THEMES[0];
        let mut scene = AsciiScene::new();
        let mut cells = Vec::new();
        for rows in 20usize..=60 {
            let cols = 80usize;
            scene.begin_frame(cols as f32 * 9.0, rows as f32 * 18.0, th.bg);
            scene.tty_grid = Some((cols, rows));
            CardHud::top_bar(&mut scene, th, "TITLE", "CENTER", "RIGHT");
            scene.hud_button(0.05, 0.917, 0.30, 0.056, "ACTION", HitAction::Key(Key::Space), th.accent, false);
            project_scene_to_cells(&scene, cols, rows, &mut cells);

            // Top bar title glyph must sit inside the panel background, never floating over world bg.
            let title_row = (0.046 * rows as f32).floor() as usize;
            let title_col = (0.032 * cols as f32).round() as usize;
            let title_cell = cells[title_row * cols + title_col];
            assert_eq!(title_cell.ch, 'T', "top bar text missing at rows={}", rows);
            assert_ne!(
                title_cell.bg, th.bg,
                "top bar text landed outside top_bar box at rows={}",
                rows
            );

            // Button label must also land inside its button background without colliding with borders.
            let btn_row = ((0.917 + 0.056 * 0.5) * rows as f32).floor() as usize;
            let btn_col = ((0.05 + 0.15) * cols as f32).round() as usize;
            let btn_cell = cells[btn_row * cols + btn_col];
            assert_ne!(
                btn_cell.bg, th.bg,
                "button text landed outside button box at rows={}",
                rows
            );
        }
    }
}
