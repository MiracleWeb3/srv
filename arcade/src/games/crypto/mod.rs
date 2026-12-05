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
use crate::engine::lighting::{MaterialRamp, Vec3};
use crate::engine::scene::{AsciiScene, GlyphInstance, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::ui::fmt_num;
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion, Key};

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

pub const ZOOM_MIN: f32 = 0.65;
pub const ZOOM_MAX: f32 = 1.80;

pub fn fmt_money(lang: Lang, n: i64) -> String {
    match lang {
        Lang::Ru => format!("{} ₽", fmt_num(n)),
        Lang::En => format!("${}", fmt_num(n)),
    }
}

pub fn fmt_signed_money(lang: Lang, n: i64) -> String {
    match lang {
        Lang::Ru => fmt_signed_rub(n),
        Lang::En => {
            if n > 0 {
                format!("+${}", fmt_num(n))
            } else if n < 0 {
                format!("-${}", fmt_num(n.abs()))
            } else {
                "$0".to_string()
            }
        }
    }
}

#[inline]
pub fn handle_zoom_key(target_zoom: &mut f32, key: Key) -> bool {
    match key {
        Key::ZoomIn => {
            *target_zoom = (*target_zoom * 1.14).clamp(ZOOM_MIN, ZOOM_MAX);
            true
        }
        Key::ZoomOut => {
            *target_zoom = (*target_zoom / 1.14).clamp(ZOOM_MIN, ZOOM_MAX);
            true
        }
        _ => false,
    }
}

#[inline]
pub fn step_zoom(zoom: &mut f32, target_zoom: f32, dt: f32) {
    let k = (dt * 9.0).clamp(0.0, 1.0);
    *zoom += (target_zoom.clamp(ZOOM_MIN, ZOOM_MAX) - *zoom) * k;
    *zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
}

/// Projects a 3D world point and registers a normalized clickable `HitRegion` around it.
pub fn push_world_hit(
    scene: &mut AsciiScene,
    pos: Vec3,
    half_w_world: f32,
    half_h_world: f32,
    action: HitAction,
    hover: impl Into<String>,
) {
    let (sx, sy, _) = scene.camera.project(pos, scene.view_w, scene.view_h);
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    let hw = (half_w_world * unit / scene.view_w.max(1.0)).clamp(0.025, 0.28);
    let hh = (half_h_world * unit / scene.view_h.max(1.0)).clamp(0.025, 0.28);
    let nx = (sx / scene.view_w.max(1.0)).clamp(0.0, 1.0);
    let ny = (sy / scene.view_h.max(1.0)).clamp(0.0, 1.0);
    scene.push_hit(HitRegion {
        x: (nx - hw).clamp(0.0, 1.0),
        y: (ny - hh).clamp(0.0, 1.0),
        w: (hw * 2.0).min(1.0),
        h: (hh * 2.0).min(1.0),
        action,
        hover_label: Some(hover.into()),
    });
}

/// Emits a glowing 3D ASCII line segment between `a` and `b` using printable ASCII `ch`.
pub fn emit_world_line(
    scene: &mut AsciiScene,
    a: Vec3,
    b: Vec3,
    steps: usize,
    color: Rgb,
    ch: u8,
    scale_mul: f32,
) {
    let n = steps.max(2);
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    let px = (unit * 0.42 * scale_mul).clamp(5.0, 32.0);
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let p = Vec3::new(
            a.x + (b.x - a.x) * f,
            a.y + (b.y - a.y) * f,
            a.z + (b.z - a.z) * f,
        );
        let (sx, sy, depth) = scene.camera.project(p, scene.view_w, scene.view_h);
        scene.emit_glyph(GlyphInstance {
            sx,
            sy,
            depth: depth + 0.04,
            scale: px,
            rotation: 0.0,
            ch,
            color,
            alpha: 245,
        });
    }
}

