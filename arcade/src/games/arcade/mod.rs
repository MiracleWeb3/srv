//! SRV Arcade V3 — 7 Pure-Rust 60 FPS 32/64-Bit HD Arcade & Action Games:
//! 1. Cyber Runner      (`create_cyber_runner`)
//! 2. Katana ZERO       (`create_katana_zero`)
//! 3. Geometry Dash     (`create_geometry_dash`)
//! 4. Space Blaster     (`create_space_blaster`)
//! 5. Vampire Shell     (`create_vampire_shell`)
//! 6. Polarity Kinetic  (`create_typerunner`)
//! 7. SIGKILL // Rootkit(`create_sigkill`)

mod cyber_runner;
mod geometry_dash;
mod katana_zero;
mod polarity_kinetic;
mod sigkill_rootkit;
mod space_blaster;
mod vampire_shell;

use crate::engine::canvas::PixelCanvas;
use crate::engine::lighting::{clamp_ascii, fast_hash, MaterialRamp, Vec3};
use crate::engine::scene::{
    AsciiScene, GlowQuad, GlyphInstance, HudAlign, HudBox, HudText, MeshPoint, WorldCell,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, Key};

pub use cyber_runner::create_cyber_runner;
pub use geometry_dash::create_geometry_dash;
pub use katana_zero::create_katana_zero;
pub use polarity_kinetic::create_typerunner;
pub use sigkill_rootkit::create_sigkill;
pub use space_blaster::create_space_blaster;
pub use vampire_shell::create_vampire_shell;

/// Logical vertical span for every arcade stage (`0.0` top .. `100.0` bottom).
pub const WORLD_H: f32 = 100.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Start,
    Playing,
    GameOver,
}

#[derive(Clone)]
pub(crate) struct DeathInfo {
    pub cause: String,
    pub tip: String,
    pub spot: Option<(f32, f32)>,
}

impl DeathInfo {
    pub fn none() -> Self {
        Self {
            cause: String::new(),
            tip: String::new(),
            spot: None,
        }
    }
}

/// Resolution-independent zoomed-out stage projection mapping logical world coordinates
/// `(0..world_w, 0..100)` onto the `2×2` Quadrant HD `PixelCanvas` (`540×130` at `270×65`).
#[derive(Clone, Copy)]
pub(crate) struct Stage {
    pub w: usize,
    pub h: usize,
    pub top_px: i32,
    pub bot_px: i32,
    pub h_px: f32,
    pub w_px: f32,
    pub hdw: f32,
    pub world_w: f32,
    pub scale: f32,
}

impl Stage {
    /// Zoomed-out camera width (`220..380` world units) so the player sees ~1.7× more road,
    /// rooftop, arena, or space ahead across `80×24`..`270×65`!
    pub fn world_w_for(w: usize, h: usize) -> f32 {
        let dock = if h >= 22 { 4 } else { 2 };
        let h_px = ((h.saturating_sub(dock)) * 2).saturating_sub(2).max(20) as f32;
        let base = w.max(40) as f32 / (h_px / WORLD_H);
        let zoom = (1.28 + (w as f32 / 270.0) * 0.42).clamp(1.30, 1.70);
        (base * zoom).clamp(220.0, 380.0)
    }

    pub fn from_dims(w: usize, h: usize, world_w: f32) -> Self {
        let dock = if h >= 22 { 4 } else { 2 };
        let top_px = 2i32;
        let bot_px = ((h.saturating_sub(dock)) * 2).max(22) as i32;
        let h_px = (bot_px - top_px).max(20) as f32;
        let w_px = w.max(40) as f32;
        let hdw = w_px * 2.0;
        let scale = ((h as f32 / 24.0).min(w as f32 / 90.0)).clamp(1.0, 3.2);
        Self {
            w: w.max(40),
            h: h.max(16),
            top_px,
            bot_px,
            h_px,
            w_px,
            hdw,
            world_w: world_w.max(120.0),
            scale,
        }
    }

    pub fn from_canvas(canvas: &PixelCanvas, world_w: f32) -> Self {
        Self::from_dims(canvas.w, canvas.h, world_w)
    }

