//! Procedural 3D ASCII point-cloud & surface generators with analytic outward normals.
//! Powers dense sub-pixel overlapping ASCII silhouettes matching the reference reel.

use crate::engine::lighting::{MaterialRamp, Vec3};
use crate::engine::scene::MeshPoint;
use crate::engine::{lerp_rgb, rgb, Rgb};
use std::f32::consts::TAU;

/// Generates a sculpted 3D Ronin samurai with unmistakable silhouette:
/// wide conical woven kasa hat, dark collar shadow, layered silver-ivory haori cloak,
/// crimson-obsidian obi waist sash, animated striding legs, and sleek diagonal katana.
pub fn mesh_ronin(anim_t: f32, slash_t: f32, cloak_col: Rgb, blade_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(520);
    let bob = (anim_t * 4.5).sin().abs() * 0.04;
    let stride = (anim_t * 6.5).sin() * 0.24;

    // 1. Wide conical woven kasa hat (iconic broad brim + crisp peaked crown!)
    let hat_y = 1.66 + bob;
    for ring in 0..5 {
        let rf = ring as f32 / 4.0;
        let r = 0.05 + rf * 0.66;
        let y = hat_y + (1.0 - rf).powf(1.15) * 0.30;
        let steps = (6 + ring * 4).max(6);
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * TAU + (ring as f32 * 0.28);
            let (s, c) = a.sin_cos();
            let normal = Vec3::new(c * 0.48, 0.87, s * 0.48).normalize();
            let col = if ring == 4 {
                rgb(248, 246, 236) // crisp bright woven brim rim
            } else {
                lerp_rgb(rgb(206, 208, 222), rgb(242, 242, 248), rf)
            };
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, y, s * r),
                normal,
                color: col,
                ramp: MaterialRamp::Cloth,
                emissive: if ring == 4 { 0.20 } else { 0.08 },
                scale_mul: 0.74,
                glyph_override: None,
            });
        }
    }

    // 2. Dark shadow beneath hat / hooded face (clean contrast break separating hat & shoulders!)
    for i in 0..8 {
        let a = (i as f32 / 8.0) * TAU;
        let (s, c) = a.sin_cos();
        pts.push(MeshPoint {
            pos: Vec3::new(c * 0.19, 1.48 + bob, s * 0.19),
            normal: Vec3::new(c, 0.0, s).normalize(),
            color: rgb(62, 66, 86),
            ramp: MaterialRamp::Cloth,
            emissive: 0.02,
            scale_mul: 0.68,
            glyph_override: None,
        });
    }

    // 3. Broad layered haori robe / cloak + crimson-obsidian obi waist sash
    for layer in 0..10 {
        let t = layer as f32 / 9.0; // 0 = lower hakama hem, 1 = broad shoulders
        let y = 0.24 + t * 1.20 + bob;
        // Distinct warrior hourglass silhouette: flared hakama, cinched obi waist, broad shoulders!
        let r = if t > 0.72 {
            0.34 + (t - 0.72) * 0.22 // shoulders
        } else if t > 0.42 {
            0.25 + (t - 0.42) * 0.18 // waist / chest
        } else {
            0.38 - t * 0.26 + (t * 6.0 + anim_t * 3.0).sin() * 0.02 // flowing skirt hem
        };
        let is_obi = (0.43..=0.56).contains(&t);
        let steps = 10;
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * TAU;
            let (s, c) = a.sin_cos();
            let normal = Vec3::new(c, 0.16, s).normalize();
            let fold = ((a * 3.0 + t * 2.5).sin() * 0.5 + 0.5) * 0.14;
            let col = if is_obi {
                rgb(184, 54, 68) // unmistakable crimson samurai sash!
            } else {
                lerp_rgb(cloak_col, rgb(246, 248, 255), fold)
            };
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, y, s * r),
                normal,
                color: col,
                ramp: MaterialRamp::Cloth,
                emissive: if is_obi { 0.18 } else { 0.06 },
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }

    // 4. Striding warrior legs below hakama hem
    for (side, phase) in [(-0.15f32, stride), (0.15, -stride)] {
        for k in 0..4 {
            let kt = k as f32 / 3.0;
            pts.push(MeshPoint {
                pos: Vec3::new(side, 0.28 - kt * 0.26, phase * kt),
                normal: Vec3::new(side.signum() * 0.4, 0.3, 0.85).normalize(),
                color: rgb(118, 126, 152),
                ramp: MaterialRamp::Cloth,
                emissive: 0.04,
                scale_mul: 0.74,
                glyph_override: None,
            });
        }
    }

    // 5. Sleek diagonal gleaming katana (angled naturally down-forward in stance, sweeping in slash!)
    let (dir, hilt) = if slash_t > 0.02 {
        let swing = -1.45 + (1.0 - slash_t) * 2.9;
        (
            Vec3::new(swing.cos() * 0.92, 0.12 + (slash_t - 0.5) * 0.4, swing.sin() * 0.85).normalize(),
            Vec3::new(0.28, 1.02 + bob, 0.18),
        )
    } else {
        // Diagonal samurai low-ready chudan/gedan guard — crisp readable blade silhouette!
        (
            Vec3::new(0.76, -0.52 + (anim_t * 2.0).sin() * 0.04, 0.38).normalize(),
            Vec3::new(0.24, 1.04 + bob, 0.18),
        )
    };
    for seg in 0..16 {
        let st = seg as f32 / 15.0;
        let p = hilt.add(dir.scale(st * 1.48));
        let is_hilt = seg < 3;
        let glyph = if is_hilt {
            b'+'
        } else if seg == 15 {
            b'*'
        } else if slash_t > 0.02 {
            b'/'
        } else {
            b'\\'
        };
        pts.push(MeshPoint {
            pos: p,
            normal: Vec3::UP,
            color: if is_hilt {
                rgb(228, 158, 72)
            } else {
                lerp_rgb(blade_col, rgb(255, 250, 232), st * 0.72)
            },
            ramp: MaterialRamp::Emissive,
            emissive: if is_hilt { 0.45 } else { 0.92 },
            scale_mul: if seg == 15 { 0.92 } else { 0.76 },
            glyph_override: Some(glyph),
        });
    }

    pts
}

