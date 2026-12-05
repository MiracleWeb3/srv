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

/// Handles `Key::ZoomIn` / `Key::ZoomOut` uniformly across all 6 strategy games (`0.65..=1.8`).
pub(crate) fn handle_zoom_key(target_zoom: &mut f32, key: crate::input::Key) -> bool {
    match key {
        crate::input::Key::ZoomIn => {
            *target_zoom = (*target_zoom * 1.12).clamp(0.65, 1.8);
            true
        }
        crate::input::Key::ZoomOut => {
            *target_zoom = (*target_zoom / 1.12).clamp(0.65, 1.8);
            true
        }
        _ => false,
    }
}

/// Smoothly interpolates live camera zoom toward `target_zoom` within `0.65..=1.8`.
pub(crate) fn step_zoom(zoom: &mut f32, target_zoom: f32, dt: f32) {
    let k = (dt * 9.0).clamp(0.0, 1.0);
    *zoom += (target_zoom.clamp(0.65, 1.8) - *zoom) * k;
    *zoom = zoom.clamp(0.65, 1.8);
}

/// Compact screen-space HUD gauge bar in normalized `0.0..=1.0` coordinates.
pub(crate) fn draw_hud_bar(
    scene: &mut crate::engine::scene::AsciiScene,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frac: f32,
    fill_col: crate::engine::Rgb,
    track_col: crate::engine::Rgb,
) {
    scene.hud_box(crate::engine::scene::HudBox {
        x,
        y,
        w,
        h,
        bg: track_col,
        border: None,
        alpha: 0.90,
        radius: 3.0,
    });
    let fw = w * frac.clamp(0.0, 1.0);
    if fw > 0.002 {
        scene.hud_box(crate::engine::scene::HudBox {
            x,
            y,
            w: fw,
            h,
            bg: fill_col,
            border: None,
            alpha: 0.96,
            radius: 3.0,
        });
    }
}

/// Emits a single projected printable ASCII glyph at a 3D world coordinate.
pub(crate) fn emit_3d_glyph(
    scene: &mut crate::engine::scene::AsciiScene,
    world_pos: crate::engine::lighting::Vec3,
    ch: u8,
    color: crate::engine::Rgb,
    scale_mul: f32,
    alpha: u8,
    depth_bias: f32,
) {
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    let (sx, sy, depth) = scene.camera.project(world_pos, scene.view_w, scene.view_h);
    let px = (unit * 0.44 * scale_mul).clamp(5.0, 38.0);
    if sx < -px || sx > scene.view_w + px || sy < -px || sy > scene.view_h + px {
        return;
    }
    scene.emit_glyph(crate::engine::scene::GlyphInstance {
        sx,
        sy,
        depth: depth + depth_bias,
        scale: px,
        rotation: 0.0,
        ch,
        color,
        alpha,
    });
}

/// Emits a glowing 3D ASCII line / beam / cable between world points `a` and `b`.
pub(crate) fn emit_3d_line(
    scene: &mut crate::engine::scene::AsciiScene,
    a: crate::engine::lighting::Vec3,
    b: crate::engine::lighting::Vec3,
    steps: usize,
    ch: u8,
    color: crate::engine::Rgb,
    scale_mul: f32,
    alpha: u8,
) {
    let n = steps.max(2);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let p = crate::engine::lighting::Vec3::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.z + (b.z - a.z) * t,
        );
        emit_3d_glyph(scene, p, ch, color, scale_mul, alpha, 0.08);
    }
}

/// Emits a horizontal 3D ASCII ring (sonar sweep, shockwave, orbit, spotlight halo).
pub(crate) fn emit_3d_ring(
    scene: &mut crate::engine::scene::AsciiScene,
    center: crate::engine::lighting::Vec3,
    rx: f32,
    rz: f32,
    steps: usize,
    ch: u8,
    color: crate::engine::Rgb,
    scale_mul: f32,
    alpha: u8,
) {
    let n = steps.max(8);
    for i in 0..n {
        let a = (i as f32 / n as f32) * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        let p = crate::engine::lighting::Vec3::new(center.x + c * rx, center.y, center.z + s * rz);
        emit_3d_glyph(scene, p, ch, color, scale_mul, alpha, 0.06);
    }
}