/// Emits a glowing horizontal 3D ASCII ring on the XZ plane.
pub fn emit_3d_ring(
    scene: &mut AsciiScene,
    center: Vec3,
    radius: f32,
    steps: usize,
    color: Rgb,
    ch: u8,
    emissive: f32,
) {
    let n = steps.max(8);
    for i in 0..n {
        let a = (i as f32 / n as f32) * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        scene.emit_world_cell(WorldCell {
            pos: Vec3::new(center.x + c * radius, center.y, center.z + s * radius),
            normal: Vec3::UP,
            base_color: color,
            ramp: MaterialRamp::Emissive,
            emissive,
            glyph_override: Some(ch),
            scale_mul: 0.84,
        });
    }
}

/// Crisp status sub-banner directly below `CardHud::top_bar` plus subtle zoom `-`/`+` buttons.
pub fn emit_hud_banner(scene: &mut AsciiScene, theme: Theme, lang: Lang, text: impl Into<String>, accent: Rgb) {
    scene.hud_box(HudBox {
        x: 0.015,
        y: 0.084,
        w: 0.895,
        h: 0.042,
        bg: theme.bg2,
        border: Some(scale_rgb(accent, 0.7)),
        alpha: 0.84,
        radius: 5.0,
    });
    scene.hud_text(HudText {
        x: 0.462,
        y: 0.105,
        text: text.into(),
        color: accent,
        size: 12.5,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_button(
        0.918,
        0.084,
        0.031,
        0.042,
        "-",
        HitAction::Key(Key::ZoomOut),
        theme.muted,
        false,
    );
    scene.hud_button(
        0.954,
        0.084,
        0.031,
        0.042,
        "+",
        HitAction::Key(Key::ZoomIn),
        theme.accent2,
        false,
    );
    let _ = lang;
}

/// Evenly centered clickable bottom action dock (`y = 0.908..0.976`).
pub fn emit_bottom_dock(scene: &mut AsciiScene, buttons: &[(String, HitAction, Rgb, bool)]) {
    let n = buttons.len();
    if n == 0 {
        return;
    }
    let gap = 0.012;
    let max_w = (0.96 - gap * (n.saturating_sub(1)) as f32) / n as f32;
    let btn_w = max_w.clamp(0.11, 0.21);
    let total_w = btn_w * n as f32 + gap * (n.saturating_sub(1)) as f32;
    let x0 = (1.0 - total_w) * 0.5;
    for (i, (lbl, act, col, active)) in buttons.iter().enumerate() {
        let bx = x0 + i as f32 * (btn_w + gap);
        scene.hud_button(bx, 0.908, btn_w, 0.068, lbl.clone(), *act, *col, *active);
    }
}

/// Translucent floating modal card (Start / Refill / Help) that leaves the 3D scene visible around it.
pub fn emit_hud_modal(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    subtitle: &str,
    lines: &[&str],
    btn_label: &str,
    btn_action: HitAction,
    accent: Rgb,
) {
    let box_w = 0.54;
    let box_h = (0.24 + lines.len() as f32 * 0.042).clamp(0.28, 0.54);
    let bx = (1.0 - box_w) * 0.5;
    let by = (0.88 - box_h) * 0.54 + 0.06;
    scene.hud_box(HudBox {
        x: bx,
        y: by,
        w: box_w,
        h: box_h,
        bg: theme.panel,
        border: Some(accent),
        alpha: 0.92,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: by + 0.042,
        text: title.to_string(),
        color: accent,
        size: 18.0,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_text(HudText {
        x: 0.5,
        y: by + 0.084,
        text: subtitle.to_string(),
        color: theme.text,
        size: 13.0,
        bold: false,
        align: HudAlign::Center,
    });
    for (i, line) in lines.iter().enumerate() {
        scene.hud_text(HudText {
            x: bx + 0.032,
            y: by + 0.132 + i as f32 * 0.040,
            text: (*line).to_string(),
            color: theme.muted,
            size: 12.2,
            bold: false,
            align: HudAlign::Left,
        });
    }
    let bw = 0.24;
    scene.hud_button(
        0.5 - bw * 0.5,
        by + box_h - 0.078,
        bw,
        0.056,
        btn_label,
        btn_action,
        accent,
        true,
    );
    let _ = tr(lang, "", "");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::{Game, THEMES};

    fn all_crypto_games() -> Vec<(&'static str, Box<dyn Game>)> {
        vec![
            ("crash-ascent", create_crash_ascent(120, 40)),
            ("mines-depth", create_mines_depth(120, 40)),
            ("tty-buckshot", create_tty_buckshot(120, 40)),
            ("degen-tick", create_degen_tick(120, 40)),
            ("plinko", create_plinko(120, 40)),
            ("dice-limbo", create_dice_limbo(120, 40)),
            ("tower-keno", create_tower_climb(120, 40)),
            ("turbo-roach", create_turbo_roach(120, 40)),
            ("tty-arena", create_tty_arena(120, 40)),
            ("scratch-tty", create_scratch_tty(120, 40)),
        ]
    }

    #[test]
    fn all_10_crypto_games_3d_ascii_ru_en_keys_hits_and_60_frames() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut canvas = PixelCanvas::new(120, 40);

        for lang in [Lang::Ru, Lang::En] {
            for (slug, mut game) in all_crypto_games() {
                assert!(game.supports_ascii_3d(), "{slug} must support ascii 3d");
                game.set_theme(THEMES[0]);
                game.set_lang(lang);

                // Exercise zoom keys before start
                game.on_key(Key::ZoomIn, &mut sfx);
                game.on_key(Key::ZoomOut, &mut sfx);

                // Render start state
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();
                assert!(
                    scene.glyphs.len() >= 40,
                    "{slug} ({lang:?}) start scene too sparse: {} glyphs",
                    scene.glyphs.len()
                );
                assert!(!scene.hud_texts.is_empty(), "{slug} ({lang:?}) missing hud_texts on start");
                assert!(!scene.hits.is_empty(), "{slug} ({lang:?}) missing hits on start");

                // Start via key and exercise directional + action keys
                game.on_key(Key::Space, &mut sfx);
                game.on_key(Key::Right, &mut sfx);
                game.on_key(Key::Up, &mut sfx);
                game.on_key(Key::ZoomIn, &mut sfx);

                // Step 30 frames, render, exercise a hit region from the rendered scene, step 30 more frames
                for _ in 0..30 {
                    game.step(1.0 / 60.0, &mut sfx);
                }
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();
                assert!(!scene.hits.is_empty(), "{slug} ({lang:?}) missing hits mid-game");
                let sample_action = scene.hits[0].action;
                game.on_hit(sample_action, &mut sfx);
                // Also test Cell / Custom hits specifically where applicable
                game.on_hit(HitAction::Cell(1, 0), &mut sfx);
                game.on_hit(HitAction::Custom(1), &mut sfx);

                for _ in 0..30 {
                    game.step(1.0 / 60.0, &mut sfx);
                }

                // Render active 3D scene and assert strict invariants
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();

                assert!(
                    scene.glyphs.len() >= 650,
                    "{slug} ({lang:?}) active scene glyphs {} < 650",
                    scene.glyphs.len()
                );
                assert!(
                    scene.glyphs.len() <= 2400,
                    "{slug} ({lang:?}) active scene glyphs {} > 2400",
                    scene.glyphs.len()
                );
                for g in &scene.glyphs {
                    assert!(
                        (32..=126).contains(&g.ch),
                        "{slug} ({lang:?}) emitted non-ASCII byte {}",
                        g.ch
                    );
                }
                assert!(!scene.hud_texts.is_empty(), "{slug} ({lang:?}) empty hud_texts");
                assert!(!scene.hits.is_empty(), "{slug} ({lang:?}) empty hits");

                // Ensure legacy 2D PixelCanvas render still compiles & runs cleanly
                game.render(&mut canvas);
            }
        }
    }
}