    /// Maps logical world X (`0..world_w`) onto native HD horizontal subpixels (`0..canvas.hdw`).
    #[inline]
    pub fn hpx_x(&self, wx: f32) -> f32 {
        (wx / self.world_w) * self.hdw
    }

    /// Maps logical world Y (`0..WORLD_H`) onto native HD vertical subpixels (`top_px..bot_px`).
    #[inline]
    pub fn hpx_y(&self, wy: f32) -> f32 {
        self.top_px as f32 + (wy / WORLD_H) * self.h_px
    }

    #[inline]
    pub fn hlen_x(&self, dw: f32) -> f32 {
        ((dw / self.world_w) * self.hdw).max(1.0)
    }

    #[inline]
    pub fn hlen_y(&self, dh: f32) -> f32 {
        ((dh / WORLD_H) * self.h_px).max(1.0)
    }

    /// Sleek zoomed-out entity visual height in HD rows (`15..19%` of stage height).
    #[inline]
    pub fn entity_size(&self, frac_of_h: f32) -> f32 {
        (self.h_px * frac_of_h).clamp(6.5, 25.0)
    }

    #[inline]
    pub fn px_x(&self, wx: f32) -> i32 {
        ((wx / self.world_w) * self.w_px).round() as i32
    }

    #[inline]
    pub fn px_y(&self, wy: f32) -> i32 {
        self.top_px + ((wy / WORLD_H) * self.h_px).round() as i32
    }

    #[inline]
    pub fn cell_x(&self, wx: f32) -> usize {
        self.px_x(wx).clamp(0, self.w.saturating_sub(1) as i32) as usize
    }

    #[inline]
    pub fn cell_y(&self, wy: f32) -> usize {
        (self.px_y(wy) / 2).clamp(1, self.h.saturating_sub(2) as i32) as usize
    }
}

/// World-space HD particle system that renders crisp subpixel sparks & embers.
#[derive(Clone, Copy)]
pub(crate) struct WParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub ttl: f32,
    pub max_ttl: f32,
    pub c0: Rgb,
    pub c1: Rgb,
    pub big: bool,
    pub gravity: f32,
}

pub(crate) struct WorldParticles {
    pub items: Vec<WParticle>,
}

