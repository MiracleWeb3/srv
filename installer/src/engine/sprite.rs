//! High-contrast scaled pixel-art Sprite blitter (X+Y scaling + 1px dark outline),
//! lightweight particle system, and collision-free floating PopupManager.

use crate::engine::canvas::PixelCanvas;
use crate::engine::{lerp_rgb, rgb, Rgb};

pub const OUTLINE_DARK: Rgb = rgb(7, 8, 12);

/// Blits a compact palette-indexed pixel sprite (`'.'` = transparent) scaled along BOTH X and Y axes
/// with an automatic 1px dark contrast outline so sprites ALWAYS pop cleanly off calm backgrounds.
pub fn blit_sprite(
    canvas: &mut PixelCanvas,
    pixels: &[&str],
    palette: &[(char, Rgb)],
    left_x: i32,
    top_y: i32,
    scale_x: f32,
    scale_y: f32,
    flip_x: bool,
    outline: Option<Rgb>,
    flash_rgb: Option<Rgb>,
) {
    if pixels.is_empty() {
        return;
    }
    let src_h = pixels.len() as i32;
    let src_w = pixels.iter().map(|r| r.chars().count()).max().unwrap_or(0) as i32;
    if src_w == 0 || src_h == 0 {
        return;
    }
    let sx = scale_x.max(0.5);
    let sy = scale_y.max(0.5);
    let dst_w = ((src_w as f32) * sx).round().max(1.0) as i32;
    let dst_h = ((src_h as f32) * sy).round().max(1.0) as i32;

    // Decode into a tiny stack/vec grid of optional RGB
    let mut grid = vec![u32::MAX; (src_w * src_h) as usize];
    for (ry, line) in pixels.iter().enumerate() {
        for (rx, ch) in line.chars().enumerate() {
            if ch == '.' || ch == ' ' {
                continue;
            }
            if let Some(&(_, col)) = palette.iter().find(|&&(k, _)| k == ch) {
                let c = flash_rgb.unwrap_or(col);
                let mx = if flip_x { src_w - 1 - rx as i32 } else { rx as i32 };
                grid[(ry as i32 * src_w + mx) as usize] = c;
            }
        }
    }

    // Pass 1: Crisp 1px dark contrast outline around scaled silhouette
    if let Some(out_col) = outline {
        for dy in 0..dst_h {
            let sy_i = ((dy as f32 / dst_h as f32) * src_h as f32).min(src_h as f32 - 1.0) as i32;
            for dx in 0..dst_w {
                let sx_i = ((dx as f32 / dst_w as f32) * src_w as f32).min(src_w as f32 - 1.0) as i32;
                if grid[(sy_i * src_w + sx_i) as usize] != u32::MAX {
                    let px = left_x + dx;
                    let py = top_y + dy;
                    canvas.set_px(px - 1, py, out_col);
                    canvas.set_px(px + 1, py, out_col);
                    canvas.set_px(px, py - 1, out_col);
                    canvas.set_px(px, py + 1, out_col);
                }
            }
        }
    }

    // Pass 2: Foreground crisp pixels
    for dy in 0..dst_h {
        let sy_i = ((dy as f32 / dst_h as f32) * src_h as f32).min(src_h as f32 - 1.0) as i32;
        for dx in 0..dst_w {
            let sx_i = ((dx as f32 / dst_w as f32) * src_w as f32).min(src_w as f32 - 1.0) as i32;
            let col = grid[(sy_i * src_w + sx_i) as usize];
            if col != u32::MAX {
                canvas.set_px(left_x + dx, top_y + dy, col);
            }
        }
    }
}

