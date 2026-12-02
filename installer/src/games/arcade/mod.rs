//! SRV Arcade V3 — 7 Pure-Rust 60 FPS Arcade & Action Games:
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
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng};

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

/// Resolution-independent stage projection mapping logical world coordinates
/// `(0..world_w, 0..100)` onto the half-block `PixelCanvas` with true X+Y sprite scaling.
#[derive(Clone, Copy)]
pub(crate) struct Stage {
    pub w: usize,
    pub h: usize,
    pub top_px: i32,
    pub bot_px: i32,
    pub h_px: f32,
    pub w_px: f32,
    pub world_w: f32,
    pub scale: f32,
}

impl Stage {
    pub fn world_w_for(w: usize, h: usize) -> f32 {
        let dock = if h >= 22 { 4 } else { 2 };
        let h_px = ((h.saturating_sub(dock)) * 2).saturating_sub(2).max(20) as f32;
        (w.max(40) as f32 / (h_px / WORLD_H)).clamp(120.0, 250.0)
    }

    pub fn from_dims(w: usize, h: usize, world_w: f32) -> Self {
        let dock = if h >= 22 { 4 } else { 2 };
        let top_px = 2i32;
        let bot_px = ((h.saturating_sub(dock)) * 2).max(22) as i32;
        let h_px = (bot_px - top_px).max(20) as f32;
        let w_px = w.max(40) as f32;
        let scale = ((h as f32 / 24.0).min(w as f32 / 90.0)).clamp(1.0, 3.2);
        Self {
            w: w.max(40),
            h: h.max(16),
            top_px,
            bot_px,
            h_px,
            w_px,
            world_w: world_w.max(80.0),
            scale,
        }
    }

    pub fn from_canvas(canvas: &PixelCanvas, world_w: f32) -> Self {
        Self::from_dims(canvas.w, canvas.h, world_w)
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
    pub fn len_x(&self, dw: f32) -> i32 {
        ((dw / self.world_w) * self.w_px).round().max(1.0) as i32
    }

    #[inline]
    pub fn len_y(&self, dh: f32) -> i32 {
        ((dh / WORLD_H) * self.h_px).round().max(1.0) as i32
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

/// World-space particle system that stays proportional across all terminal sizes (`80×24`..`270×65`).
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
            items: Vec::with_capacity(140),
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
            if self.items.len() >= 180 {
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
            if self.items.len() >= 180 {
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

    pub fn render(&self, canvas: &mut PixelCanvas, st: &Stage, sx_off: i32, sy_off: i32) {
        let base_sz = (st.scale * 0.72).round().clamp(1.0, 2.0) as i32;
        for p in &self.items {
            let t = 1.0 - (p.ttl / p.max_ttl.max(0.001));
            let col = lerp_rgb(p.c0, p.c1, t);
            let sz = if p.big { (base_sz + 1).min(3) } else { base_sz };
            canvas.fill_rect_px(st.px_x(p.x) + sx_off, st.px_y(p.y) + sy_off, sz, sz, col);
        }
    }
}

/// Draws a crisp dashed pixel line (ideal for Katana ZERO laser telegraphs & targeting rails).
pub(crate) fn draw_dashed_line_px(
    canvas: &mut PixelCanvas,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    dash: i32,
    gap: i32,
    phase: i32,
    col: Rgb,
) {
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let dist = (dx * dx + dy * dy).sqrt();
    let steps = dist.ceil().clamp(1.0, 640.0) as i32;
    let cycle = (dash + gap).max(2);
    for i in 0..=steps {
        if ((i + phase).rem_euclid(cycle)) < dash {
            let t = i as f32 / steps as f32;
            let px = (x0 as f32 + dx * t).round() as i32;
            let py = (y0 as f32 + dy * t).round() as i32;
            canvas.set_px(px, py, col);
        }
    }
}

/// Subtle grounded ellipse drop shadow under standing characters or objects.
pub(crate) fn draw_ground_shadow(canvas: &mut PixelCanvas, cx: i32, ground_y: i32, rx: i32) {
    let rx = rx.max(2);
    let ry = (rx / 4).clamp(1, 2);
    canvas.fill_ellipse_px(cx, ground_y, rx, ry, rgb(8, 10, 16));
}

/// Draws calm low-luminance distant cityscape silhouettes (zero neon border clutter!).
pub(crate) fn draw_calm_skyline(
    canvas: &mut PixelCanvas,
    st: &Stage,
    scroll: f32,
    base_y: i32,
    layer_col: Rgb,
    win_col: Rgb,
    seed: u32,
    max_h_px: i32,
) {
    let b_w = (14.0 * st.scale).round().max(8.0) as i32;
    let shift = (scroll * st.scale) as i32;
    let first_idx = shift.div_euclid(b_w) - 1;
    let count = (canvas.pw as i32 / b_w) + 3;
    let win_step = (4.0 * st.scale).round().max(3.0) as i32;

    for i in 0..count {
        let idx = first_idx + i;
        let h_hash = ((idx.wrapping_mul(73856093) ^ (seed as i32).wrapping_mul(19349663)) as u32)
            .wrapping_mul(2654435761);
        let frac = 0.28 + ((h_hash & 0xFF) as f32 / 255.0) * 0.72;
        let bh = ((max_h_px as f32) * frac).round().max(6.0) as i32;
        let x0 = idx * b_w - shift;
        let y0 = (base_y - bh).max(st.top_px);
        let draw_h = (base_y - y0).max(0);
        if draw_h <= 0 {
            continue;
        }
        let gap = if (h_hash >> 8) % 5 == 0 { 2 } else { 1 };
        let bw_actual = (b_w - gap).max(4);
        canvas.fill_rect_px(x0, y0, bw_actual, draw_h, layer_col);

        // Occasional architectural rooftop antenna/spire (subtle, dark)
        if (h_hash >> 12) % 4 == 0 && y0 > st.top_px + 4 {
            let ax = x0 + bw_actual / 2;
            canvas.fill_rect_px(ax, y0 - 4, 1, 4, scale_rgb(layer_col, 1.15));
        }

        // Sparse calm low-contrast window lights
        let mut wy = y0 + 3;
        let mut row_i = 0u32;
        while wy + 1 < base_y - 2 {
            let mut wx = x0 + 2;
            let mut col_i = 0u32;
            while wx + 1 < x0 + bw_actual - 1 {
                let wh = h_hash.wrapping_add(row_i * 97 + col_i * 31);
                if wh % 7 == 0 {
                    canvas.set_px(wx, wy, win_col);
                }
                wx += win_step;
                col_i += 1;
            }
            wy += win_step;
            row_i += 1;
        }
    }
}

/// Computes calm screen-shake offset `(dx, dy)` in pixels.
#[inline]
pub(crate) fn shake_offset(shake: f32, t: f32, scale: f32) -> (i32, i32) {
    if shake <= 0.005 {
        return (0, 0);
    }
    let amp = (shake * 2.4 * scale).min(4.0);
    let dx = ((t * 58.0).sin() * amp).round() as i32;
    let dy = ((t * 47.0).cos() * amp * 0.7).round() as i32;
    (dx, dy)
}

/// Ensures every game factory returns `Box<dyn Game>`.
#[allow(dead_code)]
fn _assert_game_trait<T: Game>() {}
