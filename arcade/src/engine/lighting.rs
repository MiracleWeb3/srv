//! 3D vector math, real-time lighting, cast floor shadows, and material ASCII density ramps.

use crate::engine::{lerp_rgb, rgb, scale_rgb, unpack, Rgb};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    pub const UP: Self = Self { x: 0.0, y: 1.0, z: 0.0 };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            self.scale(1.0 / l)
        } else {
            Self::UP
        }
    }

    #[inline]
    pub fn rotate_y(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }

    #[inline]
    pub fn rotate_x(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }

    #[inline]
    pub fn rotate_z(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c, self.z)
    }
}

/// Curated ASCII luminance ramps tuned to the reference reel's tactile character density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MaterialRamp {
    /// Stone courtyard / tiles: `+ < > =` when lit, `- _ ~ :` in shadow (matching reel floor!).
    #[default]
    Stone,
    /// Cloaks, armor, Ronin hat & solid 3D point clouds: `; : = + s Z S # N W`
    Cloth,
    /// Gothic stone walls & glowing arches: `, : ; - = [ ] I H # 0 O`
    Masonry,
    /// Organic grass, trees & bushes: `. , ; ' ~ t f J F *`
    Foliage,
    /// Metallic blades, spaceships, guns, wheels: `. - = + x / \ # X M @`
    Metal,
    /// Glowing windows, flames, embers, lasers: `. : ~ + * x # 0 O @`
    Emissive,
    /// Casino felt / tabletop: `. · , : ; + = #`
    Felt,
    /// Abyssal ocean water & currents: `. , - ~ = < > *`
    Water,
}