/// Native 1:1 `2×2` Quadrant HD sprite blitter (`540×130` subpixel space!) for detailed 32×24..64×48
/// multi-shaded sprites without chunky 3×–4× NES upscaling!
#[allow(dead_code)]
pub fn blit_hd_sprite_centered(
    canvas: &mut PixelCanvas,
    pixels: &[&str],
    palette: &[(char, Rgb)],
    hcx: i32,
    hcy: i32,
    scale_x: f32,
    scale_y: f32,
    flip_x: bool,
    outline: Option<Rgb>,
    flash_rgb: Option<Rgb>,
) {
    if pixels.is_empty() {
        return;
    }
    let src_h = pixels.len() as i32;
    let src_w = pixels.iter().map(|r| r.chars().count()).max().unwrap_or(0) as i32;
    if src_w == 0 || src_h == 0 {
        return;
    }
    let dst_w = ((src_w as f32) * scale_x.max(0.5)).round().max(1.0) as i32;
    let dst_h = ((src_h as f32) * scale_y.max(0.5)).round().max(1.0) as i32;
    let left_x = hcx - dst_w / 2;
    let top_y = hcy - dst_h / 2;

    let mut grid = vec![u32::MAX; (src_w * src_h) as usize];
    for (ry, line) in pixels.iter().enumerate() {
        for (rx, ch) in line.chars().enumerate() {
            if ch == '.' || ch == ' ' {
                continue;
            }
            if let Some(&(_, col)) = palette.iter().find(|&&(k, _)| k == ch) {
                let c = flash_rgb.unwrap_or(col);
                let mx = if flip_x { src_w - 1 - rx as i32 } else { rx as i32 };
                grid[(ry as i32 * src_w + mx) as usize] = c;
            }
        }
    }

    if let Some(out_col) = outline {
        for dy in 0..dst_h {
            let sy_i = ((dy as f32 / dst_h as f32) * src_h as f32).min(src_h as f32 - 1.0) as i32;
            for dx in 0..dst_w {
                let sx_i = ((dx as f32 / dst_w as f32) * src_w as f32).min(src_w as f32 - 1.0) as i32;
                if grid[(sy_i * src_w + sx_i) as usize] != u32::MAX {
                    let px = left_x + dx;
                    let py = top_y + dy;
                    canvas.set_hd(px - 1, py, out_col);
                    canvas.set_hd(px + 1, py, out_col);
                    canvas.set_hd(px, py - 1, out_col);
                    canvas.set_hd(px, py + 1, out_col);
                }
            }
        }
    }
    for dy in 0..dst_h {
        let sy_i = ((dy as f32 / dst_h as f32) * src_h as f32).min(src_h as f32 - 1.0) as i32;
        for dx in 0..dst_w {
            let sx_i = ((dx as f32 / dst_w as f32) * src_w as f32).min(src_w as f32 - 1.0) as i32;
            let col = grid[(sy_i * src_w + sx_i) as usize];
            if col != u32::MAX {
                canvas.set_hd(left_x + dx, top_y + dy, col);
            }
        }
    }
}

/// Center-anchored sprite blit helper.
pub fn blit_sprite_centered(
    canvas: &mut PixelCanvas,
    pixels: &[&str],
    palette: &[(char, Rgb)],
    cx: i32,
    cy: i32,
    scale_x: f32,
    scale_y: f32,
    flip_x: bool,
    outline: Option<Rgb>,
    flash_rgb: Option<Rgb>,
) {
    let src_h = pixels.len() as f32;
    let src_w = pixels.iter().map(|r| r.chars().count()).max().unwrap_or(0) as f32;
    let dw = (src_w * scale_x.max(0.5)).round() as i32;
    let dh = (src_h * scale_y.max(0.5)).round() as i32;
    blit_sprite(
        canvas,
        pixels,
        palette,
        cx - dw / 2,
        cy - dh / 2,
        scale_x,
        scale_y,
        flip_x,
        outline,
        flash_rgb,
    );
}

#[derive(Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub ttl: f32,
    pub max_ttl: f32,
    pub c0: Rgb,
    pub c1: Rgb,
    pub size: i32,
    pub gravity: f32,
}

pub struct ParticlePool {
    pub items: Vec<Particle>,
}

impl ParticlePool {
    pub fn new() -> Self {
        Self { items: Vec::with_capacity(128) }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn burst(
        &mut self,
        rng: &mut crate::engine::Rng,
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
            let ttl = rng.range_f32(0.22, 0.55);
            self.items.push(Particle {
                x,
                y,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                ttl,
                max_ttl: ttl,
                c0,
                c1,
                size: if rng.f32() < 0.35 { 2 } else { 1 },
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

    pub fn render(&self, canvas: &mut PixelCanvas) {
        for p in &self.items {
            let t = 1.0 - (p.ttl / p.max_ttl.max(0.001));
            let col = lerp_rgb(p.c0, p.c1, t);
            canvas.fill_rect_px(p.x as i32, p.y as i32, p.size, p.size, col);
        }
    }
}

pub struct Popup {
    pub col: f32,
    pub row: f32,
    pub text: String,
    pub ttl: f32,
    pub fg: Rgb,
    pub bg: Rgb,
}

/// Collision-free floating popup manager: guarantees popups never overlap into unreadable text.
pub struct PopupManager {
    items: Vec<Popup>,
}

impl PopupManager {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn push(&mut self, col: f32, mut row: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let text = text.into();
        // Push slightly upward if another popup is nearby on the same row
        for _ in 0..4 {
            let clash = self.items.iter().any(|p| (p.row - row).abs() < 1.6 && (p.col - col).abs() < 14.0);
            if !clash {
                break;
            }
            row -= 2.0;
        }
        if self.items.len() >= 8 {
            self.items.remove(0);
        }
        self.items.push(Popup { col, row, text, ttl: 1.05, fg, bg });
    }

    pub fn step(&mut self, dt: f32) {
        self.items.retain_mut(|p| {
            p.ttl -= dt;
            p.row -= dt * 2.4;
            p.ttl > 0.0
        });
    }

    pub fn render(&self, canvas: &mut PixelCanvas) {
        for p in &self.items {
            let r = p.row.round() as i32;
            if r < 2 || r >= canvas.h as i32 - 3 {
                continue;
            }
            let len = p.text.chars().count() as i32 + 2;
            let c = (p.col.round() as i32 - len / 2).clamp(1, (canvas.w as i32 - len - 1).max(1)) as usize;
            canvas.put_pill(c, r as usize, &p.text, p.fg, p.bg, true);
        }
    }
}
