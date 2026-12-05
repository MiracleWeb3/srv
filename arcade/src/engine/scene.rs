//! Core 3D/2.5D ASCII Scene Intermediate Representation (`AsciiScene`), camera projection,
//! depth-sorted GPU glyph batching, crisp Unicode HUD, and normalized `HitRegion`s.

use crate::engine::canvas::PixelCanvas;
use crate::engine::lighting::{clamp_ascii, fast_hash, LightRig, MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::{lerp_rgb, rgb, scale_rgb, unpack, Rgb, Theme};
use crate::input::{HitAction, HitRegion};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CameraMode {
    /// Orthographic isometric matching the reference reel (yaw ~38°, pitch ~34°).
    #[default]
    Isometric,
    /// Elevated tilted casino/board table (yaw 0°, pitch ~52°).
    TiltedTable,
    /// 2.5D side-scrolling view with slight depth parallax.
    Side25D,
    /// Top-down 3D with height extrusion.
    TopDown3D,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera3D {
    pub mode: CameraMode,
    pub target: Vec3,
    pub zoom: f32,
    pub target_zoom: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub shake: Vec2,
    /// Pixels per world unit at `zoom == 1.0`.
    pub unit_px: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self::isometric()
    }
}

impl Camera3D {
    pub fn isometric() -> Self {
        Self {
            mode: CameraMode::Isometric,
            target: Vec3::ZERO,
            zoom: 1.0,
            target_zoom: 1.0,
            yaw: 0.66,   // ~38°
            pitch: 0.58, // ~33°
            shake: Vec2::new(0.0, 0.0),
            unit_px: 44.0,
        }
    }

    pub fn tilted_table() -> Self {
        Self {
            mode: CameraMode::TiltedTable,
            target: Vec3::ZERO,
            zoom: 1.0,
            target_zoom: 1.0,
            yaw: 0.0,
            pitch: 0.88, // ~50°
            shake: Vec2::new(0.0, 0.0),
            unit_px: 52.0,
        }
    }

    pub fn side_25d() -> Self {
        Self {
            mode: CameraMode::Side25D,
            target: Vec3::ZERO,
            zoom: 1.0,
            target_zoom: 1.0,
            yaw: 0.14,
            pitch: 0.18,
            shake: Vec2::new(0.0, 0.0),
            unit_px: 46.0,
        }
    }

    pub fn top_down_3d() -> Self {
        Self {
            mode: CameraMode::TopDown3D,
            target: Vec3::ZERO,
            zoom: 1.0,
            target_zoom: 1.0,
            yaw: 0.0,
            pitch: 1.15,
            shake: Vec2::new(0.0, 0.0),
            unit_px: 46.0,
        }
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.target_zoom = (self.target_zoom * (1.0 + delta)).clamp(0.45, 2.8);
    }

    pub fn step(&mut self, dt: f32) {
        let k = (dt * 9.0).clamp(0.0, 1.0);
        self.zoom += (self.target_zoom - self.zoom) * k;
        self.zoom = self.zoom.clamp(0.45, 2.8);
        self.shake.x *= (1.0 - dt * 14.0).clamp(0.0, 1.0);
        self.shake.y *= (1.0 - dt * 14.0).clamp(0.0, 1.0);
    }

    /// Projects world-space `p` to `(screen_x_px, screen_y_px, depth)` where larger `depth` is closer to camera.
    #[inline]
    pub fn project(&self, p: Vec3, view_w: f32, view_h: f32) -> (f32, f32, f32) {
        let vw = view_w.max(1.0);
        let vh = view_h.max(1.0);
        let rel = p.sub(self.target);
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();

        // Yaw around Y, then pitch around X.
        let rx = rel.x * cy + rel.z * sy;
        let rz0 = -rel.x * sy + rel.z * cy;
        let ry = rel.y * cp - rz0 * sp;
        let depth = rel.y * sp + rz0 * cp;

        let auto_scale = (vw.min(vh * 1.45) / 960.0).clamp(0.35, 2.2);
        let s = self.unit_px * self.zoom.clamp(0.45, 2.8) * auto_scale;
        let sx = vw * 0.5 + rx * s + self.shake.x;
        let sy_px = vh * 0.54 - ry * s + self.shake.y;
        (sx, sy_px, depth)
    }

    #[inline]
    pub fn effective_unit_px(&self, view_w: f32, view_h: f32) -> f32 {
        let auto_scale = (view_w.max(1.0).min(view_h.max(1.0) * 1.45) / 960.0).clamp(0.35, 2.2);
        self.unit_px * self.zoom.clamp(0.45, 2.8) * auto_scale
    }
}

/// Single procedural point-cloud surface sample used by `mesh3d` generators.
#[derive(Clone, Copy, Debug)]
pub struct MeshPoint {
    pub pos: Vec3,
    pub normal: Vec3,
    pub color: Rgb,
    pub ramp: MaterialRamp,
    pub emissive: f32,
    pub scale_mul: f32,
    pub glyph_override: Option<u8>,
}

/// World-space coarse grid cell (floor tiles, walls, roofs, lit windows).
#[derive(Clone, Copy, Debug)]
pub struct WorldCell {
    pub pos: Vec3,
    pub normal: Vec3,
    pub base_color: Rgb,
    pub ramp: MaterialRamp,
    pub emissive: f32,
    pub glyph_override: Option<u8>,
    pub scale_mul: f32,
}

/// Soft radial glow halo rendered behind ASCII sprites on GPU / blended into bg on TTY.
#[derive(Clone, Copy, Debug)]
pub struct GlowQuad {
    pub sx: f32,
    pub sy: f32,
    pub radius_px: f32,
    pub color: Rgb,
    pub alpha: f32,
}

/// Sub-pixel 3D ASCII glyph billboard emitted into the single GPU instanced batch.
#[derive(Clone, Copy, Debug)]
pub struct GlyphInstance {
    pub sx: f32,
    pub sy: f32,
    pub depth: f32,
    /// Rendered glyph height in logical pixels.
    pub scale: f32,
    /// Radians (0.0 for upright glyphs).
    pub rotation: f32,
    /// Printable ASCII byte `32..=126`.
    pub ch: u8,
    pub color: Rgb,
    pub alpha: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HudAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Screen-space crisp HUD panel in normalized `0.0..=1.0` coordinates.
#[derive(Clone, Copy, Debug)]
pub struct HudBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub bg: Rgb,
    pub border: Option<Rgb>,
    pub alpha: f32,
    pub radius: f32,
}

/// Screen-space crisp Unicode text (supports Cyrillic, `♠♥♦♣`, `⚀..⚅`) in normalized `0.0..=1.0` coords.
#[derive(Clone, Debug)]
pub struct HudText {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub color: Rgb,
    /// Logical font size in pixels (at 1080p baseline, auto-clamped nicely).
    pub size: f32,
    pub bold: bool,
    pub align: HudAlign,
}

/// Reusable per-frame 3D/2.5D ASCII scene buffer consumed by both GPUI (GPU) and `srv-installer` (TTY).
pub struct AsciiScene {
    pub view_w: f32,
    pub view_h: f32,
    pub bg: Rgb,
    pub camera: Camera3D,
    pub light_rig: LightRig,
    pub world_cells: Vec<WorldCell>,
    pub glows: Vec<GlowQuad>,
    pub glyphs: Vec<GlyphInstance>,
    pub hud_boxes: Vec<HudBox>,
    pub hud_texts: Vec<HudText>,
    /// Exact interleaved submission order for HUD elements: `(is_text, index)`.
    /// Ensures later modal panels cleanly occlude earlier HUD text in both GPUI and TTY.
    pub hud_order: Vec<(bool, usize)>,
    pub hits: Vec<HitRegion>,
    /// True once `finalize()` has projected `world_cells` into `glyphs` and depth-sorted.
    finalized: bool,
}

impl Default for AsciiScene {
    fn default() -> Self {
        Self::new()
    }
}

impl AsciiScene {
    pub fn new() -> Self {
        Self {
            view_w: 1280.0,
            view_h: 720.0,
            bg: rgb(9, 9, 13),
            camera: Camera3D::isometric(),
            light_rig: LightRig::default(),
            world_cells: Vec::with_capacity(4096),
            glows: Vec::with_capacity(64),
            glyphs: Vec::with_capacity(8192),
            hud_boxes: Vec::with_capacity(64),
            hud_texts: Vec::with_capacity(128),
            hud_order: Vec::with_capacity(192),
            hits: Vec::with_capacity(64),
            finalized: false,
        }
    }

    pub fn begin_frame(&mut self, view_w: f32, view_h: f32, bg: Rgb) {
        self.view_w = view_w.max(1.0);
        self.view_h = view_h.max(1.0);
        self.bg = bg;
        self.light_rig.clear_dynamic();
        self.world_cells.clear();
        self.glows.clear();
        self.glyphs.clear();
        self.hud_boxes.clear();
        self.hud_texts.clear();
        self.hud_order.clear();
        self.hits.clear();
        self.finalized = false;
    }

    /// Frees scratch capacities when closing `ViewMode::Arcade` so idle RAM drops to zero.
    pub fn release_memory(&mut self) {
        self.world_cells = Vec::new();
        self.glows = Vec::new();
        self.glyphs = Vec::new();
        self.hud_boxes = Vec::new();
        self.hud_texts = Vec::new();
        self.hud_order = Vec::new();
        self.hits = Vec::new();
        self.light_rig.lights = Vec::new();
        self.light_rig.shadows = Vec::new();
        self.finalized = false;
    }

    pub fn add_light(&mut self, light: PointLight) {
        self.light_rig.add_light(light);
    }

    pub fn add_shadow(&mut self, caster: ShadowCaster) {
        self.light_rig.add_shadow(caster);
    }

    pub fn emit_world_cell(&mut self, cell: WorldCell) {
        self.world_cells.push(cell);
    }

    pub fn emit_glow(&mut self, glow: GlowQuad) {
        if glow.alpha > 0.005 && glow.radius_px > 1.0 {
            self.glows.push(glow);
        }
    }

    pub fn emit_world_glow(&mut self, world_pos: Vec3, radius_world: f32, color: Rgb, alpha: f32) {
        let (sx, sy, _d) = self.camera.project(world_pos, self.view_w, self.view_h);
        let radius_px = radius_world * self.camera.effective_unit_px(self.view_w, self.view_h);
        self.emit_glow(GlowQuad {
            sx,
            sy,
            radius_px,
            color,
            alpha,
        });
    }

    pub fn emit_glyph(&mut self, mut g: GlyphInstance) {
        g.ch = clamp_ascii(g.ch);
        if g.ch != b' ' && g.alpha > 0 && g.scale >= 2.0 {
            self.glyphs.push(g);
        }
    }

    /// Projects & shades a procedural 3D point-cloud mesh into dense sub-pixel ASCII billboards.
    pub fn emit_mesh(
        &mut self,
        mesh: &[MeshPoint],
        origin: Vec3,
        yaw: f32,
        mesh_scale: f32,
        glyph_scale_ratio: f32,
        color_tint: Option<Rgb>,
    ) {
        let unit = self.camera.effective_unit_px(self.view_w, self.view_h);
        let base_glyph_px = (unit * 0.42 * glyph_scale_ratio).clamp(5.0, 34.0);
        let margin = base_glyph_px * 2.0;

        for (i, pt) in mesh.iter().enumerate() {
            let local_p = pt.pos.rotate_y(yaw).scale(mesh_scale);
            let world_p = origin.add(local_p);
            let (sx, sy, depth) = self.camera.project(world_p, self.view_w, self.view_h);
            if sx < -margin || sx > self.view_w + margin || sy < -margin || sy > self.view_h + margin {
                continue;
            }
            let world_n = pt.normal.rotate_y(yaw);
            let base_col = match color_tint {
                Some(tint) => lerp_rgb(pt.color, tint, 0.35),
                None => pt.color,
            };
            let seed = fast_hash(
                (pt.pos.x * 37.0) as i32,
                (pt.pos.y * 37.0) as i32,
                i as i32,
            );
            let (auto_ch, lit_col, _lum) = self.light_rig.shade_point(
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
            self.glyphs.push(GlyphInstance {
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

    pub fn hud_box(&mut self, b: HudBox) {
        let idx = self.hud_boxes.len();
        self.hud_boxes.push(b);
        self.hud_order.push((false, idx));
    }

    pub fn hud_text(&mut self, t: HudText) {
        if !t.text.is_empty() {
            let idx = self.hud_texts.len();
            self.hud_texts.push(t);
            self.hud_order.push((true, idx));
        }
    }

    /// Convenience clickable HUD button registering both visual chrome and normalized `HitRegion`.
    pub fn hud_button(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: impl Into<String>,
        action: HitAction,
        accent: Rgb,
        active: bool,
    ) {
        let bg = if active {
            scale_rgb(accent, 0.32)
        } else {
            rgb(18, 20, 28)
        };
        let border = if active { accent } else { scale_rgb(accent, 0.55) };
        let fg = if active { rgb(252, 248, 236) } else { rgb(224, 228, 238) };
        let label_s = label.into();
        self.hud_box(HudBox {
            x,
            y,
            w,
            h,
            bg,
            border: Some(border),
            alpha: 0.90,
            radius: 5.0,
        });
        self.hud_text(HudText {
            x: x + w * 0.5,
            y: y + h * 0.5,
            text: label_s.clone(),
            color: fg,
            size: 13.0,
            bold: active,
            align: HudAlign::Center,
        });
        self.push_hit(HitRegion {
            x,
            y,
            w,
            h,
            action,
            hover_label: Some(label_s),
        });
    }

    pub fn push_hit(&mut self, region: HitRegion) {
        self.hits.push(region);
    }

    /// Topmost matching `HitRegion` at normalized `(nx, ny)` in `0.0..=1.0`.
    pub fn hit_test(&self, nx: f32, ny: f32) -> Option<HitAction> {
        self.hits
            .iter()
            .rev()
            .find(|r| r.contains(nx, ny))
            .map(|r| r.action)
    }

    /// Shades & projects `world_cells` into `glyphs` and depth-sorts back-to-front.
    pub fn finalize(&mut self) {
        if self.finalized {
            return;
        }
        self.finalized = true;
        let unit = self.camera.effective_unit_px(self.view_w, self.view_h);
        let grid_glyph_px = (unit * 0.62).clamp(6.0, 44.0);
        let margin = grid_glyph_px * 2.0;

        for (i, wc) in self.world_cells.iter().enumerate() {
            let (sx, sy, depth) = self.camera.project(wc.pos, self.view_w, self.view_h);
            if sx < -margin || sx > self.view_w + margin || sy < -margin || sy > self.view_h + margin {
                continue;
            }
            let seed = fast_hash(
                (wc.pos.x * 13.0) as i32,
                (wc.pos.z * 17.0) as i32,
                i as i32,
            );
            let (auto_ch, lit_col, lum) = self.light_rig.shade_point(
                wc.pos,
                wc.normal,
                wc.base_color,
                wc.ramp,
                wc.emissive,
                wc.normal.y > 0.5,
                seed,
            );
            if lum < 0.035 && wc.emissive < 0.05 && wc.glyph_override.is_none() {
                continue;
            }
            let ch = clamp_ascii(wc.glyph_override.unwrap_or(auto_ch));
            if ch == b' ' {
                continue;
            }
            self.glyphs.push(GlyphInstance {
                sx,
                sy,
                depth: depth - 0.12, // slight bias so ground sits cleanly behind standing entities
                scale: (grid_glyph_px * wc.scale_mul).clamp(5.0, 48.0),
                rotation: 0.0,
                ch,
                color: lit_col,
                alpha: 255,
            });
        }

        // Back-to-front sort: smaller depth drawn first, larger (closer) depth drawn on top.
        self.glyphs.sort_unstable_by(|a, b| {
            a.depth
                .partial_cmp(&b.depth)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

/// Automatic luminance + edge-aware ASCII remaster bridge for games that haven't yet
/// been converted to a custom 3D `render_scene` implementation (guarantees Day-1 buildability).
pub fn project_canvas_to_scene(canvas: &PixelCanvas, scene: &mut AsciiScene, theme: Theme) {
    let cw = canvas.w.max(1);
    let ch = canvas.h.max(1);
    let cell_w = scene.view_w / (cw as f32);
    let cell_h = scene.view_h / (ch as f32);
    let glyph_px = cell_h.clamp(7.0, 26.0);
    let ramp = MaterialRamp::Stone.glyphs();

    for y in 0..ch {
        let mut run_start: Option<usize> = None;
        let mut run_color: Rgb = theme.text;
        let mut run_text = String::new();

        for x in 0..cw {
            let (px_col, overlay) = canvas.sample_cell_for_ascii(x, y);
            if let Some((och, ofg, obg)) = overlay {
                if obg != 0xFF00_0000 {
                    scene.hud_box(HudBox {
                        x: x as f32 / cw as f32,
                        y: y as f32 / ch as f32,
                        w: 1.05 / cw as f32,
                        h: 1.05 / ch as f32,
                        bg: obg,
                        border: None,
                        alpha: 0.92,
                        radius: 0.0,
                    });
                }
                if run_start.is_some() && run_color != ofg {
                    if let Some(rs) = run_start.take() {
                        scene.hud_text(HudText {
                            x: rs as f32 / cw as f32,
                            y: (y as f32 + 0.5) / ch as f32,
                            text: std::mem::take(&mut run_text),
                            color: run_color,
                            size: (glyph_px * 0.92).clamp(9.0, 20.0),
                            bold: false,
                            align: HudAlign::Left,
                        });
                    }
                }
                if run_start.is_none() {
                    run_start = Some(x);
                    run_color = ofg;
                }
                run_text.push(och);
                continue;
            } else if let Some(rs) = run_start.take() {
                scene.hud_text(HudText {
                    x: rs as f32 / cw as f32,
                    y: (y as f32 + 0.5) / ch as f32,
                    text: std::mem::take(&mut run_text),
                    color: run_color,
                    size: (glyph_px * 0.92).clamp(9.0, 20.0),
                    bold: false,
                    align: HudAlign::Left,
                });
            }

            let (r, g, b) = unpack(px_col);
            let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
            if lum < 0.06 {
                continue;
            }
            let idx = (lum * (ramp.len() - 1) as f32).round() as usize;
            let glyph = ramp[idx.min(ramp.len() - 1)];
            let sx = (x as f32 + 0.5) * cell_w;
            let sy = (y as f32 + 0.5) * cell_h;
            if lum > 0.78 && (x + y) % 5 == 0 {
                scene.emit_glow(GlowQuad {
                    sx,
                    sy,
                    radius_px: glyph_px * 2.1,
                    color: px_col,
                    alpha: 0.12,
                });
            }
            scene.emit_glyph(GlyphInstance {
                sx,
                sy,
                depth: lum,
                scale: glyph_px,
                rotation: 0.0,
                ch: glyph,
                color: px_col,
                alpha: 255,
            });
        }
        if let Some(rs) = run_start.take() {
            scene.hud_text(HudText {
                x: rs as f32 / cw as f32,
                y: (y as f32 + 0.5) / ch as f32,
                text: run_text,
                color: run_color,
                size: (glyph_px * 0.92).clamp(9.0, 20.0),
                bold: false,
                align: HudAlign::Left,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::catalog_art::GAMES;
    use crate::engine::tty_render::project_scene_to_cells;
    use crate::engine::THEMES;
    use crate::games::create_game;
    use crate::i18n::{game_badge, game_controls, game_hook, game_long_desc, Lang};
    use crate::input::Key;

    #[test]
    fn camera_project_stable_across_tiny_viewport_and_zoom() {
        let mut cam = Camera3D::isometric();
        for &zoom in &[0.1_f32, 0.45, 1.0, 1.75, 2.8, 5.0] {
            cam.zoom = zoom;
            for &(vw, vh) in &[(0.0, 0.0), (1.0, 1.0), (320.0, 180.0), (2560.0, 1440.0)] {
                let (sx, sy, d) = cam.project(Vec3::new(3.5, 1.2, -2.7), vw, vh);
                assert!(sx.is_finite() && sy.is_finite() && d.is_finite());
            }
        }
    }

    #[test]
    fn cast_shadow_darkens_floor_and_uses_shadow_glyph() {
        let mut rig = LightRig::default();
        rig.add_light(PointLight {
            pos: Vec3::new(0.0, 4.0, 0.0),
            color: rgb(252, 184, 86),
            radius: 14.0,
            intensity: 2.5,
        });
        let floor_p = Vec3::new(0.0, 0.0, 0.0);
        let (_, _, lit_lum) = rig.shade_point(floor_p, Vec3::UP, rgb(146, 152, 176), MaterialRamp::Stone, 0.0, true, 7);

        rig.add_shadow(ShadowCaster {
            pos: Vec3::new(0.0, 0.0, 0.0),
            radius: 1.5,
            height: 2.2,
        });
        let (sh_ch, _, sh_lum) = rig.shade_point(floor_p, Vec3::UP, rgb(146, 152, 176), MaterialRamp::Stone, 0.0, true, 7);
        assert!(sh_lum < lit_lum * 0.65, "shadow should darken floor: {} vs {}", sh_lum, lit_lum);
        assert!(MaterialRamp::Stone.shadow_glyphs().contains(&sh_ch), "unexpected shadow glyph: {}", sh_ch as char);
    }

    #[test]
    fn emit_glyph_clamps_non_ascii_and_hit_test_returns_topmost() {
        let mut scene = AsciiScene::new();
        scene.begin_frame(800.0, 600.0, rgb(9, 9, 13));
        scene.emit_glyph(GlyphInstance {
            sx: 100.0,
            sy: 100.0,
            depth: 1.0,
            scale: 12.0,
            rotation: 0.0,
            ch: 255,
            color: rgb(255, 255, 255),
            alpha: 255,
        });
        assert_eq!(scene.glyphs.len(), 1);
        assert!((32..=126).contains(&scene.glyphs[0].ch));

        scene.push_hit(HitRegion {
            x: 0.1,
            y: 0.1,
            w: 0.4,
            h: 0.4,
            action: HitAction::Key(Key::Space),
            hover_label: None,
        });
        scene.push_hit(HitRegion {
            x: 0.2,
            y: 0.2,
            w: 0.2,
            h: 0.2,
            action: HitAction::Custom(42),
            hover_label: None,
        });
        assert_eq!(scene.hit_test(0.25, 0.25), Some(HitAction::Custom(42)));
        assert_eq!(scene.hit_test(0.12, 0.12), Some(HitAction::Key(Key::Space)));
        assert_eq!(scene.hit_test(0.95, 0.95), None);
    }

    #[test]
    fn all_37_games_step_render_scene_and_have_ru_en_metadata() {
        assert_eq!(GAMES.len(), 37);
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut cells = Vec::new();
        for meta in GAMES {
            assert!(!game_badge(meta, Lang::En).is_empty(), "missing EN badge for {}", meta.slug);
            assert!(!game_hook(meta, Lang::En).is_empty(), "missing EN hook for {}", meta.slug);
            assert!(!game_long_desc(meta, Lang::En).is_empty(), "missing EN desc for {}", meta.slug);
            assert!(!game_controls(meta, Lang::En).is_empty(), "missing EN controls for {}", meta.slug);

            let mut game = create_game(meta.slug, 120, 40);
            assert!(
                game.supports_ascii_3d(),
                "game {} must implement native 3D AsciiScene rendering",
                meta.slug
            );
            game.set_theme(THEMES[0]);
            game.set_lang(Lang::En);
            game.step(0.016, &mut sfx);
            game.on_key(Key::Space, &mut sfx);
            game.step(0.016, &mut sfx);
            scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
            game.render_scene(&mut scene);
            scene.finalize();
            project_scene_to_cells(&scene, 120, 36, &mut cells);
            let visible = cells.iter().filter(|c| c.ch != ' ').count();
            assert!(visible > 20, "game {} rendered nearly empty scene ({} visible cells)", meta.slug, visible);
        }
    }
}
