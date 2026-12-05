//! High-level 3D ASCII scene toolkits shared across all 37 games:
//! - `World3D`: isometric stone/grass/water floor grids, gothic halls, fences, obelisks
//! - `Table3D`: tilted casino/ritual tabletops with warm overhead lamps & cast shadows
//! - `CardHud`: crisp clickable Unicode card & HUD top-bar widgets

use crate::engine::lighting::{MaterialRamp, PointLight, Vec3};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};
use crate::input::{HitAction, HitRegion};

pub struct World3D;

impl World3D {
    /// Emits a lit isometric ground grid (`x in -half_x..=half_x`, `z in -half_z..=half_z`).
    pub fn floor_grid(
        scene: &mut AsciiScene,
        half_x: i32,
        half_z: i32,
        step: f32,
        base_color: Rgb,
        ramp: MaterialRamp,
    ) {
        for gz in -half_z..=half_z {
            for gx in -half_x..=half_x {
                let checker = if (gx + gz) & 1 == 0 { 1.0 } else { 0.90 };
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(gx as f32 * step, 0.0, gz as f32 * step),
                    normal: Vec3::UP,
                    base_color: scale_rgb(base_color, checker),
                    ramp,
                    emissive: 0.04,
                    glyph_override: None,
                    scale_mul: 1.0,
                });
            }
        }
    }

    /// Emits a moody gothic hall wall with warm glowing arched windows & pitched roof (like frame_13!).
    pub fn gothic_hall_wall(
        scene: &mut AsciiScene,
        z_wall: f32,
        x_start: i32,
        x_end: i32,
        step: f32,
        wall_col: Rgb,
        window_glow_col: Rgb,
        pulse: f32,
    ) {
        let mut win_idx = 0;
        for gx in x_start..=x_end {
            let x = gx as f32 * step;
            let local_mod = (gx - x_start).rem_euclid(6);
            let is_window_x = (1..=3).contains(&local_mod);
            if local_mod == 2 {
                // Emit warm window point light + soft GPU glow halo!
                let glow_pos = Vec3::new(x, 1.35, z_wall + 0.55);
                let flick = 0.92 + 0.08 * (pulse * 3.1 + win_idx as f32 * 1.7).sin();
                scene.add_light(PointLight {
                    pos: glow_pos,
                    color: window_glow_col,
                    radius: 4.8,
                    intensity: 1.25 * flick,
                });
                scene.emit_world_glow(glow_pos, 2.2, window_glow_col, 0.24 * flick);
                win_idx += 1;
            }
            for gy in 0..7 {
                let y = gy as f32 * step * 0.85;
                let in_arch = is_window_x && (1..=4).contains(&gy) && !(gy == 4 && (local_mod == 1 || local_mod == 3));
                if in_arch {
                    let is_bar = gy == 2 || local_mod == 2;
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(x, y, z_wall),
                        normal: Vec3::new(0.0, 0.0, 1.0),
                        base_color: if is_bar {
                            scale_rgb(window_glow_col, 0.55)
                        } else {
                            window_glow_col
                        },
                        ramp: MaterialRamp::Emissive,
                        emissive: if is_bar { 0.45 } else { 0.98 },
                        glyph_override: Some(if is_bar { b'+' } else { b'#' }),
                        scale_mul: 1.0,
                    });
                } else {
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(x, y, z_wall),
                        normal: Vec3::new(0.0, 0.0, 1.0),
                        base_color: wall_col,
                        ramp: MaterialRamp::Masonry,
                        emissive: 0.02,
                        glyph_override: None,
                        scale_mul: 1.0,
                    });
                }
            }
            // Pitched dark slate roof stepping back behind the wall
            for rz in 1..=5 {
                let ry = 5.4 * step * 0.85 + rz as f32 * step * 0.58;
                let zz = z_wall - rz as f32 * step * 0.85;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, ry, zz),
                    normal: Vec3::new(0.0, 0.72, 0.68).normalize(),
                    base_color: lerp_rgb(wall_col, rgb(42, 48, 68), 0.5),
                    ramp: MaterialRamp::Masonry,
                    emissive: if rz == 5 { 0.08 } else { 0.01 },
                    glyph_override: None,
                    scale_mul: 0.96,
                });
            }
        }
    }

    /// Emits ornate wrought-iron courtyard fence with golden finial tips (matching frame_13 foreground!).
    pub fn iron_fence(
        scene: &mut AsciiScene,
        z_fence: f32,
        x_start: i32,
        x_end: i32,
        step: f32,
        iron_col: Rgb,
        finial_col: Rgb,
    ) {
        for gx in x_start..=x_end {
            let x = gx as f32 * step;
            let is_post = (gx - x_start).rem_euclid(4) == 0;
            if is_post {
                for py in 0..3 {
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(x, py as f32 * 0.45, z_fence),
                        normal: Vec3::new(0.0, 0.3, 1.0).normalize(),
                        base_color: if py == 2 { finial_col } else { iron_col },
                        ramp: MaterialRamp::Metal,
                        emissive: if py == 2 { 0.55 } else { 0.08 },
                        glyph_override: Some(if py == 2 { b'*' } else { b'|' }),
                        scale_mul: 0.95,
                    });
                }
            } else {
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, 0.45, z_fence),
                    normal: Vec3::new(0.0, 0.3, 1.0).normalize(),
                    base_color: iron_col,
                    ramp: MaterialRamp::Metal,
                    emissive: 0.05,
                    glyph_override: Some(b'='),
                    scale_mul: 0.88,
                });
            }
        }
    }
}

