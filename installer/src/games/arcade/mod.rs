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
use crate::engine::{lerp_rgb, Game, Rgb, Rng};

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

/// Ensures every game factory returns `Box<dyn Game>`.
#[allow(dead_code)]
fn _assert_game_trait<T: Game>() {}