impl MaterialRamp {
    pub const fn glyphs(self) -> &'static [u8] {
        match self {
            MaterialRamp::Stone => b".:-~_;;++<>==<<+#",
            MaterialRamp::Cloth => b".:;,-=+szSZN#HW@",
            MaterialRamp::Masonry => b".,:;-=[]I+H#N0O@",
            MaterialRamp::Foliage => b".,;'~tfJF*#",
            MaterialRamp::Metal => b".:-=+x/\\#XM@",
            MaterialRamp::Emissive => b".:~+*x#0O@",
            MaterialRamp::Felt => b".:,;-+=+#",
            MaterialRamp::Water => b".,-~=<>~*",
        }
    }

    pub const fn shadow_glyphs(self) -> &'static [u8] {
        match self {
            MaterialRamp::Stone => b"._-~:,;-",
            MaterialRamp::Felt => b"._-:,;",
            _ => b".:,;-~",
        }
    }

    #[inline]
    pub fn pick(self, brightness: f32, in_shadow: bool, hash_jitter: u32) -> u8 {
        let ramp = if in_shadow {
            self.shadow_glyphs()
        } else {
            self.glyphs()
        };
        let b = brightness.clamp(0.0, 1.0);
        // Subtle deterministic texture jitter avoids flat monotonous bands (matches reel's `+<>+` stone!).
        let jitter = ((hash_jitter & 3) as f32 - 1.5) * 0.045;
        let idx = (((b + jitter).clamp(0.0, 1.0)) * (ramp.len().saturating_sub(1) as f32)).round()
            as usize;
        ramp[idx.min(ramp.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    pub pos: Vec3,
    pub color: Rgb,
    pub radius: f32,
    pub intensity: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ShadowCaster {
    pub pos: Vec3,
    pub radius: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug)]
struct PreparedShadow {
    max_y: f32,
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    ax: f32,
    az: f32,
    abx: f32,
    abz: f32,
    inv_ab_sq: f32,
    radius: f32,
}

#[derive(Clone, Debug)]
pub struct LightRig {
    /// Direction *towards* the primary light source (normalized).
    pub key_dir: Vec3,
    pub key_color: Rgb,
    pub key_intensity: f32,
    pub ambient_color: Rgb,
    pub ambient_intensity: f32,
    /// Subtle warm-dark shadow tint applied to cast shadows on floor tiles (like the reel's `- _ ~` floor shadow).
    pub shadow_tint: Rgb,
    pub lights: Vec<PointLight>,
    pub shadows: Vec<ShadowCaster>,
    prepared_shadows: Vec<PreparedShadow>,
    prepared_key_dir: Vec3,
    prepared_count: usize,
}

impl Default for LightRig {
    fn default() -> Self {
        Self {
            // Left-front-top moonlight matching the reference reel (left side of Ronin brightly lit, right shadowed).
            key_dir: Vec3::new(-0.72, 0.58, 0.38).normalize(),
            key_color: rgb(228, 232, 246),
            key_intensity: 0.92,
            ambient_color: rgb(74, 82, 108),
            ambient_intensity: 0.24,
            shadow_tint: rgb(118, 72, 74),
            lights: Vec::with_capacity(16),
            shadows: Vec::with_capacity(24),
            prepared_shadows: Vec::with_capacity(24),
            prepared_key_dir: Vec3::ZERO,
            prepared_count: usize::MAX,
        }
    }
}

impl LightRig {
    pub fn clear_dynamic(&mut self) {
        self.lights.clear();
        self.shadows.clear();
        self.prepared_shadows.clear();
        self.prepared_count = 0;
        self.prepared_key_dir = self.key_dir;
    }

    pub fn release_scratch(&mut self) {
        self.lights = Vec::new();
        self.shadows = Vec::new();
        self.prepared_shadows = Vec::new();
        self.prepared_count = 0;
    }

    pub fn add_light(&mut self, light: PointLight) {
        if self.lights.len() < 24 && light.radius > 0.01 && light.intensity > 0.001 {
            self.lights.push(light);
        }
    }

    pub fn add_shadow(&mut self, caster: ShadowCaster) {
        if self.shadows.len() < 48 && caster.radius > 0.01 {
            self.shadows.push(caster);
            self.prepared_count = usize::MAX;
        }
    }

    /// Precomputes XZ AABB bounds and projection reciprocals for all active shadow casters.
    pub fn prepare(&mut self) {
        if self.prepared_count == self.shadows.len() && self.prepared_key_dir == self.key_dir {
            return;
        }
        self.prepared_shadows.clear();
        self.prepared_shadows.reserve(self.shadows.len());
        let sx_dir = -self.key_dir.x;
        let sz_dir = -self.key_dir.z;
        let ky = self.key_dir.y.max(0.25);
        for c in &self.shadows {
            let len = (c.height / ky).clamp(0.4, 6.0);
            let ax = c.pos.x;
            let az = c.pos.z;
            let abx = sx_dir * len;
            let abz = sz_dir * len;
            let bx = ax + abx;
            let bz = az + abz;
            let pad = c.radius;
            let ab_sq = (abx * abx + abz * abz).max(1e-5);
            self.prepared_shadows.push(PreparedShadow {
                max_y: c.pos.y + 0.35,
                min_x: ax.min(bx) - pad,
                max_x: ax.max(bx) + pad,
                min_z: az.min(bz) - pad,
                max_z: az.max(bz) + pad,
                ax,
                az,
                abx,
                abz,
                inv_ab_sq: 1.0 / ab_sq,
                radius: c.radius,
            });
        }
        self.prepared_key_dir = self.key_dir;
        self.prepared_count = self.shadows.len();
    }

    /// Computes `[0.0, 1.0]` shadow factor on ground plane `y <= caster.pos.y` opposite `key_dir`.
    #[inline]
    pub fn floor_shadow_factor(&self, world_pos: Vec3) -> f32 {
        if self.shadows.is_empty() {
            return 0.0;
        }
        if self.prepared_count == self.shadows.len() && self.prepared_key_dir == self.key_dir {
            let mut max_s = 0.0f32;
            for ps in &self.prepared_shadows {
                if world_pos.x < ps.min_x
                    || world_pos.x > ps.max_x
                    || world_pos.z < ps.min_z
                    || world_pos.z > ps.max_z
                    || world_pos.y > ps.max_y
                {
                    continue;
                }
                let t = (((world_pos.x - ps.ax) * ps.abx + (world_pos.z - ps.az) * ps.abz)
                    * ps.inv_ab_sq)
                    .clamp(0.0, 1.0);
                let dx = world_pos.x - (ps.ax + ps.abx * t);
                let dz = world_pos.z - (ps.az + ps.abz * t);
                let r = ps.radius * (1.0 - 0.35 * t);
                let d2 = dx * dx + dz * dz;
                let r2 = r * r;
                if d2 < r2 {
                    let s = (1.0 - (d2 / r2).sqrt()).clamp(0.0, 1.0);
                    if s > max_s {
                        max_s = s;
                    }
                }
            }
            return max_s;
        }
        // Fallback when called directly without `prepare()`.
        let sx_dir = -self.key_dir.x;
        let sz_dir = -self.key_dir.z;
        let ky = self.key_dir.y.max(0.25);
        let mut max_s = 0.0f32;
        for c in &self.shadows {
            if world_pos.y > c.pos.y + 0.35 {
                continue;
            }
            let len = (c.height / ky).clamp(0.4, 6.0);
            let ax = c.pos.x;
            let az = c.pos.z;
            let abx = sx_dir * len;
            let abz = sz_dir * len;
            let ab_sq = (abx * abx + abz * abz).max(1e-5);
            let t = (((world_pos.x - ax) * abx + (world_pos.z - az) * abz) / ab_sq).clamp(0.0, 1.0);
            let dx = world_pos.x - (ax + abx * t);
            let dz = world_pos.z - (az + abz * t);
            let r = c.radius * (1.0 - 0.35 * t);
            let d2 = dx * dx + dz * dz;
            let r2 = r * r;
            if d2 < r2 {
                let s = (1.0 - (d2 / r2).sqrt()).clamp(0.0, 1.0);
                if s > max_s {
                    max_s = s;
                }
            }
        }
        max_s
    }

    /// Evaluates shaded `(glyph_byte, rgb_color, luminance)` for any 3D surface point.
    pub fn shade_point(
        &self,
        pos: Vec3,
        normal: Vec3,
        base_color: Rgb,
        ramp: MaterialRamp,
        emissive: f32,
        receive_floor_shadow: bool,
        hash_seed: u32,
    ) -> (u8, Rgb, f32) {
        let shadow = if receive_floor_shadow {
            self.floor_shadow_factor(pos)
        } else {
            0.0
        };
        let n = if (normal.len_sq() - 1.0).abs() < 1e-4 {
            normal
        } else {
            normal.normalize()
        };
        let ndotl = n.dot(self.key_dir).max(0.0) * (1.0 - shadow * 0.82);

        let (br, bg, bb) = unpack(base_color);
        let (kr, kg, kb) = unpack(self.key_color);
        let (ar, ag, ab) = unpack(self.ambient_color);

        let mut lr = (ar as f32 * (1.0 / 255.0)) * self.ambient_intensity
            + (kr as f32 * (1.0 / 255.0)) * (ndotl * self.key_intensity)
            + emissive;
        let mut lg = (ag as f32 * (1.0 / 255.0)) * self.ambient_intensity
            + (kg as f32 * (1.0 / 255.0)) * (ndotl * self.key_intensity)
            + emissive;
        let mut lb = (ab as f32 * (1.0 / 255.0)) * self.ambient_intensity
            + (kb as f32 * (1.0 / 255.0)) * (ndotl * self.key_intensity)
            + emissive;

        for pl in &self.lights {
            let dx = pl.pos.x - pos.x;
            if dx.abs() >= pl.radius {
                continue;
            }
            let dz = pl.pos.z - pos.z;
            if dz.abs() >= pl.radius {
                continue;
            }
            let dy = pl.pos.y - pos.y;
            let dist_sq = dx * dx + dy * dy + dz * dz;
            let rad_sq = pl.radius * pl.radius;
            if dist_sq >= rad_sq {
                continue;
            }
            let dist = dist_sq.sqrt().max(0.05);
            let inv_dist = 1.0 / dist;
            let atten = (1.0 - dist / pl.radius).powi(2) * pl.intensity;
            let p_ndotl = ((n.x * dx + n.y * dy + n.z * dz) * inv_dist * 0.65 + 0.35).max(0.0);
            let contrib = atten * p_ndotl * (1.0 / 255.0);
            let (pr, pg, pb) = unpack(pl.color);
            lr += pr as f32 * contrib;
            lg += pg as f32 * contrib;
            lb += pb as f32 * contrib;
        }

        let mut out_r = (br as f32 * lr).clamp(0.0, 255.0);
        let mut out_g = (bg as f32 * lg).clamp(0.0, 255.0);
        let mut out_b = (bb as f32 * lb).clamp(0.0, 255.0);

        let mut color = rgb(out_r as u8, out_g as u8, out_b as u8);
        let in_shadow = shadow > 0.38 && emissive < 0.25;
        if in_shadow {
            color = lerp_rgb(color, scale_rgb(self.shadow_tint, 0.72), shadow * 0.65);
            let (sr, sg, sb) = unpack(color);
            out_r = sr as f32;
            out_g = sg as f32;
            out_b = sb as f32;
        }

        let lum = ((0.299 * out_r + 0.587 * out_g + 0.114 * out_b) / 255.0).clamp(0.0, 1.0);
        let ch = ramp.pick(lum, in_shadow, hash_seed);
        (ch, color, lum)
    }
}

#[inline]
pub fn clamp_ascii(ch: u8) -> u8 {
    if (32..=126).contains(&ch) {
        ch
    } else {
        b'#'
    }
}

#[inline]
pub fn fast_hash(a: i32, b: i32, c: i32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1)
        ^ (b as u32).wrapping_mul(0x85EB_CA77)
        ^ (c as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}