pub struct Table3D;

impl Table3D {
    /// Sets up a tilted 3D casino/ritual tabletop with warm overhead lamp glow & rail border.
    pub fn setup(
        scene: &mut AsciiScene,
        theme: Theme,
        felt_col: Rgb,
        rail_col: Rgb,
        lamp_col: Rgb,
        half_x: i32,
        half_z: i32,
    ) {
        scene.camera = Camera3D::tilted_table();
        scene.camera.target = Vec3::new(0.0, 0.15, 0.0);
        scene.light_rig.key_dir = Vec3::new(-0.35, 0.88, 0.32).normalize();
        scene.light_rig.key_color = lamp_col;
        scene.light_rig.key_intensity = 0.85;
        scene.light_rig.ambient_color = theme.muted;
        scene.light_rig.ambient_intensity = 0.22;

        // Warm hanging overhead table lamp + soft pool bloom
        let lamp_pos = Vec3::new(0.0, 3.6, -0.4);
        scene.add_light(PointLight {
            pos: lamp_pos,
            color: lamp_col,
            radius: 10.5,
            intensity: 1.45,
        });
        scene.emit_world_glow(Vec3::new(0.0, 0.1, -0.2), 4.2, lamp_col, 0.16);

        let step = 0.62;
        for gz in -half_z..=half_z {
            for gx in -half_x..=half_x {
                let border = gx == -half_x || gx == half_x || gz == -half_z || gz == half_z;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(
                        gx as f32 * step,
                        if border { 0.16 } else { 0.0 },
                        gz as f32 * step,
                    ),
                    normal: Vec3::UP,
                    base_color: if border { rail_col } else { felt_col },
                    ramp: if border { MaterialRamp::Masonry } else { MaterialRamp::Felt },
                    emissive: if border { 0.08 } else { 0.04 },
                    glyph_override: None,
                    scale_mul: 1.0,
                });
            }
        }
    }
}

pub struct CardHud;

impl CardHud {
    /// Draws a crisp top-bar HUD banner with game title, score/bankroll, and hints.
    pub fn top_bar(
        scene: &mut AsciiScene,
        theme: Theme,
        left: impl Into<String>,
        center: impl Into<String>,
        right: impl Into<String>,
    ) {
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.015,
            w: 0.97,
            h: 0.062,
            bg: theme.panel,
            border: Some(theme.border),
            alpha: 0.88,
            radius: 6.0,
        });
        scene.hud_text(HudText {
            x: 0.032,
            y: 0.046,
            text: left.into(),
            color: theme.gold,
            size: 14.0,
            bold: true,
            align: HudAlign::Left,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.046,
            text: center.into(),
            color: theme.text,
            size: 13.5,
            bold: false,
            align: HudAlign::Center,
        });
        scene.hud_text(HudText {
            x: 0.968,
            y: 0.046,
            text: right.into(),
            color: theme.accent2,
            size: 13.0,
            bold: false,
            align: HudAlign::Right,
        });
    }

    /// Draws a crisp clickable Unicode playing card (`A♠`, `K♥`, or hidden back) in HUD space.
    pub fn playing_card(
        scene: &mut AsciiScene,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rank_suit: &str,
        red: bool,
        hidden: bool,
        selected: bool,
        hit: Option<HitAction>,
    ) {
        let lift = if selected { -0.018 } else { 0.0 };
        let cy = y + lift;
        let bg = if hidden {
            rgb(26, 32, 52)
        } else {
            rgb(242, 238, 228)
        };
        let border = if selected {
            rgb(244, 206, 112)
        } else if hidden {
            rgb(96, 118, 168)
        } else {
            rgb(186, 178, 164)
        };
        // Soft drop shadow
        scene.hud_box(HudBox {
            x: x + 0.005,
            y: cy + 0.008,
            w,
            h,
            bg: rgb(4, 4, 8),
            border: None,
            alpha: 0.45,
            radius: 6.0,
        });
        scene.hud_box(HudBox {
            x,
            y: cy,
            w,
            h,
            bg,
            border: Some(border),
            alpha: 0.97,
            radius: 6.0,
        });
        let fg = if hidden {
            rgb(132, 162, 218)
        } else if red {
            rgb(206, 44, 58)
        } else {
            rgb(24, 28, 38)
        };
        scene.hud_text(HudText {
            x: x + w * 0.5,
            y: cy + h * 0.5,
            text: if hidden { "◈".into() } else { rank_suit.into() },
            color: fg,
            size: 18.0,
            bold: true,
            align: HudAlign::Center,
        });
        if let Some(action) = hit {
            scene.push_hit(HitRegion {
                x,
                y: cy,
                w,
                h,
                action,
                hover_label: Some(rank_suit.to_string()),
            });
        }
    }
}