impl WorldParticles {
    pub fn new() -> Self {
        Self {
            items: Vec::with_capacity(160),
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn burst(
        &mut self,
        rng: &mut Rng,
        x: f32,
        y: f32,
        count: usize,
        speed: f32,
        c0: Rgb,
        c1: Rgb,
        gravity: f32,
    ) {
        for _ in 0..count {
            if self.items.len() >= 200 {
                break;
            }
            let ang = rng.range_f32(0.0, std::f32::consts::TAU);
            let spd = rng.range_f32(speed * 0.35, speed);
            let ttl = rng.range_f32(0.22, 0.52);
            self.items.push(WParticle {
                x,
                y,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                ttl,
                max_ttl: ttl,
                c0,
                c1,
                big: rng.f32() < 0.42,
                gravity,
            });
        }
    }

    pub fn directional(
        &mut self,
        rng: &mut Rng,
        x: f32,
        y: f32,
        count: usize,
        base_ang: f32,
        spread: f32,
        speed: f32,
        c0: Rgb,
        c1: Rgb,
        gravity: f32,
    ) {
        for _ in 0..count {
            if self.items.len() >= 200 {
                break;
            }
            let ang = base_ang + rng.range_f32(-spread, spread);
            let spd = rng.range_f32(speed * 0.45, speed);
            let ttl = rng.range_f32(0.18, 0.44);
            self.items.push(WParticle {
                x,
                y,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                ttl,
                max_ttl: ttl,
                c0,
                c1,
                big: rng.f32() < 0.35,
                gravity,
            });
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.items.retain_mut(|p| {
            p.ttl -= dt;
            p.vy += p.gravity * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.ttl > 0.0
        });
    }

    pub fn render(&self, canvas: &mut PixelCanvas, st: &Stage, sx_hd: f32, sy_hd: f32) {
        for p in &self.items {
            let t = 1.0 - (p.ttl / p.max_ttl.max(0.001));
            let col = lerp_rgb(p.c0, p.c1, t);
            let hx = (st.hpx_x(p.x) + sx_hd).round() as i32;
            let hy = (st.hpx_y(p.y) + sy_hd).round() as i32;
            if p.big {
                canvas.fill_rect_hd(hx - 1, hy, 3, 2, col);
                canvas.blend_hd(hx - 2, hy, col, 0.45);
                canvas.blend_hd(hx + 2, hy, col, 0.45);
            } else {
                canvas.fill_rect_hd(hx, hy, 2, 1, col);
            }
        }
    }
}

/// Smooth anti-aliased dashed laser/telegraph line in native `2×2` HD subpixel space.
pub(crate) fn draw_dashed_line_hd(
    canvas: &mut PixelCanvas,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dash: f32,
    gap: f32,
    phase: f32,
    col: Rgb,
    alpha: f32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let dist = dx.hypot(dy);
    if dist < 1.0 {
        return;
    }
    let cycle = (dash + gap).max(2.0);
    let steps = (dist / 1.5).ceil().clamp(1.0, 420.0) as i32;
    let mut i = 0;
    while i < steps {
        let d0 = (i as f32 / steps as f32) * dist;
        if ((d0 + phase).rem_euclid(cycle)) < dash {
            let d1 = (d0 + dash.min(dist - d0)).min(dist);
            let t0 = d0 / dist;
            let t1 = d1 / dist;
            canvas.aa_line_hd(
                x0 + dx * t0,
                y0 + dy * t0,
                x0 + dx * t1,
                y0 + dy * t1,
                col,
                alpha,
            );
            let skip = ((dash + gap) / 1.5).floor().max(1.0) as i32;
            i += skip;
        } else {
            i += 1;
        }
    }
}

/// Smooth HD gradient progress / charge / HP bar in native HD pixel coords.
pub(crate) fn draw_bar_hd(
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
    canvas.fill_rect_hd(x, y, w, h, track);
    let fw = ((w as f32) * frac.clamp(0.0, 1.0)).round() as i32;
    if fw > 0 {
        canvas.fill_rect_grad_h_hd(x, y, fw, h, fill_left, fill_right);
    }
}

/// Computes calm screen-shake offset `(dx_hd, dy_hd)` in native HD pixels.
#[inline]
pub(crate) fn shake_offset_hd(shake: f32, t: f32, scale: f32) -> (f32, f32) {
    if shake <= 0.005 {
        return (0.0, 0.0);
    }
    let amp = (shake * 2.4 * scale).min(4.0);
    let dx = (t * 58.0).sin() * amp * 2.0;
    let dy = (t * 47.0).cos() * amp * 0.7;
    (dx, dy)
}

/// Smooth camera zoom controller clamped cleanly to `0.65..=1.8`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CamZoom {
    pub cur: f32,
    pub target: f32,
}

impl CamZoom {
    pub const MIN: f32 = 0.65;
    pub const MAX: f32 = 1.80;

    pub fn new(initial: f32) -> Self {
        let z = initial.clamp(Self::MIN, Self::MAX);
        Self { cur: z, target: z }
    }

    pub fn handle_key(&mut self, key: Key) -> bool {
        match key {
            Key::ZoomIn => {
                self.target = (self.target * 1.14).clamp(Self::MIN, Self::MAX);
                true
            }
            Key::ZoomOut => {
                self.target = (self.target / 1.14).clamp(Self::MIN, Self::MAX);
                true
            }
            _ => false,
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.step_with_bias(dt, 1.0);
    }

    pub fn step_with_bias(&mut self, dt: f32, bias_mul: f32) {
        let desired = (self.target * bias_mul).clamp(Self::MIN, Self::MAX);
        let k = (dt * 8.0).clamp(0.0, 1.0);
        self.cur = (self.cur + (desired - self.cur) * k).clamp(Self::MIN, Self::MAX);
    }
}

pub(crate) fn hp_hearts(hp: i32, max_hp: i32) -> String {
    let mut s = String::with_capacity(max_hp.max(0) as usize * 3);
    for i in 0..max_hp.max(0) {
        s.push(if i < hp { '♥' } else { '♡' });
    }
    s
}

/// Emits a single projected 3D ASCII glyph with optional soft glow halo.
pub(crate) fn emit_glyph_3d(
    scene: &mut AsciiScene,
    pos: Vec3,
    ch: u8,
    color: Rgb,
    scale_ratio: f32,
    alpha: u8,
    glow_radius_world: f32,
    glow_alpha: f32,
) {
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    let px = (unit * 0.44 * scale_ratio).clamp(5.0, 38.0);
    let (sx, sy, depth) = scene.camera.project(pos, scene.view_w, scene.view_h);
    let m = px * 2.0;
    if sx < -m || sx > scene.view_w + m || sy < -m || sy > scene.view_h + m {
        return;
    }
    if glow_radius_world > 0.0 && glow_alpha > 0.005 {
        scene.emit_glow(GlowQuad {
            sx,
            sy,
            radius_px: glow_radius_world * unit,
            color,
            alpha: glow_alpha,
        });
    }
    scene.emit_glyph(GlyphInstance {
        sx,
        sy,
        depth: depth + 0.08,
        scale: px,
        rotation: 0.0,
        ch,
        color,
        alpha,
    });
}

/// Emits an interpolated 3D ASCII line between `a` and `b`.
pub(crate) fn emit_line_3d(
    scene: &mut AsciiScene,
    a: Vec3,
    b: Vec3,
    steps: usize,
    ch: u8,
    color: Rgb,
    scale_ratio: f32,
    alpha: u8,
) {
    let n = steps.max(2);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let p = Vec3::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.z + (b.z - a.z) * t,
        );
        emit_glyph_3d(scene, p, ch, color, scale_ratio, alpha, 0.0, 0.0);
    }
}

/// Emits a horizontal XZ 3D ASCII ring (for shockwaves, parry indicators, auras, telegraphs).
pub(crate) fn emit_ring_3d(
    scene: &mut AsciiScene,
    center: Vec3,
    rx: f32,
    rz: f32,
    steps: usize,
    ch: u8,
    color: Rgb,
    scale_ratio: f32,
    alpha: u8,
) {
    let n = steps.max(6);
    for i in 0..n {
        let a = (i as f32 / n as f32) * std::f32::consts::TAU;
        let p = Vec3::new(center.x + a.cos() * rx, center.y, center.z + a.sin() * rz);
        emit_glyph_3d(scene, p, ch, color, scale_ratio, alpha, 0.0, 0.0);
    }
}

/// Emits a faceted 3D ASCII pyramid (floor/ceiling spikes & hazards) as lit `WorldCell`s.
pub(crate) fn emit_pyramid_3d(
    scene: &mut AsciiScene,
    base_center: Vec3,
    half_w: f32,
    height: f32,
    point_down: bool,
    color: Rgb,
    emissive: f32,
) {
    let dir = if point_down { -1.0 } else { 1.0 };
    let apex = Vec3::new(base_center.x, base_center.y + dir * height, base_center.z);
    // Apex tip
    scene.emit_world_cell(WorldCell {
        pos: apex,
        normal: Vec3::new(0.0, dir, 0.0),
        base_color: lerp_rgb(color, rgb(255, 240, 242), 0.45),
        ramp: MaterialRamp::Emissive,
        emissive: (emissive + 0.35).min(1.0),
        glyph_override: Some(if point_down { b'v' } else { b'^' }),
        scale_mul: 0.92,
    });
    // 2 tapered rings of 4 corners + 4 face midpoints
    for ring in 0..2 {
        let frac = if ring == 0 { 0.48 } else { 0.96 };
        let r = half_w * frac;
        let y = base_center.y + dir * height * (1.0 - frac);
        for k in 0..8 {
            let a = (k as f32 / 8.0) * std::f32::consts::TAU + std::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            let rad = if k % 2 == 0 { r } else { r * 0.78 };
            scene.emit_world_cell(WorldCell {
                pos: Vec3::new(base_center.x + c * rad, y, base_center.z + s * rad),
                normal: Vec3::new(c * 0.7, dir * 0.55, s * 0.7).normalize(),
                base_color: color,
                ramp: MaterialRamp::Metal,
                emissive,
                glyph_override: None,
                scale_mul: 0.80,
            });
        }
    }
}

/// Projects & shades a procedural 3D `MeshPoint` slice with full Euler rotation `(rx, ry, rz)`.
pub(crate) fn emit_mesh_rot(
    scene: &mut AsciiScene,
    mesh: &[MeshPoint],
    origin: Vec3,
    rx: f32,
    ry: f32,
    rz: f32,
    mesh_scale: f32,
    glyph_scale_ratio: f32,
    color_tint: Option<Rgb>,
) {
    let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
    let base_glyph_px = (unit * 0.42 * glyph_scale_ratio).clamp(5.0, 34.0);
    let margin = base_glyph_px * 2.0;

    for (i, pt) in mesh.iter().enumerate() {
        let local_p = pt.pos.rotate_z(rz).rotate_x(rx).rotate_y(ry).scale(mesh_scale);
        let world_p = origin.add(local_p);
        let (sx, sy, depth) = scene.camera.project(world_p, scene.view_w, scene.view_h);
        if sx < -margin || sx > scene.view_w + margin || sy < -margin || sy > scene.view_h + margin {
            continue;
        }
        let world_n = pt.normal.rotate_z(rz).rotate_x(rx).rotate_y(ry);
        let base_col = match color_tint {
            Some(tint) => lerp_rgb(pt.color, tint, 0.38),
            None => pt.color,
        };
        let seed = fast_hash(
            (pt.pos.x * 37.0) as i32,
            (pt.pos.y * 37.0) as i32,
            i as i32,
        );
        let (auto_ch, lit_col, _lum) = scene.light_rig.shade_point(
            world_p,
            world_n,
            base_col,
            pt.ramp,
            pt.emissive,
            false,
            seed,
        );
        let ch = clamp_ascii(pt.glyph_override.unwrap_or(auto_ch));
        if ch == b' ' {
            continue;
        }
        scene.glyphs.push(GlyphInstance {
            sx,
            sy,
            depth,
            scale: (base_glyph_px * pt.scale_mul).clamp(4.5, 42.0),
            rotation: 0.0,
            ch,
            color: lit_col,
            alpha: 255,
        });
    }
}

/// Projects existing gameplay `WorldParticles` into 3D glowing ASCII sparks.
pub(crate) fn emit_world_particles_3d<F>(
    particles: &WorldParticles,
    scene: &mut AsciiScene,
    map_pos: F,
) where
    F: Fn(f32, f32) -> Vec3,
{
    const SPARKS: &[u8] = b"*+x.:";
    for (i, p) in particles.items.iter().take(90).enumerate() {
        let t = 1.0 - (p.ttl / p.max_ttl.max(0.001)).clamp(0.0, 1.0);
        let col = lerp_rgb(p.c0, p.c1, t);
        let ch = SPARKS[(i + if p.big { 0 } else { 2 }) % SPARKS.len()];
        let alpha = ((1.0 - t) * 255.0).clamp(32.0, 255.0) as u8;
        let pos = map_pos(p.x, p.y);
        emit_glyph_3d(
            scene,
            pos,
            ch,
            col,
            if p.big { 0.95 } else { 0.72 },
            alpha,
            if p.big && t < 0.55 { 0.45 } else { 0.0 },
            0.16 * (1.0 - t),
        );
    }
}

/// Renders a sleek bottom dock panel behind HUD action buttons.
pub(crate) fn draw_bottom_dock_3d(scene: &mut AsciiScene, theme: Theme) {
    scene.hud_box(HudBox {
        x: 0.015,
        y: 0.905,
        w: 0.97,
        h: 0.080,
        bg: theme.panel,
        border: Some(theme.border),
        alpha: 0.84,
        radius: 6.0,
    });
}

/// Renders a compact bilingual start overlay so the live 3D ASCII world shines behind it.
pub(crate) fn draw_start_overlay_3d(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    subtitle: &str,
    tips: &[&str],
) {
    let x = 0.24;
    let y = 0.56;
    let w = 0.52;
    let h = 0.32;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: theme.panel,
        border: Some(theme.gold),
        alpha: 0.82,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: y + 0.045,
        text: title.to_string(),
        color: theme.gold,
        size: 18.0,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: y + 0.095,
        text: subtitle.to_string(),
        color: theme.text,
        size: 13.0,
        bold: false,
        align: HudAlign::Center,
    });
    for (i, line) in tips.iter().take(2).enumerate() {
        scene.hud_text(HudText {
            x: 0.50,
            y: y + 0.145 + i as f32 * 0.040,
            text: (*line).to_string(),
            color: theme.muted,
            size: 12.0,
            bold: false,
            align: HudAlign::Center,
        });
    }
    scene.hud_button(
        x + 0.05,
        y + h - 0.075,
        0.24,
        0.056,
        tr(lang, "▶ В БОЙ [Space]", "▶ PLAY [Space]"),
        HitAction::Key(Key::Space),
        theme.good,
        true,
    );
    scene.hud_button(
        x + w - 0.22,
        y + h - 0.075,
        0.17,
        0.056,
        tr(lang, "? Правила", "? Rules"),
        HitAction::Key(Key::Help),
        theme.accent2,
        false,
    );
}