/// Glowing slash arc ribbon emitted during active katana swing.
pub fn mesh_katana_arc(slash_t: f32, color: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(96);
    if slash_t <= 0.01 {
        return pts;
    }
    for i in 0..32 {
        let f = i as f32 / 31.0;
        let a = -1.6 + f * 3.1;
        for r_idx in 0..3 {
            let r = 1.15 + r_idx as f32 * 0.28;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, 0.92 + (f - 0.5) * 0.45, s * r),
                normal: Vec3::UP,
                color: lerp_rgb(color, rgb(255, 250, 230), (1.0 - r_idx as f32 * 0.3) * slash_t),
                ramp: MaterialRamp::Emissive,
                emissive: 0.95 * slash_t,
                scale_mul: 0.85,
                glyph_override: Some(if r_idx == 1 { b'*' } else { b'/' }),
            });
        }
    }
    pts
}

/// Swaying 3D organic foliage tree matching frame_13 (turquoise/mint leaves with `f t J F *` glyphs).
pub fn mesh_tree(anim_t: f32, leaf_col: Rgb, trunk_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(240);
    let sway = (anim_t * 1.4).sin() * 0.08;
    // Trunk
    for y_i in 0..8 {
        let y = y_i as f32 * 0.24;
        for a_i in 0..6 {
            let a = (a_i as f32 / 6.0) * TAU;
            let (s, c) = a.sin_cos();
            let r = 0.22 * (1.0 - y_i as f32 * 0.04);
            pts.push(MeshPoint {
                pos: Vec3::new(c * r + sway * (y * 0.2), y, s * r),
                normal: Vec3::new(c, 0.1, s).normalize(),
                color: trunk_col,
                ramp: MaterialRamp::Masonry,
                emissive: 0.0,
                scale_mul: 0.82,
                glyph_override: None,
            });
        }
    }
    // Spherical clustered crown
    for i in 0..170 {
        // Golden spiral sphere sampling
        let fi = i as f32 + 0.5;
        let phi = (1.0 - 2.0 * fi / 170.0).acos();
        let theta = 2.399_963_2 * fi;
        let jitter = 0.82 + ((i * 37) % 19) as f32 * 0.018;
        let r = 1.15 * jitter;
        let x = phi.sin() * theta.cos() * r + sway;
        let y = 2.25 + phi.cos() * r * 0.88;
        let z = phi.sin() * theta.sin() * r;
        let n = Vec3::new(x, y - 2.25, z).normalize();
        pts.push(MeshPoint {
            pos: Vec3::new(x, y, z),
            normal: n,
            color: lerp_rgb(leaf_col, rgb(210, 250, 232), (n.y * 0.5 + 0.5) * 0.45),
            ramp: MaterialRamp::Foliage,
            emissive: 0.06,
            scale_mul: 0.78,
            glyph_override: None,
        });
    }
    pts
}