/// Crisp bilingual modal card overlay (Start / Victory / GameOver / Help) with clickable CTA button.
pub(crate) fn draw_modal_card(
    scene: &mut crate::engine::scene::AsciiScene,
    th: crate::engine::Theme,
    title: &str,
    subtitle: &str,
    lines: &[String],
    accent: crate::engine::Rgb,
    cta_label: &str,
    cta_action: crate::input::HitAction,
) {
    let mw = 0.58f32;
    let mh = (0.28 + (lines.len().min(6) as f32) * 0.044).clamp(0.32, 0.62);
    let mx = (1.0 - mw) * 0.5;
    let my = (1.0 - mh) * 0.46;
    scene.hud_box(crate::engine::scene::HudBox {
        x: mx,
        y: my,
        w: mw,
        h: mh,
        bg: th.panel,
        border: Some(accent),
        alpha: 0.94,
        radius: 8.0,
    });
    scene.hud_text(crate::engine::scene::HudText {
        x: 0.5,
        y: my + 0.042,
        text: title.to_string(),
        color: accent,
        size: 17.0,
        bold: true,
        align: crate::engine::scene::HudAlign::Center,
    });
    scene.hud_text(crate::engine::scene::HudText {
        x: 0.5,
        y: my + 0.088,
        text: subtitle.to_string(),
        color: th.text,
        size: 13.0,
        bold: false,
        align: crate::engine::scene::HudAlign::Center,
    });
    for (i, line) in lines.iter().take(6).enumerate() {
        scene.hud_text(crate::engine::scene::HudText {
            x: mx + 0.035,
            y: my + 0.140 + i as f32 * 0.042,
            text: line.clone(),
            color: th.muted,
            size: 12.5,
            bold: false,
            align: crate::engine::scene::HudAlign::Left,
        });
    }
    scene.hud_button(
        0.5 - 0.14,
        my + mh - 0.082,
        0.28,
        0.056,
        cta_label,
        cta_action,
        accent,
        true,
    );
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

    #[test]
    fn all_strategy_games_3d_ascii_ru_en_and_hit_regions() {
        use crate::engine::scene::AsciiScene;
        use crate::engine::THEMES;
        use crate::i18n::Lang;

        let creators: [(&str, fn(usize, usize) -> Box<dyn Game>); 6] = [
            ("ashen_colony", create_ashen_colony),
            ("autowar_cell", create_autowar_cell),
            ("bureau_ash", create_bureau_ash),
            ("cargo_rust", create_cargo_rust),
            ("chrono_diff", create_chrono_diff),
            ("depth", create_depth),
        ];

        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();

        for (name, mk) in creators {
            let mut ru_hud = String::new();
            let mut en_hud = String::new();

            for lang in [Lang::Ru, Lang::En] {
                let mut g = mk(120, 40);
                g.set_theme(THEMES[0]);
                g.set_lang(lang);
                assert!(g.supports_ascii_3d(), "{name} must support native 3D ASCII");

                // Start game and verify zoom + gameplay keys across 60 frames
                g.on_key(Key::Space, &mut sfx);
                g.on_key(Key::ZoomIn, &mut sfx);
                g.on_key(Key::ZoomOut, &mut sfx);
                g.on_key(Key::Right, &mut sfx);
                g.on_key(Key::Alt, &mut sfx);
                g.on_key(Key::Action, &mut sfx);

                for frame in 0..60 {
                    g.step(1.0 / 60.0, &mut sfx);
                    if frame == 20 {
                        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                        g.render_scene(&mut scene);
                        scene.finalize();
                        let actions: Vec<_> = scene.hits.iter().take(4).map(|h| h.action).collect();
                        assert!(!actions.is_empty(), "{name} ({lang:?}) had no HitRegions on frame 20");
                        for act in actions {
                            g.on_hit(act, &mut sfx);
                        }
                    }
                }

                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                g.render_scene(&mut scene);
                scene.finalize();

                assert!(
                    scene.glyphs.len() >= 40,
                    "{name} ({lang:?}) emitted too few 3D ASCII glyphs: {}",
                    scene.glyphs.len()
                );
                assert!(
                    scene.glyphs.iter().all(|gl| (32..=126).contains(&gl.ch)),
                    "{name} ({lang:?}) emitted non-ASCII glyph"
                );
                assert!(
                    !scene.hud_texts.is_empty(),
                    "{name} ({lang:?}) emitted empty HUD texts"
                );
                assert!(
                    !scene.hits.is_empty(),
                    "{name} ({lang:?}) emitted empty HitRegions"
                );

                let joined: String = scene
                    .hud_texts
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                if lang == Lang::Ru {
                    ru_hud = joined;
                } else {
                    en_hud = joined;
                }
                eprintln!(
                    "[strategy-3d] {} ({:?}): glyphs={}, world_cells={}, glows={}, hud_texts={}, hits={}",
                    name,
                    lang,
                    scene.glyphs.len(),
                    scene.world_cells.len(),
                    scene.glows.len(),
                    scene.hud_texts.len(),
                    scene.hits.len()
                );
            }

            assert_ne!(
                ru_hud, en_hud,
                "{name} HUD text should differ between Lang::Ru and Lang::En"
            );
        }
    }
}
