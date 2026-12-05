//! 3D ASCII particle & ember pool (sparks, slash flares, drifting ash, bubbles, coin bursts).

use crate::engine::lighting::Vec3;
use crate::engine::scene::{AsciiScene, GlyphInstance};
use crate::engine::{rgb, Rgb, Rng};

#[derive(Clone, Copy, Debug)]
pub struct Particle3D {
    pub pos: Vec3,
    pub vel: Vec3,
    pub gravity: f32,
    pub life: f32,
    pub max_life: f32,
    pub color: Rgb,
    pub ch: u8,
    pub scale: f32,
    pub glow: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ParticlePool3D {
    pub items: Vec<Particle3D>,
}

impl ParticlePool3D {
    pub fn new() -> Self {
        Self {
            items: Vec::with_capacity(256),
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn spawn(&mut self, p: Particle3D) {
        if self.items.len() >= 384 {
            self.items.swap_remove(0);
        }
        self.items.push(p);
    }

    pub fn spawn_sparks(&mut self, rng: &mut Rng, origin: Vec3, count: usize, color: Rgb) {
        const SPARK_CHARS: &[u8] = b"*+x.:~";
        for _ in 0..count {
            let vx = rng.range_f32(-3.2, 3.2);
            let vy = rng.range_f32(1.2, 4.4);
            let vz = rng.range_f32(-3.2, 3.2);
            let ch = SPARK_CHARS[rng.range_usize(0, SPARK_CHARS.len())];
            let max_life = rng.range_f32(0.28, 0.85);
            self.spawn(Particle3D {
                pos: origin,
                vel: Vec3::new(vx, vy, vz),
                gravity: -6.8,
                life: max_life,
                max_life,
                color,
                ch,
                scale: rng.range_f32(0.75, 1.25),
                glow: true,
            });
        }
    }

    pub fn spawn_embers(&mut self, rng: &mut Rng, center: Vec3, spread_xz: f32, count: usize) {
        const EMBER_CHARS: &[u8] = b"*+.'";
        for _ in 0..count {
            let max_life = rng.range_f32(1.4, 3.4);
            self.spawn(Particle3D {
                pos: Vec3::new(
                    center.x + rng.range_f32(-spread_xz, spread_xz),
                    center.y + rng.range_f32(0.1, 1.2),
                    center.z + rng.range_f32(-spread_xz, spread_xz),
                ),
                vel: Vec3::new(
                    rng.range_f32(-0.35, 0.35),
                    rng.range_f32(0.25, 0.85),
                    rng.range_f32(-0.35, 0.35),
                ),
                gravity: 0.0,
                life: max_life,
                max_life,
                color: if rng.f32() < 0.6 {
                    rgb(252, 186, 78)
                } else {
                    rgb(244, 128, 66)
                },
                ch: EMBER_CHARS[rng.range_usize(0, EMBER_CHARS.len())],
                scale: rng.range_f32(0.65, 1.05),
                glow: true,
            });
        }
    }

    pub fn step(&mut self, dt: f32) {
        let mut i = 0;
        while i < self.items.len() {
            let p = &mut self.items[i];
            p.life -= dt;
            if p.life <= 0.0 {
                self.items.swap_remove(i);
                continue;
            }
            p.vel.y += p.gravity * dt;
            p.pos = p.pos.add(p.vel.scale(dt));
            if p.pos.y < 0.02 && p.gravity < 0.0 {
                p.pos.y = 0.02;
                p.vel.y = -p.vel.y * 0.35;
                p.vel.x *= 0.7;
                p.vel.z *= 0.7;
            }
            i += 1;
        }
    }

    pub fn render(&self, scene: &mut AsciiScene) {
        let unit = scene.camera.effective_unit_px(scene.view_w, scene.view_h);
        for p in &self.items {
            let t = (p.life / p.max_life.max(0.01)).clamp(0.0, 1.0);
            let (sx, sy, depth) = scene.camera.project(p.pos, scene.view_w, scene.view_h);
            let px = (unit * 0.42 * p.scale).clamp(5.0, 32.0);
            if p.glow && t > 0.35 {
                scene.emit_glow(crate::engine::scene::GlowQuad {
                    sx,
                    sy,
                    radius_px: px * 1.9,
                    color: p.color,
                    alpha: 0.16 * t,
                });
            }
            scene.emit_glyph(GlyphInstance {
                sx,
                sy,
                depth: depth + 0.05,
                scale: px,
                rotation: 0.0,
                ch: p.ch,
                color: p.color,
                alpha: (t * 255.0) as u8,
            });
        }
    }
}