/// Procedural 3D unit cube / crate / geometry-dash block sampled on all 6 faces.
pub fn mesh_box(sx: f32, sy: f32, sz: f32, steps: usize, color: Rgb, ramp: MaterialRamp, emissive: f32) -> Vec<MeshPoint> {
    let n = steps.clamp(2, 10);
    let mut pts = Vec::with_capacity(6 * n * n);
    let hx = sx * 0.5;
    let hy = sy * 0.5;
    let hz = sz * 0.5;
    for face in 0..6 {
        for iu in 0..n {
            for iv in 0..n {
                let u = (iu as f32 / (n - 1) as f32) * 2.0 - 1.0;
                let v = (iv as f32 / (n - 1) as f32) * 2.0 - 1.0;
                let (pos, normal) = match face {
                    0 => (Vec3::new(u * hx, hy, v * hz), Vec3::new(0.0, 1.0, 0.0)),
                    1 => (Vec3::new(u * hx, -hy, v * hz), Vec3::new(0.0, -1.0, 0.0)),
                    2 => (Vec3::new(hx, u * hy, v * hz), Vec3::new(1.0, 0.0, 0.0)),
                    3 => (Vec3::new(-hx, u * hy, v * hz), Vec3::new(-1.0, 0.0, 0.0)),
                    4 => (Vec3::new(u * hx, v * hy, hz), Vec3::new(0.0, 0.0, 1.0)),
                    _ => (Vec3::new(u * hx, v * hy, -hz), Vec3::new(0.0, 0.0, -1.0)),
                };
                pts.push(MeshPoint {
                    pos,
                    normal,
                    color,
                    ramp,
                    emissive,
                    scale_mul: 0.78,
                    glyph_override: None,
                });
            }
        }
    }
    pts
}

/// Golden-spiral 3D sphere (planets, bombs, jellyfish domes, plinko balls, cells, orbs).
pub fn mesh_sphere(radius: f32, count: usize, color: Rgb, ramp: MaterialRamp, emissive: f32) -> Vec<MeshPoint> {
    let n = count.clamp(16, 400);
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let fi = i as f32 + 0.5;
        let phi = (1.0 - 2.0 * fi / n as f32).acos();
        let theta = 2.399_963_2 * fi;
        let nx = phi.sin() * theta.cos();
        let ny = phi.cos();
        let nz = phi.sin() * theta.sin();
        pts.push(MeshPoint {
            pos: Vec3::new(nx * radius, ny * radius, nz * radius),
            normal: Vec3::new(nx, ny, nz),
            color,
            ramp,
            emissive,
            scale_mul: 0.76,
            glyph_override: None,
        });
    }
    pts
}