/// Renders a bilingual game-over overlay with clickable retry button.
pub(crate) fn draw_gameover_overlay_3d(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    cause: &str,
    tip: &str,
    stats_line: &str,
) {
    let x = 0.20;
    let y = 0.26;
    let w = 0.60;
    let h = 0.42;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: theme.panel,
        border: Some(theme.bad),
        alpha: 0.90,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: y + 0.055,
        text: title.to_string(),
        color: theme.bad,
        size: 20.0,
        bold: true,
        align: HudAlign::Center,
    });
    if !cause.is_empty() {
        scene.hud_text(HudText {
            x: 0.50,
            y: y + 0.125,
            text: cause.to_string(),
            color: theme.text,
            size: 13.5,
            bold: true,
            align: HudAlign::Center,
        });
    }
    if !tip.is_empty() {
        scene.hud_text(HudText {
            x: 0.50,
            y: y + 0.180,
            text: tip.to_string(),
            color: theme.accent2,
            size: 12.0,
            bold: false,
            align: HudAlign::Center,
        });
    }
    scene.hud_text(HudText {
        x: 0.50,
        y: y + 0.245,
        text: stats_line.to_string(),
        color: theme.gold,
        size: 13.5,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_button(
        0.35,
        y + h - 0.095,
        0.30,
        0.064,
        tr(lang, "↻ ЕЩЁ РАЗ [Space / R]", "↻ RETRY [Space / R]"),
        HitAction::Key(Key::Restart),
        theme.good,
        true,
    );
}

/// Renders a bilingual help overlay with clickable close button.
pub(crate) fn draw_help_overlay_3d(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    lines: &[&str],
) {
    let x = 0.15;
    let y = 0.16;
    let w = 0.70;
    let h = 0.62;
    scene.hud_box(HudBox {
        x,
        y,
        w,
        h,
        bg: scale_rgb(theme.panel, 0.96),
        border: Some(theme.accent2),
        alpha: 0.94,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: y + 0.055,
        text: title.to_string(),
        color: theme.gold,
        size: 17.0,
        bold: true,
        align: HudAlign::Center,
    });
    for (i, line) in lines.iter().take(6).enumerate() {
        scene.hud_text(HudText {
            x: x + 0.04,
            y: y + 0.135 + i as f32 * 0.062,
            text: (*line).to_string(),
            color: theme.text,
            size: 12.5,
            bold: false,
            align: HudAlign::Left,
        });
    }
    scene.hud_button(
        0.38,
        y + h - 0.088,
        0.24,
        0.058,
        tr(lang, "ЗАКРЫТЬ [Esc]", "CLOSE [Esc]"),
        HitAction::Key(Key::Esc),
        theme.accent2,
        true,
    );
}

/// Ensures every game factory returns `Box<dyn Game>`.
#[allow(dead_code)]
fn _assert_game_trait<T: Game>() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::THEMES;

    type Factory = (&'static str, fn(usize, usize) -> Box<dyn Game>);

    const ALL_ARCADE: &[Factory] = &[
        ("katana-zero", create_katana_zero),
        ("cyber-runner", create_cyber_runner),
        ("vampire-shell", create_vampire_shell),
        ("space-blaster", create_space_blaster),
        ("geometry-dash", create_geometry_dash),
        ("sigkill-rootkit", create_sigkill),
        ("polarity-kinetic", create_typerunner),
    ];

    #[test]
    fn all_7_arcade_games_render_3d_ru_en_hit_and_step_60_ticks() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();

        for &(slug, factory) in ALL_ARCADE {
            for &lang in &[Lang::Ru, Lang::En] {
                let mut game = factory(120, 40);
                assert!(
                    game.supports_ascii_3d(),
                    "{} must support native 3D ASCII rendering",
                    slug
                );
                game.set_theme(THEMES[0]);
                game.set_lang(lang);

                // Verify Start screen renders cleanly with hits & HUD
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();
                assert!(
                    scene.glyphs.len() >= 40,
                    "{} ({:?}) start scene too sparse: {} glyphs",
                    slug,
                    lang,
                    scene.glyphs.len()
                );
                assert!(!scene.hud_texts.is_empty(), "{} ({:?}) missing HUD text", slug, lang);
                assert!(!scene.hits.is_empty(), "{} ({:?}) missing HitRegions", slug, lang);

                // Start the game via Key::Space, test ZoomIn / ZoomOut, and step 60 ticks
                game.on_key(Key::Space, &mut sfx);
                game.on_key(Key::ZoomIn, &mut sfx);
                for tick in 0..60 {
                    if tick == 10 {
                        game.on_key(Key::Right, &mut sfx);
                    } else if tick == 20 {
                        game.on_key(Key::Alt, &mut sfx);
                    } else if tick == 30 {
                        game.on_key(Key::Up, &mut sfx);
                    } else if tick == 40 {
                        game.on_key(Key::ZoomOut, &mut sfx);
                    }
                    game.step(1.0 / 60.0, &mut sfx);
                }

                // Render active playing frame and exercise on_hit on every emitted HitRegion action
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                scene.finalize();

                assert!(
                    scene.glyphs.len() >= 40,
                    "{} ({:?}) playing scene too sparse: {} glyphs",
                    slug,
                    lang,
                    scene.glyphs.len()
                );
                assert!(
                    scene.glyphs.len() <= 3200,
                    "{} ({:?}) emitted too many glyphs for 60 FPS target: {}",
                    slug,
                    lang,
                    scene.glyphs.len()
                );
                for g in &scene.glyphs {
                    assert!(
                        (32..=126).contains(&g.ch),
                        "{} emitted non-ASCII glyph byte {}",
                        slug,
                        g.ch
                    );
                }
                assert!(!scene.hud_texts.is_empty(), "{} ({:?}) missing HUD texts", slug, lang);
                assert!(!scene.hits.is_empty(), "{} ({:?}) missing HitRegions", slug, lang);
                assert!(
                    (0.65..=1.80).contains(&scene.camera.zoom),
                    "{} zoom out of range: {}",
                    slug,
                    scene.camera.zoom
                );

                // Click first non-Help HUD button & playfield target via on_hit
                let actions: Vec<HitAction> = scene.hits.iter().map(|r| r.action).collect();
                for act in actions.into_iter().take(4) {
                    if act != HitAction::Key(Key::Help) {
                        game.on_hit(act, &mut sfx);
                    }
                }
                game.step(1.0 / 60.0, &mut sfx);

                // Verify legacy 2D PixelCanvas render still works without panicking
                let mut canvas = PixelCanvas::new(100, 32);
                game.render(&mut canvas);
            }
        }
    }

    #[test]
    fn katana_zero_chronos_zooms_camera_and_deflects_cleanly() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut game = create_katana_zero(120, 40);
        game.set_lang(Lang::En);
        game.on_key(Key::Space, &mut sfx); // Start

        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        game.render_scene(&mut scene);
        let base_zoom = scene.camera.zoom;

        game.on_key(Key::Alt, &mut sfx); // Enable Chronos slow-mo
        for _ in 0..25 {
            game.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        game.render_scene(&mut scene);
        scene.finalize();
        assert!(
            scene.camera.zoom > base_zoom + 0.08,
            "Chronos should smoothly zoom in: {} vs {}",
            scene.camera.zoom,
            base_zoom
        );
        // Trigger slash via on_hit
        game.on_hit(HitAction::Custom(1), &mut sfx);
        game.step(1.0 / 60.0, &mut sfx);
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        game.render_scene(&mut scene);
        scene.finalize();
        assert!(scene.glyphs.len() >= 800, "Katana ZERO flagship scene should be richly detailed: {}", scene.glyphs.len());
        assert!(!scene.glows.is_empty(), "Katana ZERO should emit katana/window glows");
    }

    #[test]
    fn katana_zero_and_vampire_shell_support_true_diagonal_8way_movement() {
        use crate::input::HeldKeys;
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();

        // 1. Katana ZERO: holding Up+Right moves diagonally (both X and Z change cleanly).
        let mut kz = create_katana_zero(120, 40);
        kz.on_key(Key::Space, &mut sfx);
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        kz.render_scene(&mut scene);
        let start_cam = scene.camera.target;

        let diag = HeldKeys {
            up: true,
            right: true,
            ..Default::default()
        };
        let (dx, dy) = diag.move_vec();
        assert!((dx - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert!((dy + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);

        kz.set_held_keys(diag);
        for _ in 0..30 {
            kz.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        kz.render_scene(&mut scene);
        let moved_cam = scene.camera.target;
        assert!(
            (moved_cam.x - start_cam.x).abs() > 0.25 && (moved_cam.z - start_cam.z).abs() > 0.05,
            "Katana ZERO should move diagonally across courtyard: {:?} -> {:?}",
            start_cam,
            moved_cam
        );

        // 2. Vampire Shell: holding Down+Left moves diagonally smoothly.
        let mut vs = create_vampire_shell(120, 40);
        vs.on_key(Key::Space, &mut sfx);
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        vs.render_scene(&mut scene);
        let vs_start = scene.camera.target;

        vs.set_held_keys(HeldKeys {
            down: true,
            left: true,
            ..Default::default()
        });
        for _ in 0..30 {
            vs.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        vs.render_scene(&mut scene);
        let vs_moved = scene.camera.target;
        assert!(
            vs_moved.x < vs_start.x - 0.15 && vs_moved.z > vs_start.z + 0.10,
            "Vampire Shell should move diagonally down-left: {:?} -> {:?}",
            vs_start,
            vs_moved
        );

        // 3. SIGKILL // Rootkit: holding Up+Right chains smoothly along diagonal fiber nodes.
        let mut sk = create_sigkill(120, 40);
        sk.on_key(Key::Space, &mut sfx);
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        sk.render_scene(&mut scene);
        let sk_start = scene.camera.target;
        sk.set_held_keys(diag);
        for _ in 0..45 {
            sk.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        sk.render_scene(&mut scene);
        let sk_moved = scene.camera.target;
        assert!(
            (sk_moved.x - sk_start.x).abs() > 0.05 || (sk_moved.z - sk_start.z).abs() > 0.05,
            "SIGKILL // Rootkit should traverse fiber graph while holding diagonal keys: {:?} -> {:?}",
            sk_start,
            sk_moved
        );
    }

    #[test]
    fn zoom_keys_clamp_within_bounds() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut game = create_cyber_runner(120, 40);
        for _ in 0..20 {
            game.on_key(Key::ZoomIn, &mut sfx);
        }
        for _ in 0..60 {
            game.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        game.render_scene(&mut scene);
        assert!(scene.camera.zoom <= 1.801 && scene.camera.zoom >= 1.70);

        for _ in 0..30 {
            game.on_key(Key::ZoomOut, &mut sfx);
        }
        for _ in 0..60 {
            game.step(1.0 / 60.0, &mut sfx);
        }
        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
        game.render_scene(&mut scene);
        assert!(scene.camera.zoom >= 0.649 && scene.camera.zoom <= 0.72);
    }
}