/// Volumetric 3D shaded die with glowing pips for Craps, Farkle, Liar's Dice, Sic Bo!
pub fn mesh_die(face: u8, rx: f32, ry: f32, rz: f32, body_col: Rgb, pip_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = mesh_box(0.85, 0.85, 0.85, 5, body_col, MaterialRamp::Cloth, 0.12);
    // Add crisp top-face pips matching `face` (1..=6)
    let pips: &[(f32, f32)] = match face.clamp(1, 6) {
        1 => &[(0.0, 0.0)],
        2 => &[(-0.22, -0.22), (0.22, 0.22)],
        3 => &[(-0.22, -0.22), (0.0, 0.0), (0.22, 0.22)],
        4 => &[(-0.22, -0.22), (0.22, -0.22), (-0.22, 0.22), (0.22, 0.22)],
        5 => &[(-0.22, -0.22), (0.22, -0.22), (0.0, 0.0), (-0.22, 0.22), (0.22, 0.22)],
        _ => &[
            (-0.22, -0.24),
            (0.22, -0.24),
            (-0.22, 0.0),
            (0.22, 0.0),
            (-0.22, 0.24),
            (0.22, 0.24),
        ],
    };
    for &(px, pz) in pips {
        pts.push(MeshPoint {
            pos: Vec3::new(px, 0.46, pz),
            normal: Vec3::UP,
            color: pip_col,
            ramp: MaterialRamp::Emissive,
            emissive: 0.9,
            scale_mul: 0.95,
            glyph_override: Some(b'@'),
        });
    }
    for p in &mut pts {
        p.pos = p.pos.rotate_x(rx).rotate_y(ry).rotate_z(rz);
        p.normal = p.normal.rotate_x(rx).rotate_y(ry).rotate_z(rz);
    }
    pts
}

/// Spinning 3D ASCII roulette / prize wheel with glowing rim, pockets, and orbiting ivory ball!
pub fn mesh_roulette_wheel(wheel_angle: f32, ball_angle: f32, ball_radius: f32, radius: f32) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(420);
    // Outer wooden bowl rim
    for i in 0..48 {
        let a = (i as f32 / 48.0) * TAU;
        let (s, c) = a.sin_cos();
        for h in 0..3 {
            pts.push(MeshPoint {
                pos: Vec3::new(c * radius, 0.18 + h as f32 * 0.14, s * radius),
                normal: Vec3::new(c * 0.7, 0.7, s * 0.7).normalize(),
                color: rgb(168, 114, 72),
                ramp: MaterialRamp::Masonry,
                emissive: 0.08,
                scale_mul: 0.82,
                glyph_override: None,
            });
        }
    }
    // 37 rotating pockets (green 0, alternating crimson & dark obsidian)
    for slot in 0..37 {
        let a = wheel_angle + (slot as f32 / 37.0) * TAU;
        let (s, c) = a.sin_cos();
        let col = if slot == 0 {
            rgb(84, 214, 134)
        } else if slot % 2 == 1 {
            rgb(224, 76, 86)
        } else {
            rgb(112, 120, 146)
        };
        for r_step in 0..3 {
            let rr = radius * (0.50 + r_step as f32 * 0.13);
            pts.push(MeshPoint {
                pos: Vec3::new(c * rr, 0.16, s * rr),
                normal: Vec3::UP,
                color: col,
                ramp: MaterialRamp::Emissive,
                emissive: 0.35,
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // Center golden turret cone
    for ring in 0..4 {
        let rr = radius * (0.24 - ring as f32 * 0.06);
        let steps = (14 - ring * 2).max(6);
        for i in 0..steps {
            let a = wheel_angle * 1.2 + (i as f32 / steps as f32) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * rr, 0.25 + ring as f32 * 0.14, s * rr),
                normal: Vec3::new(c * 0.5, 0.85, s * 0.5).normalize(),
                color: rgb(244, 206, 112),
                ramp: MaterialRamp::Metal,
                emissive: 0.42,
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // Orbiting bright ivory ball
    let (bs, bc) = ball_angle.sin_cos();
    pts.push(MeshPoint {
        pos: Vec3::new(bc * ball_radius, 0.34, bs * ball_radius),
        normal: Vec3::UP,
        color: rgb(255, 252, 240),
        ramp: MaterialRamp::Emissive,
        emissive: 1.0,
        scale_mul: 1.15,
        glyph_override: Some(b'O'),
    });
    pts
}

/// Stacked 3D casino chip cylinder.
pub fn mesh_chip_stack(count: usize, color: Rgb) -> Vec<MeshPoint> {
    let layers = count.clamp(1, 10);
    let mut pts = Vec::with_capacity(layers * 10);
    for l in 0..layers {
        let y = 0.05 + l as f32 * 0.10;
        for i in 0..8 {
            let a = (i as f32 / 8.0) * TAU;
            let (s, c) = a.sin_cos();
            let stripe = i % 2 == 0;
            pts.push(MeshPoint {
                pos: Vec3::new(c * 0.34, y, s * 0.34),
                normal: Vec3::new(c, 0.45, s).normalize(),
                color: if stripe { color } else { rgb(242, 238, 224) },
                ramp: MaterialRamp::Metal,
                emissive: 0.18,
                scale_mul: 0.72,
                glyph_override: None,
            });
        }
    }
    pts
}

/// Volumetric 3D ascending rocket with glowing exhaust flame (Crash Ascent).
pub fn mesh_rocket(flame_t: f32, hull_col: Rgb, accent_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(220);
    // Cylindrical body + pointed nosecone
    for layer in 0..14 {
        let t = layer as f32 / 13.0;
        let r = if t > 0.65 {
            0.34 * (1.0 - (t - 0.65) / 0.35).max(0.04)
        } else {
            0.34
        };
        let y = -0.8 + t * 2.1;
        let steps = if t > 0.85 { 6 } else { 12 };
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, y, s * r),
                normal: Vec3::new(c, 0.25, s).normalize(),
                color: if t > 0.68 { accent_col } else { hull_col },
                ramp: MaterialRamp::Metal,
                emissive: if t > 0.68 { 0.35 } else { 0.12 },
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // 3 swept fins
    for fin in 0..3 {
        let a = (fin as f32 / 3.0) * TAU;
        let (s, c) = a.sin_cos();
        for k in 0..5 {
            let kt = k as f32 / 4.0;
            pts.push(MeshPoint {
                pos: Vec3::new(c * (0.36 + kt * 0.42), -0.45 - kt * 0.42, s * (0.36 + kt * 0.42)),
                normal: Vec3::new(c, 0.2, s).normalize(),
                color: accent_col,
                ramp: MaterialRamp::Metal,
                emissive: 0.25,
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // Flickering incandescent exhaust plume
    for k in 0..18 {
        let kt = k as f32 / 17.0;
        let spread = (1.0 - kt) * 0.28 * (0.8 + 0.3 * (flame_t * 18.0 + k as f32).sin());
        let a = flame_t * 12.0 + k as f32 * 2.1;
        pts.push(MeshPoint {
            pos: Vec3::new(a.cos() * spread, -0.95 - kt * 1.15, a.sin() * spread),
            normal: Vec3::UP,
            color: lerp_rgb(rgb(255, 244, 180), rgb(246, 98, 56), kt),
            ramp: MaterialRamp::Emissive,
            emissive: 1.0 - kt * 0.4,
            scale_mul: (0.95 - kt * 0.35).max(0.4),
            glyph_override: Some(if kt < 0.4 { b'*' } else { b':' }),
        });
    }
    pts
}

/// 3D volumetric starfighter (Space Blaster / Geometry Dash ship / Polarity).
pub fn mesh_starfighter(bank: f32, hull_col: Rgb, glow_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(140);
    // Central fuselage
    for z_i in 0..12 {
        let t = z_i as f32 / 11.0;
        let z = -0.9 + t * 1.9;
        let r = 0.24 * (1.0 - (t - 0.35).abs() * 1.1).max(0.06);
        for a_i in 0..8 {
            let a = (a_i as f32 / 8.0) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, s * r * 0.65, z).rotate_z(bank),
                normal: Vec3::new(c, s, 0.2).normalize().rotate_z(bank),
                color: hull_col,
                ramp: MaterialRamp::Metal,
                emissive: 0.18,
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // Swept wings + glowing wingtips
    for side in [-1.0f32, 1.0] {
        for w in 1..8 {
            let wt = w as f32 / 7.0;
            let x = side * (0.24 + wt * 0.92);
            let z = 0.15 - wt * 0.75;
            pts.push(MeshPoint {
                pos: Vec3::new(x, 0.0, z).rotate_z(bank),
                normal: Vec3::UP.rotate_z(bank),
                color: if w == 7 { glow_col } else { hull_col },
                ramp: if w == 7 { MaterialRamp::Emissive } else { MaterialRamp::Metal },
                emissive: if w == 7 { 0.85 } else { 0.15 },
                scale_mul: 0.8,
                glyph_override: None,
            });
        }
    }
    pts
}

/// 3D deep-sea glowing bathysphere (Depth 000).
pub fn mesh_bathysphere(anim_t: f32, hull_col: Rgb, lamp_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = mesh_sphere(0.68, 120, hull_col, MaterialRamp::Metal, 0.12);
    // Glowing viewport dome facing front (+X)
    for i in 0..18 {
        let a = (i as f32 / 18.0) * TAU;
        let r = if i < 6 { 0.12 } else { 0.24 };
        pts.push(MeshPoint {
            pos: Vec3::new(0.64, a.sin() * r, a.cos() * r),
            normal: Vec3::new(1.0, 0.0, 0.0),
            color: lamp_col,
            ramp: MaterialRamp::Emissive,
            emissive: 0.92,
            scale_mul: 0.84,
            glyph_override: Some(b'0'),
        });
    }
    // Top conning hatch + spinning rear propeller
    for k in 0..8 {
        let a = anim_t * 14.0 + (k as f32 / 8.0) * TAU;
        pts.push(MeshPoint {
            pos: Vec3::new(-0.78, a.sin() * 0.26, a.cos() * 0.26),
            normal: Vec3::new(-1.0, 0.0, 0.0),
            color: rgb(180, 210, 232),
            ramp: MaterialRamp::Metal,
            emissive: 0.25,
            scale_mul: 0.72,
            glyph_override: None,
        });
    }
    pts
}

/// Bioluminescent 3D jellyfish (Depth 000).
pub fn mesh_jellyfish(anim_t: f32, color: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(110);
    let pulse = 1.0 + (anim_t * 3.5).sin() * 0.14;
    for ring in 0..6 {
        let rf = ring as f32 / 5.0;
        let r = (0.1 + rf * 0.45) * pulse;
        let y = (1.0 - rf * rf) * 0.42;
        let steps = 8 + ring * 3;
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, y, s * r),
                normal: Vec3::new(c * 0.5, 0.85, s * 0.5).normalize(),
                color,
                ramp: MaterialRamp::Emissive,
                emissive: 0.72,
                scale_mul: 0.75,
                glyph_override: None,
            });
        }
    }
    // Trailing tentacles
    for tent in 0..5 {
        let a = (tent as f32 / 5.0) * TAU;
        let (s, c) = a.sin_cos();
        for seg in 1..8 {
            let wave = (anim_t * 4.0 + seg as f32 * 0.7 + tent as f32).sin() * 0.09;
            pts.push(MeshPoint {
                pos: Vec3::new(c * 0.26 + wave, -(seg as f32) * 0.14, s * 0.26),
                normal: Vec3::UP,
                color: lerp_rgb(color, rgb(220, 240, 255), 0.25),
                ramp: MaterialRamp::Foliage,
                emissive: 0.55,
                scale_mul: 0.65,
                glyph_override: Some(b'~'),
            });
        }
    }
    pts
}

/// Volumetric 3D shotgun for TTY Buckshot Roulette.
pub fn mesh_shotgun(recoil: f32, metal_col: Rgb, wood_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(140);
    let rx = -recoil * 0.35;
    // Double barrel
    for seg in 0..22 {
        let x = -0.2 + seg as f32 * 0.11 + rx;
        for b in [-0.06f32, 0.06] {
            pts.push(MeshPoint {
                pos: Vec3::new(x, 0.28, b),
                normal: Vec3::UP,
                color: metal_col,
                ramp: MaterialRamp::Metal,
                emissive: if seg > 19 && recoil > 0.2 { 0.95 } else { 0.12 },
                scale_mul: 0.82,
                glyph_override: None,
            });
        }
    }
    // Wooden stock & pump grip
    for seg in 0..12 {
        let x = -1.25 + seg as f32 * 0.10 + rx;
        let y = 0.08 + (seg as f32 / 11.0) * 0.18;
        for z in [-0.08f32, 0.0, 0.08] {
            pts.push(MeshPoint {
                pos: Vec3::new(x, y, z),
                normal: Vec3::new(0.0, 0.8, z * 4.0).normalize(),
                color: wood_col,
                ramp: MaterialRamp::Masonry,
                emissive: 0.05,
                scale_mul: 0.82,
                glyph_override: None,
            });
        }
    }
    pts
}

/// Compact 3D humanoid / runner / gladiator silhouette.
pub fn mesh_humanoid(anim_t: f32, body_col: Rgb, accent_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(130);
    let stride = (anim_t * 10.0).sin() * 0.26;
    // Head
    for p in mesh_sphere(0.22, 24, accent_col, MaterialRamp::Cloth, 0.25) {
        pts.push(MeshPoint {
            pos: p.pos.add(Vec3::new(0.0, 1.48, 0.0)),
            ..p
        });
    }
    // Torso
    for layer in 0..8 {
        let y = 0.65 + layer as f32 * 0.09;
        for i in 0..8 {
            let a = (i as f32 / 8.0) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * 0.24, y, s * 0.18),
                normal: Vec3::new(c, 0.1, s).normalize(),
                color: body_col,
                ramp: MaterialRamp::Cloth,
                emissive: 0.06,
                scale_mul: 0.78,
                glyph_override: None,
            });
        }
    }
    // Animated legs
    for (side, phase) in [(-0.14f32, stride), (0.14, -stride)] {
        for k in 0..6 {
            let kt = k as f32 / 5.0;
            pts.push(MeshPoint {
                pos: Vec3::new(side + phase * kt, 0.62 - kt * 0.58, 0.0),
                normal: Vec3::UP,
                color: body_col,
                ramp: MaterialRamp::Cloth,
                emissive: 0.05,
                scale_mul: 0.76,
                glyph_override: None,
            });
        }
    }
    pts
}

/// Compact 3D hover drone / sentinel node with glowing eye.
pub fn mesh_drone(anim_t: f32, body_col: Rgb, eye_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = mesh_sphere(0.36, 48, body_col, MaterialRamp::Metal, 0.16);
    let hover = (anim_t * 5.0).sin() * 0.08;
    for p in &mut pts {
        p.pos.y += hover;
    }
    pts.push(MeshPoint {
        pos: Vec3::new(0.38, hover, 0.0),
        normal: Vec3::new(1.0, 0.0, 0.0),
        color: eye_col,
        ramp: MaterialRamp::Emissive,
        emissive: 1.0,
        scale_mul: 1.05,
        glyph_override: Some(b'*'),
    });
    pts
}
