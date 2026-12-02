//! 32-Bit / 64-Bit HD Procedural Graphics & Multi-Part Model Library.
//! Renders directly in `PixelCanvas` native `2×2` Quadrant HD space (`540×130` at `270×65`!),
//! delivering smooth Phong lighting, beveled armor polygons, articulated characters,
//! volumetric bloom, multi-layer parallax megacities, space nebulae, noir portraits,
//! and detailed 32-bit icons at <2ms/frame in pure Rust.

#![allow(dead_code)]

use crate::engine::canvas::PixelCanvas;
use crate::engine::hd_atlas::{
    blit_anim, blit_atlas, blit_atlas_rect, fill_tiled_hd, AnimId, SpriteId, TileId,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb};

pub const HD_OUTLINE: Rgb = rgb(8, 10, 16);

// =============================================================================
// 1. 32/64-Bit Multi-Layer Parallax Environments & Studio Backdrops
// =============================================================================

/// 4-layer parallax zoomed-out cyberpunk megacity with atmospheric depth, glowing window grids,
/// neon signboards, blinking aviation beacons, ringed moon, and distant flying traffic.
pub fn draw_hd_megacity(
    canvas: &mut PixelCanvas,
    top_y: i32,
    horizon_y: i32,
    scroll: f32,
    biome: usize,
    t: f32,
) {
    let hdw = canvas.hdw as i32;
    let h = (horizon_y - top_y).max(8);

    // Sky atmospheric gradient per biome (0: Neon Night, 1: Orbital Dusk, 2: Crimson Sunset)
    let (sky_top, sky_mid, sky_hor, moon_col, neon_a, neon_b) = match biome % 3 {
        1 => (
            rgb(10, 16, 30),
            rgb(20, 32, 56),
            rgb(44, 58, 86),
            rgb(198, 228, 250),
            rgb(96, 224, 248),
            rgb(188, 138, 246),
        ),
        2 => (
            rgb(22, 14, 28),
            rgb(46, 24, 42),
            rgb(92, 46, 54),
            rgb(252, 206, 132),
            rgb(250, 178, 88),
            rgb(112, 214, 236),
        ),
        _ => (
            rgb(9, 12, 21),
            rgb(15, 21, 35),
            rgb(28, 38, 58),
            rgb(214, 226, 244),
            rgb(96, 216, 244),
            rgb(240, 124, 152),
        ),
    };

    let mid_y = top_y + (h * 55) / 100;
    canvas.fill_rect_grad_v_hd(0, top_y, hdw, mid_y - top_y, sky_top, sky_mid);
    canvas.fill_rect_grad_v_hd(0, mid_y, hdw, horizon_y - mid_y, sky_mid, sky_hor);

    // Subtle crisp twinkling starfield in upper sky
    let star_count = (hdw / 10).clamp(24, 64);
    for i in 0..star_count {
        let sx = ((i * 73 + 29) as f32 - scroll * 0.04).rem_euclid(hdw as f32) as i32;
        let sy = top_y + ((i * 41 + 11) % ((h * 52 / 100).max(4)));
        let tw = 0.45 + 0.55 * (t * 2.2 + i as f32 * 1.7).sin().abs();
        let sc = lerp_rgb(sky_top, rgb(216, 228, 246), tw * 0.72);
        canvas.set_hd(sx, sy, sc);
        if i % 7 == 0 && tw > 0.82 {
            canvas.blend_hd(sx + 1, sy, sc, 0.4);
            canvas.blend_hd(sx - 1, sy, sc, 0.4);
        }
    }

    // Phong-shaded Moon / Planet with atmospheric halo (kept distant & proportional!)
    let mx = (hdw * 84) / 100;
    let my = top_y + (h * 20) / 100;
    let mr = (h as f32 * 0.085).clamp(3.5, 7.5);
    canvas.radial_glow_hd(mx, my, (mr * 4.0) as i32, (mr * 2.2) as i32, moon_col, 0.14);
    canvas.fill_sphere_hd(mx, my, mr, moon_col, rgb(255, 255, 250), sky_hor, None);
    if biome % 3 == 0 {
        canvas.fill_circle_hd(mx - (mr * 0.55) as i32, my - (mr * 0.10) as i32, (mr * 0.85) as i32, sky_top);
    }

    // Layer 1 (Far): Hazy distant megastructures & spires
    let far_w = 26i32;
    let far_off = ((scroll * 0.14) as i32).rem_euclid(far_w);
    let far_col = lerp_rgb(sky_hor, rgb(18, 24, 38), 0.55);
    let far_hi = lerp_rgb(far_col, sky_hor, 0.35);
    for i in -1..=(hdw / far_w + 2) {
        let idx = i + ((scroll * 0.14) as i32).div_euclid(far_w);
        let hash = (idx.wrapping_mul(2654435761u32 as i32) as u32) >> 20;
        let bh = ((h * 22) / 100 + (hash as i32 % ((h * 42 / 100).max(8)))).min(h - 4);
        let bw = far_w - 3 - (hash as i32 % 5);
        let bx = i * far_w - far_off;
        let by = horizon_y - bh;
        canvas.fill_rect_grad_v_hd(bx, by, bw, bh, far_hi, far_col);
        // Spire antenna + blinking red beacon
        if hash & 3 == 0 && bh > 16 {
            let ax = bx + bw / 2;
            canvas.fill_rect_hd(ax, by - 5, 1, 5, far_hi);
            if ((t * 2.4 + idx as f32).sin()) > 0.3 {
                canvas.set_hd(ax, by - 5, rgb(246, 92, 108));
                canvas.radial_glow_hd(ax, by - 5, 4, 2, rgb(246, 92, 108), 0.35);
            }
        }
    }

    // Layer 2 (Mid): Detailed buildings with glowing office window grids & roof edge trim
    let mid_w = 36i32;
    let mid_off = ((scroll * 0.34) as i32).rem_euclid(mid_w);
    let mid_top_c = rgb(24, 31, 48);
    let mid_bot_c = rgb(14, 18, 29);
    let win_warm = rgb(242, 208, 126);
    let win_cool = rgb(122, 198, 236);
    for i in -1..=(hdw / mid_w + 2) {
        let idx = i + ((scroll * 0.34) as i32).div_euclid(mid_w);
        let hash = (idx.wrapping_mul(1103515245) as u32) >> 16;
        let bh = ((h * 16) / 100 + (hash as i32 % ((h * 34 / 100).max(8)))).min(h - 6);
        let bw = mid_w - 4 - (hash as i32 % 6);
        let bx = i * mid_w - mid_off;
        let by = horizon_y - bh;
        canvas.fill_rect_grad_v_hd(bx, by, bw, bh, mid_top_c, mid_bot_c);
        // Subtle sunlit left edge bevel
        canvas.fill_rect_hd(bx, by, 1, bh, lerp_rgb(mid_top_c, sky_hor, 0.35));
        canvas.fill_rect_hd(bx, by, bw, 1, lerp_rgb(mid_top_c, neon_a, 0.25));
        // Lit windows
        let mut wy = by + 3;
        let mut r_idx = 0u32;
        while wy < horizon_y - 3 {
            let mut wx = bx + 3;
            let mut c_idx = 0u32;
            while wx < bx + bw - 3 {
                let wh = hash.wrapping_mul(31) ^ (r_idx * 17 + c_idx * 13);
                if wh % 5 < 2 {
                    let wc = if wh & 1 == 0 { win_warm } else { win_cool };
                    canvas.fill_rect_hd(wx, wy, 2, 1, scale_rgb(wc, 0.62));
                }
                wx += 4;
                c_idx += 1;
            }
            wy += 3;
            r_idx += 1;
        }
        // Occasional neon billboard sign on rooftop
        if hash % 4 == 1 && bw >= 16 {
            let nc = if hash & 8 == 0 { neon_a } else { neon_b };
            let sw = (bw / 2).clamp(8, 16);
            let sx = bx + (bw - sw) / 2;
            canvas.fill_rect_hd(sx, by - 4, sw, 3, scale_rgb(nc, 0.35));
            canvas.stroke_rect_hd(sx, by - 4, sw, 3, nc);
            canvas.radial_glow_hd(sx + sw / 2, by - 2, sw, 5, nc, 0.16);
        }
    }

    // Distant flying traffic light streaks across mid-sky
    for k in 0..5 {
        let dir = if k % 2 == 0 { 1.0 } else { -1.0 };
        let spd = 28.0 + k as f32 * 11.0;
        let tx = ((k as f32 * 113.0 + t * spd * dir).rem_euclid(hdw as f32)) as i32;
        let ty = top_y + (h * (42 + k * 8)) / 100;
        let col = if dir > 0.0 { rgb(246, 114, 124) } else { rgb(146, 224, 248) };
        canvas.fill_rect_hd(tx, ty, 3, 1, col);
        canvas.blend_hd(tx - dir as i32 * 3, ty, col, 0.45);
    }

    // Horizon atmospheric mist band
    canvas.fill_rect_alpha_hd(0, (horizon_y - 4).max(top_y), hdw, 4, sky_hor, 0.25);
}

/// Deep 64-bit space backdrop: subtle volumetric nebula clouds, Phong-lit ringed planet, 3-depth starfield.
pub fn draw_hd_space_backdrop(
    canvas: &mut PixelCanvas,
    top_y: i32,
    bot_y: i32,
    scroll: f32,
    t: f32,
) {
    let hdw = canvas.hdw as i32;
    let h = (bot_y - top_y).max(8);
    canvas.fill_rect_grad_v_hd(0, top_y, hdw, h, rgb(7, 9, 18), rgb(13, 16, 30));

    // Soft volumetric nebula blooms
    let neb1_x = ((hdw as f32 * 0.28 - scroll * 0.06).rem_euclid(hdw as f32)) as i32;
    let neb2_x = ((hdw as f32 * 0.74 - scroll * 0.04).rem_euclid(hdw as f32)) as i32;
    canvas.radial_glow_hd(neb1_x, top_y + h / 3, hdw / 5, h / 3, rgb(48, 82, 146), 0.22);
    canvas.radial_glow_hd(neb2_x, top_y + (h * 2) / 3, hdw / 4, h / 3, rgb(118, 52, 124), 0.18);

    // Distant Phong-lit ringed planet
    let px = ((hdw as f32 * 0.78 - scroll * 0.03).rem_euclid((hdw + 80) as f32) - 40.0) as i32;
    let py = top_y + (h * 30) / 100;
    let pr = (h as f32 * 0.16).clamp(5.0, 13.0);
    // Back half of ring
    canvas.stroke_ellipse_hd(px, py, (pr * 3.6) as i32, (pr * 0.55) as i32, rgb(146, 132, 164));
    canvas.fill_sphere_hd(px, py, pr, rgb(86, 128, 178), rgb(206, 232, 252), rgb(164, 118, 202), None);
    // Front ring arc
    for i in 0..40 {
        let a = (i as f32 / 39.0) * std::f32::consts::PI;
        let rx = px + (a.cos() * pr * 3.6).round() as i32;
        let ry = py + (a.sin() * pr * 0.55).round() as i32;
        canvas.set_hd(rx, ry, rgb(216, 198, 168));
    }

    // 3-depth parallax twinkling starfield
    for layer in 0usize..3 {
        let count = (hdw / (14 - layer as i32 * 2)).clamp(18, 52);
        let spd = [0.08, 0.22, 0.55][layer];
        let base_c = [rgb(112, 128, 158), rgb(174, 196, 224), rgb(236, 242, 252)][layer];
        for i in 0..count {
            let sx = ((i * 89 + layer as i32 * 47) as f32 - scroll * spd).rem_euclid(hdw as f32) as i32;
            let sy = top_y + ((i * 53 + layer as i32 * 31) % h.max(1));
            let tw = 0.65 + 0.35 * (t * (1.8 + layer as f32) + i as f32).sin();
            canvas.set_hd(sx, sy, scale_rgb(base_c, tw));
            if layer == 2 && i % 6 == 0 {
                canvas.blend_hd(sx - 1, sy, base_c, 0.35);
            }
        }
    }
}

/// Smooth overhead-spotlight radial casino felt table with polished mahogany wood rail & gold trim.
pub fn draw_hd_felt_table(
    canvas: &mut PixelCanvas,
    top_y: i32,
    bot_y: i32,
    felt_center: Rgb,
    felt_edge: Rgb,
    rail_wood: Rgb,
    gold_trim: Rgb,
) {
    let hdw = canvas.hdw as i32;
    let cx = hdw as f32 * 0.5;
    let cy = (top_y + bot_y) as f32 * 0.48;
    let inv_rx = 1.0 / (hdw as f32 * 0.56).max(1.0);
    let inv_ry = 1.0 / ((bot_y - top_y) as f32 * 0.62).max(1.0);

    let y0 = top_y.max(0) as usize;
    let y1 = bot_y.min(canvas.hdh as i32) as usize;
    for y in y0..y1 {
        let dy = (y as f32 - cy) * inv_ry;
        let dy2 = dy * dy;
        let off = y * canvas.hdw;
        for x in 0..canvas.hdw {
            let dx = (x as f32 - cx) * inv_rx;
            let d2 = (dx * dx + dy2).min(1.0);
            // Subtle woven baize micro-texture
            let grain = if ((x ^ y) & 3) == 0 { 0.03 } else { 0.0 };
            canvas.hd_pixels[off + x] = lerp_rgb(felt_center, felt_edge, (d2 + grain).min(1.0));
        }
    }

    // Blend seamless PixelLab AAP-64 woven velvet baize texture across the table felt!
    fill_tiled_hd(
        canvas,
        4,
        top_y + 3,
        (hdw - 8).max(0),
        (bot_y - top_y - 6).max(0),
        TileId::VelvetTable,
        false,
        0,
        0,
        0.58,
        0.24,
    );

    // Polished mahogany & brass outer rail (textured with upper rail tile + crisp highlight bevel)
    if bot_y - top_y >= 16 && hdw >= 40 {
        fill_tiled_hd(canvas, 2, top_y + 1, hdw - 4, 3, TileId::VelvetTable, true, 0, 0, 0.85, 0.55);
        fill_tiled_hd(canvas, 2, bot_y - 4, hdw - 4, 3, TileId::VelvetTable, true, 0, 0, 0.78, 0.55);
        canvas.stroke_rect_hd(2, top_y + 1, hdw - 4, bot_y - top_y - 2, rail_wood);
        canvas.stroke_rect_hd(3, top_y + 2, hdw - 6, bot_y - top_y - 4, scale_rgb(rail_wood, 1.35));
        canvas.stroke_rect_hd(5, top_y + 3, hdw - 10, bot_y - top_y - 6, scale_rgb(gold_trim, 0.55));
    }
}


// =============================================================================
// 2. 32/64-Bit AI Pixel-Art Models (`hd_atlas.bin` + Live 60 FPS FX Layer!)
// =============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RunnerPose {
    Run,
    Jump,
    Slide,
    Dash,
}

/// 32-bit/64-bit AI Pixel-Art Cyber-Parkour Runner with live dash plasma, slide sparks & ground shadow!
pub fn draw_hd_runner(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    pose: RunnerPose,
    phase: f32,
    t: f32,
    flash: Option<Rgb>,
) {
    let s = size.clamp(10.0, 30.0);
    let sx = s * 2.0;

    if pose != RunnerPose::Jump {
        canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (sx * 0.44) as i32, (s * 0.09).max(1.0) as i32, rgb(7, 10, 16));
    }

    match pose {
        RunnerPose::Dash => {
            canvas.radial_glow_hd(hcx as i32, (feet_y - s * 0.5) as i32, (sx * 0.85) as i32, (s * 0.50) as i32, rgb(96, 224, 252), 0.38);
            blit_atlas(canvas, SpriteId::CyberRunnerJump, hcx - sx * 0.34, feet_y - s * 0.05, s * 0.96, true, false, Some(rgb(88, 212, 248)), Some(rgb(96, 224, 252)));
            blit_atlas(canvas, SpriteId::CyberRunnerJump, hcx, feet_y - s * 0.03, s, true, false, None, flash);
        }
        RunnerPose::Jump => {
            canvas.radial_glow_hd((hcx - sx * 0.12) as i32, (feet_y + 1.0) as i32, (sx * 0.30) as i32, (s * 0.24) as i32, rgb(250, 194, 82), 0.42);
            blit_atlas(canvas, SpriteId::CyberRunnerJump, hcx, feet_y, s, true, false, None, flash);
        }
        RunnerPose::Slide => {
            let sp_y = feet_y - 1.0;
            canvas.radial_glow_hd((hcx - sx * 0.28) as i32, sp_y as i32, (sx * 0.34) as i32, (s * 0.14) as i32, rgb(104, 224, 252), 0.36);
            blit_atlas(canvas, SpriteId::CyberRunner, hcx, feet_y + s * 0.04, s * 0.62, true, false, None, flash);
        }
        RunnerPose::Run => {
            let bob = (phase * 2.0).sin().abs() * s * 0.03;
            let frame = (phase.abs() * 1.35) as usize % 4;
            let sw = (sx * 0.24) as i32;
            canvas.aa_line_hd(hcx - sx * 0.38, feet_y - s * 0.76 - bob, hcx - sx * 0.38 - sw as f32, feet_y - s * 0.76 - bob + (t * 14.0).sin() * 1.2, rgb(246, 198, 86), 0.42);
            if !blit_anim(canvas, AnimId::RunnerRun, frame, hcx, feet_y - bob, s, true, false, None, flash) {
                blit_atlas(canvas, SpriteId::CyberRunner, hcx, feet_y - bob, s, true, false, None, flash);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SamuraiPose {
    Run,
    Jump,
    Slash,
    Roll,
}

/// 32-bit/64-bit AI Pixel-Art Neo-Noir Cyber-Samurai with gleaming crescent katana slash!
pub fn draw_hd_samurai(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    pose: SamuraiPose,
    phase: f32,
    facing_right: bool,
    t: f32,
    flash: Option<Rgb>,
) {
    let s = size.clamp(10.0, 30.0);
    let sx = s * 2.0;
    let flip = !facing_right;
    let dir = if facing_right { 1.0 } else { -1.0 };

    canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (sx * 0.48) as i32, (s * 0.09).max(1.0) as i32, rgb(7, 9, 15));

    match pose {
        SamuraiPose::Slash => {
            canvas.radial_glow_hd((hcx + sx * dir * 0.32) as i32, (feet_y - s * 0.50) as i32, (sx * 0.66) as i32, (s * 0.46) as i32, rgb(104, 232, 252), 0.42);
            let frame = ((t * 18.0) as usize) % 4;
            if !blit_anim(canvas, AnimId::SamuraiSlash, frame, hcx + sx * dir * 0.12, feet_y, s * 1.04, true, flip, None, flash) {
                blit_atlas(canvas, SpriteId::SamuraiSlash, hcx + sx * dir * 0.12, feet_y, s * 1.04, true, flip, None, flash);
            }
        }
        SamuraiPose::Roll => {
            let cy = feet_y - s * 0.32;
            canvas.radial_glow_hd(hcx as i32, cy as i32, (sx * 0.42) as i32, (s * 0.32) as i32, rgb(104, 224, 248), 0.32);
            blit_atlas(canvas, SpriteId::Samurai, hcx, feet_y + s * 0.03, s * 0.66, true, flip, Some(rgb(138, 224, 248)), flash);
        }
        SamuraiPose::Jump => {
            blit_atlas(canvas, SpriteId::Samurai, hcx, feet_y, s, true, flip, None, flash);
        }
        SamuraiPose::Run => {
            let bob = (phase * 2.0).sin().abs() * s * 0.03;
            let frame = (phase.abs() * 1.35) as usize % 4;
            if !blit_anim(canvas, AnimId::SamuraiRun, frame, hcx, feet_y - bob, s, true, flip, None, flash) {
                blit_atlas(canvas, SpriteId::Samurai, hcx, feet_y - bob, s, true, flip, None, flash);
            }
        }
    }
}

/// 32-bit/64-bit AI Pixel-Art Tactical Enemies (`kind`: 0=Gunner, 1=ShieldMech, 2=CyberAssassin, 3+=DemonBoss).
pub fn draw_hd_soldier(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    kind: usize,
    phase: f32,
    facing_left: bool,
    flash: Option<Rgb>,
) {
    let s = size.clamp(10.0, 34.0);
    let sx = s * 2.0;
    let bob = (phase * 2.0).sin().abs() * s * 0.03;
    let frame = (phase.abs() * 1.2) as usize % 4;
    let (sp, scale_mul, base_faces_right) = match kind {
        1 => (SpriteId::RiotMech, 1.18, true),
        2 => (SpriteId::CyberAssassin, 0.98, true),
        3 => (SpriteId::DemonBoss, 1.32, true),
        _ => (SpriteId::TacticalGunner, 1.00, true),
    };
    let flip = if base_faces_right { facing_left } else { !facing_left };
    canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (sx * 0.42 * scale_mul) as i32, (s * 0.08).max(1.0) as i32, rgb(7, 9, 15));
    if kind == 1 {
        let dir = if facing_left { -1.0 } else { 1.0 };
        canvas.radial_glow_hd((hcx + sx * dir * 0.30) as i32, (feet_y - s * 0.54) as i32, (sx * 0.30) as i32, (s * 0.42) as i32, rgb(98, 224, 248), 0.22);
    }
    if kind == 0 && blit_anim(canvas, AnimId::SoldierWalk, frame, hcx, feet_y - bob, s * scale_mul, true, flip, None, flash) {
        return;
    }
    blit_atlas(canvas, sp, hcx, feet_y - bob, s * scale_mul, true, flip, None, flash);
}

/// 32-bit/64-bit AI Pixel-Art Hovering Security Drone with pulsing scanner eye bloom & searchlight.
pub fn draw_hd_drone(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    t: f32,
    eye_col: Rgb,
    flash: Option<Rgb>,
) {
    let s = size.clamp(7.0, 22.0);
    let sx = s * 2.0;
    let hover = (t * 4.5).sin() * s * 0.07;
    let cy = hcy + hover;
    canvas.radial_glow_hd(hcx as i32, (cy + s * 0.55) as i32, (sx * 0.36) as i32, (s * 0.45) as i32, eye_col, 0.18);
    canvas.radial_glow_hd((hcx + sx * 0.14) as i32, cy as i32, (sx * 0.30) as i32, (s * 0.26) as i32, eye_col, 0.28);
    blit_atlas(canvas, SpriteId::SecurityDrone, hcx, cy, s, false, false, None, flash);
}

/// 32-bit Gothic Vampire Survivors theme-exact animated units (`kind`: 0=Hunter, 1=VampireBat, 2=Skeleton, 3=GrimReaperBoss).
pub fn draw_hd_vampire_unit(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    kind: usize,
    phase: f32,
    facing_right: bool,
    flash: Option<Rgb>,
) {
    let s = size.clamp(7.0, 36.0);
    let sx = s * 2.0;
    let bob = (phase * 2.0).sin().abs() * s * 0.03;
    let frame = (phase.abs() * 1.4) as usize % 4;
    let (anim, sp, flip, flying) = match kind {
        0 => (AnimId::VampireHunterWalk, SpriteId::VampireHunter, !facing_right, false),
        1 => (AnimId::VampireBatFlap, SpriteId::VampireBat, !facing_right, true),
        2 => (AnimId::SkeletonWalk, SpriteId::SkeletonWarrior, !facing_right, false),
        _ => (AnimId::ReaperFloat, SpriteId::GrimReaperBoss, facing_right, true),
    };
    if !flying {
        canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (sx * 0.36) as i32, (s * 0.08).max(1.0) as i32, rgb(7, 8, 14));
    } else {
        canvas.fill_ellipse_hd(hcx as i32, (feet_y + 2.0) as i32, (sx * 0.30) as i32, 1, rgb(7, 8, 14));
    }
    if kind >= 3 {
        canvas.radial_glow_hd(hcx as i32, (feet_y - s * 0.5) as i32, (sx * 0.55) as i32, (s * 0.52) as i32, rgb(176, 86, 236), 0.26);
    }
    let y_off = if flying { (phase * 3.0).sin() * s * 0.05 } else { bob };
    if !blit_anim(canvas, anim, frame, hcx, feet_y - y_off, s, true, flip, None, flash) {
        blit_atlas(canvas, sp, hcx, feet_y - y_off, s, true, flip, None, flash);
    }
}

/// Animated 4-frame PixelLab Object State: Gothic Iron Brazier / Coal Furnace Fire Loop!
/// `intensity`: `0.0..0.25` = smoldering cold embers, `0.25..0.85` = steady hearth, `>0.85` = overdrive flare-up!
pub fn draw_hd_brazier_fire(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    intensity: f32,
    t: f32,
) {
    let s = size.clamp(7.0, 28.0);
    let inten = intensity.clamp(0.0, 1.3);
    let speed = 5.5 + inten * 5.0;
    let frame = ((t * speed) as usize) % 4;
    let flick = 0.78 + 0.22 * (t * 11.0 + hcx * 0.1).sin();
    let glow_col = if inten > 0.88 {
        rgb(255, 213, 65)
    } else if inten < 0.28 {
        rgb(180, 32, 42)
    } else {
        rgb(250, 106, 10)
    };
    if inten > 0.08 {
        canvas.radial_glow_hd(
            hcx as i32,
            (feet_y - s * 0.45) as i32,
            (s * (1.8 + inten * 1.1) * flick) as i32,
            (s * (0.95 + inten * 0.55) * flick) as i32,
            glow_col,
            (0.18 + inten * 0.22).min(0.45) * flick,
        );
    }
    let tint = if inten < 0.25 {
        Some(rgb(115, 65, 59))
    } else if inten > 0.92 {
        Some(rgb(255, 213, 65))
    } else {
        None
    };
    let draw_s = s * (0.85 + inten * 0.22);
    blit_anim(canvas, AnimId::FireBrazierLoop, frame, hcx, feet_y, draw_s, true, false, tint, None);
}

/// 32-bit Deep Space Enemy Fleet (`kind`: 0=AlienDartDown, 1=AlienBomberDown, 2=AlienCruiserDown, 3=SpacePowerCore).
pub fn draw_hd_space_enemy(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    kind: usize,
    t: f32,
    flash: Option<Rgb>,
) {
    let s = size.clamp(6.0, 26.0);
    let (sp, glow_col) = match kind {
        0 => (SpriteId::AlienDartDown, rgb(242, 92, 68)),
        1 => (SpriteId::AlienBomberDown, rgb(248, 178, 66)),
        2 => (SpriteId::AlienCruiserDown, rgb(104, 224, 250)),
        _ => (SpriteId::SpacePowerCore, rgb(252, 220, 102)),
    };
    let pulse = 0.22 + 0.12 * (t * 6.0).sin().abs();
    canvas.radial_glow_hd(hcx as i32, hcy as i32, (s * 1.15) as i32, (s * 0.62) as i32, glow_col, pulse);
    blit_atlas(canvas, sp, hcx, hcy, s, false, false, None, flash);
}

/// 32-bit Microscopic Bio-Cell AutoWar Animated Units (`kind`: 0=Macrophage, 1=VirusStriker, 2=PlasmaMicrobe, 3=MitosisBoss).
pub fn draw_hd_bio_cell(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    kind: usize,
    phase: f32,
    facing_right: bool,
    flash: Option<Rgb>,
) {
    let s = size.clamp(7.0, 28.0);
    let wobble = (phase * 2.5).sin() * 0.6;
    let frame = (phase.abs() * 1.3) as usize % 4;
    let (sp, glow_col) = match kind % 4 {
        0 => (SpriteId::BioMacrophage, rgb(74, 212, 218)),
        1 => (SpriteId::BioVirusStriker, rgb(236, 86, 82)),
        2 => (SpriteId::BioPlasmaMicrobe, rgb(168, 126, 246)),
        _ => (SpriteId::BioMitosisBoss, rgb(246, 188, 76)),
    };
    canvas.radial_glow_hd(hcx as i32, hcy as i32, (s * 1.1) as i32, (s * 0.6) as i32, glow_col, 0.20);
    if kind % 4 == 0 && blit_anim(canvas, AnimId::BioMacrophageSwim, frame, hcx, hcy + wobble, s, false, !facing_right, None, flash) {
        return;
    }
    if kind % 4 == 1 && blit_anim(canvas, AnimId::BioVirusSwim, frame, hcx, hcy + wobble, s, false, !facing_right, None, flash) {
        return;
    }
    blit_atlas(canvas, sp, hcx, hcy + wobble, s, false, !facing_right, None, flash);
}

/// 32-bit Sinister Hooded Noir Casino Dealer Bust (for Buckshot Roulette).
pub fn draw_hd_noir_dealer(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    t: f32,
    flash: Option<Rgb>,
) {
    let s = size.clamp(12.0, 40.0);
    let breathe = (t * 2.1).sin() * 0.8;
    canvas.radial_glow_hd(hcx as i32, (hcy - s * 0.08) as i32, (s * 1.4) as i32, (s * 0.75) as i32, rgb(146, 48, 62), 0.20);
    blit_atlas(canvas, SpriteId::NoirDealer, hcx, hcy + breathe, s, false, false, None, flash);
}

/// 32-bit EVA Industrial Space Astronaut Animated Walk (for Cargo & Rust).
pub fn draw_hd_astronaut(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    phase: f32,
    facing_right: bool,
) {
    let s = size.clamp(8.0, 22.0);
    let bob = (phase * 2.0).sin().abs() * s * 0.03;
    let frame = (phase.abs() * 1.2) as usize % 4;
    canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (s * 0.65) as i32, 1, rgb(8, 10, 16));
    if !blit_anim(canvas, AnimId::AstronautWalk, frame, hcx, feet_y - bob, s, true, !facing_right, None, None) {
        blit_atlas(canvas, SpriteId::EvaAstronaut, hcx, feet_y - bob, s, true, !facing_right, None, None);
    }
}

/// 32-bit Industrial Space Cargo Freighter (for Cargo & Rust).
pub fn draw_hd_freighter(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    flip_x: bool,
) {
    let s = size.clamp(7.0, 22.0);
    blit_atlas(canvas, SpriteId::CargoFreighter, hcx, hcy, s, false, flip_x, None, None);
}

/// 32-bit Cyberpunk Crimson Crystal Laser Spike Hazard (for Cyber Runner).
pub fn draw_hd_laser_spike(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    t: f32,
) {
    let s = size.clamp(7.0, 18.0);
    let pulse = 0.24 + 0.14 * (t * 7.0).sin().abs();
    canvas.radial_glow_hd(hcx as i32, (feet_y - s * 0.55) as i32, (s * 0.95) as i32, (s * 0.62) as i32, rgb(242, 68, 92), pulse);
    blit_atlas(canvas, SpriteId::CyberLaserSpike, hcx, feet_y, s, true, false, None, None);
}

/// 64-bit AI Pixel-Art Starfighter (`pointing_right` selects horizontal Interceptor vs vertical Starfighter).
pub fn draw_hd_starfighter(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    col_hi: Rgb,
    _col_lo: Rgb,
    canopy: Rgb,
    thrust: f32,
    t: f32,
    pointing_right: bool,
    flash: Option<Rgb>,
) {
    let s = size.clamp(7.0, 24.0);
    let sx = s * 2.0;
    let fl = (0.78 + 0.24 * (t * 32.0).sin()) * thrust.max(0.4);
    if pointing_right {
        canvas.radial_glow_hd((hcx - sx * 0.55) as i32, hcy as i32, (sx * 0.50 * fl) as i32, (s * 0.36 * fl) as i32, canopy, 0.42);
        // Optional subtle polarity tint when col_hi is warm solar-amber vs cool ice-cyan
        let (r, _, b) = crate::engine::unpack(col_hi);
        let tint = if r > b + 40 { Some(col_hi) } else { None };
        blit_atlas(canvas, SpriteId::InterceptorRight, hcx, hcy, s * 1.25, false, false, tint, flash);
    } else {
        canvas.radial_glow_hd(hcx as i32, (hcy + s * 0.58) as i32, (sx * 0.42 * fl) as i32, (s * 0.48 * fl) as i32, canopy, 0.44);
        let frame = ((t * 10.0) as usize) % 4;
        if !blit_anim(canvas, AnimId::StarfighterFly, frame, hcx, hcy, s * 1.25, false, false, None, flash) {
            blit_atlas(canvas, SpriteId::StarfighterUp, hcx, hcy, s * 1.25, false, false, None, flash);
        }
    }
}

/// 64-bit AI Pixel-Art Dreadnought Boss Warship (for Space Blaster / Cargo & Rust).
pub fn draw_hd_dreadnought(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    t: f32,
    flash: Option<Rgb>,
) {
    let s = size.clamp(12.0, 38.0);
    let pulse = 0.35 + 0.22 * (t * 6.0).sin().abs();
    canvas.radial_glow_hd(hcx as i32, (hcy + s * 0.14) as i32, (s * 1.1) as i32, (s * 0.55) as i32, rgb(252, 128, 56), pulse);
    blit_atlas(canvas, SpriteId::DreadnoughtBoss, hcx, hcy, s, false, false, None, flash);
}

/// 32-bit AI Pixel-Art Sawed-Off Noir Tactical Shotgun (for Buckshot Roulette).
pub fn draw_hd_shotgun(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    flip_x: bool,
    flash: Option<Rgb>,
) {
    let s = size.clamp(6.0, 22.0);
    blit_atlas(canvas, SpriteId::NoirShotgun, hcx, hcy, s, false, flip_x, None, flash);
}

/// 32-bit/64-bit AI Pixel-Art Armored Cyber-Roach Racer with per-lane metallic color tint + nitro flame cone!
pub fn draw_hd_cyber_roach(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    phase: f32,
    nitro: bool,
    body_col: Rgb,
    _hi_col: Rgb,
) {
    let s = size.clamp(6.0, 18.0);
    let sx = s * 2.0;
    let vib = (phase * 1.5).sin() * 0.55;

    canvas.fill_ellipse_hd(hcx as i32, (hcy + s * 0.42) as i32, (sx * 0.72) as i32, (s * 0.22).max(1.0) as i32, rgb(8, 8, 8));

    if nitro {
        let fl = 0.8 + 0.25 * (phase * 3.0).sin();
        canvas.radial_glow_hd((hcx - sx * 0.92) as i32, hcy as i32, (sx * 0.72 * fl) as i32, (s * 0.55) as i32, rgb(252, 168, 66), 0.58);
        let flame = [
            (hcx - sx * 0.68, hcy - s * 0.24),
            (hcx - sx * (0.76 + 0.66 * fl), hcy),
            (hcx - sx * 0.68, hcy + s * 0.24),
        ];
        canvas.fill_poly_grad_hd(&flame, rgb(255, 248, 200), rgb(242, 98, 52), None);
    }

    // Preserve native glorious copper-gold on lane 0; apply crisp luminance-preserving metallic tint on lanes 1..4!
    let (r, g, b) = crate::engine::unpack(body_col);
    let is_default_copper = r > 200 && g > 100 && g < 160 && b < 100;
    let tint = if is_default_copper { None } else { Some(body_col) };
    let frame = (phase.abs() * 1.4) as usize % 4;
    if !blit_anim(canvas, AnimId::CyberRoachScurry, frame, hcx, hcy + vib, s * 1.25, false, false, tint, None) {
        blit_atlas(canvas, SpriteId::CyberRoach, hcx, hcy + vib, s * 1.25, false, false, tint, None);
    }
}

/// 32-bit AI Pixel-Art Arctic Parka Bunker Worker Animated Walk holding glowing coal lantern!
pub fn draw_hd_worker(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    phase: f32,
    carrying: bool,
    _coat_col: Rgb,
) {
    let s = size.clamp(8.0, 20.0);
    let sx = s * 2.0;
    let bob = (phase * 2.0).sin().abs() * s * 0.03;
    let frame = (phase.abs() * 1.25) as usize % 4;
    canvas.fill_ellipse_hd(hcx as i32, feet_y as i32 + 1, (sx * 0.32) as i32, 1, rgb(8, 10, 15));
    if carrying {
        canvas.radial_glow_hd((hcx + sx * 0.12) as i32, (feet_y - s * 0.40) as i32, (sx * 0.38) as i32, (s * 0.30) as i32, rgb(250, 168, 72), 0.30);
    }
    if !blit_anim(canvas, AnimId::ArcticWorkerWalk, frame, hcx, feet_y - bob, s, true, false, None, None) {
        blit_atlas(canvas, SpriteId::ArcticWorker, hcx, feet_y - bob, s, true, false, None, None);
    }
}

/// 32-bit/64-bit AI Pixel-Art Tactical RPG / Gladiator Units:
/// `class_id`: 0=CyberKnight (4-frame animated!), 1=CyberArcher, 2=BattleMage, 3=CyberAssassin, 4=RiotMech, 5=DemonBoss.
pub fn draw_hd_gladiator(
    canvas: &mut PixelCanvas,
    hcx: f32,
    feet_y: f32,
    size: f32,
    class_id: usize,
    phase: f32,
    facing_right: bool,
    attacking: bool,
    col_hi: Rgb,
    col_accent: Rgb,
    flash: Option<Rgb>,
) {
    let s = size.clamp(9.0, 32.0);
    let sx = s * 2.0;
    let dir = if facing_right { 1.0 } else { -1.0 };
    let bob = (phase * 2.0).sin().abs() * s * 0.03;
    let lunge = if attacking { sx * dir * 0.16 } else { 0.0 };

    let (sp, mul) = match class_id % 6 {
        0 => (SpriteId::CyberKnight, 1.02),
        1 => (SpriteId::CyberArcher, 1.00),
        2 => (SpriteId::BattleMage, 1.02),
        3 => (SpriteId::CyberAssassin, 0.98),
        4 => (SpriteId::RiotMech, 1.14),
        _ => (SpriteId::DemonBoss, 1.24),
    };

    canvas.fill_ellipse_hd((hcx + lunge) as i32, feet_y as i32 + 1, (sx * 0.44 * mul) as i32, (s * 0.09).max(1.0) as i32, rgb(7, 9, 15));
    if attacking {
        canvas.radial_glow_hd((hcx + lunge + sx * dir * 0.30) as i32, (feet_y - s * 0.55) as i32, (sx * 0.42) as i32, (s * 0.38) as i32, col_accent, 0.36);
    }
    let _ = col_hi;
    if class_id % 6 == 0 {
        let frame = if attacking { ((phase.abs() * 2.4) as usize) % 4 } else { ((phase.abs() * 0.9) as usize) % 4 };
        if blit_anim(canvas, AnimId::GladiatorFight, frame, hcx + lunge, feet_y - bob, s * mul, true, !facing_right, None, flash) {
            return;
        }
    }
    blit_atlas(canvas, sp, hcx + lunge, feet_y - bob, s * mul, true, !facing_right, None, flash);
}

/// 32-bit/64-bit AI Pixel-Art Space Rocket with live volumetric plasma thruster plume!
pub fn draw_hd_rocket(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    _angle_rad: f32,
    thrust: f32,
    t: f32,
) {
    let s = size.clamp(8.0, 26.0);
    if thrust > 0.05 {
        let fl = (0.78 + 0.24 * (t * 34.0).sin()) * thrust;
        let fy = hcy + s * 0.56;
        canvas.radial_glow_hd(hcx as i32, (fy + s * 0.24) as i32, (s * 1.1 * fl) as i32, (s * 0.72 * fl) as i32, rgb(252, 148, 62), 0.52);
        let outer = [(hcx - s * 0.34, fy), (hcx, fy + s * (0.68 * fl)), (hcx + s * 0.34, fy)];
        let inner = [(hcx - s * 0.16, fy), (hcx, fy + s * (0.40 * fl)), (hcx + s * 0.16, fy)];
        canvas.fill_poly_grad_hd(&outer, rgb(248, 134, 56), rgb(218, 62, 52), None);
        canvas.fill_poly_grad_hd(&inner, rgb(255, 252, 214), rgb(252, 206, 98), None);
    }
    blit_atlas(canvas, SpriteId::SpaceRocket, hcx, hcy, s * 1.35, false, false, None, None);
}

/// 32-bit/64-bit AI Pixel-Art Brass & Titanium Abyssal Submarine with volumetric sweeping headlight cone!
pub fn draw_hd_submarine(
    canvas: &mut PixelCanvas,
    hcx: f32,
    hcy: f32,
    size: f32,
    facing_right: bool,
    t: f32,
    beam_len: f32,
) {
    let s = size.clamp(8.0, 22.0);
    let sx = s * 2.0;
    let dir = if facing_right { 1.0 } else { -1.0 };

    // Volumetric underwater headlight beam cone
    if beam_len > 4.0 {
        let bx0 = hcx + sx * dir * 0.78;
        let steps = 10;
        for i in 0..steps {
            let f = (i as f32 + 0.5) / steps as f32;
            let gx = bx0 + dir * beam_len * f;
            let rad_y = (s * (0.20 + f * 0.92)) as i32;
            canvas.radial_glow_hd(gx as i32, hcy as i32, (rad_y * 2).max(4), rad_y.max(2), rgb(176, 232, 248), (1.0 - f) * 0.24);
        }
    }
    // Rising propeller bubbles behind stern
    for k in 0..4 {
        let f = (t * 1.8 + k as f32 * 0.25).fract();
        let bx = (hcx - sx * dir * (0.85 + f * 0.65)) as i32;
        let by = (hcy + (k as f32 - 1.5) * 1.4 - f * s * 0.45) as i32;
        canvas.blend_hd(bx, by, rgb(186, 234, 250), (1.0 - f) * 0.72);
    }
    blit_atlas(canvas, SpriteId::Submarine, hcx, hcy, s * 1.15, false, !facing_right, None, None);
}

// =============================================================================
// 3. 64-Bit Chiaroscuro Noir Portrait Renderer (Real 124×62 AI Pixel Art!)
// =============================================================================

/// Renders a true 64-bit chiaroscuro-lit detective/suspect portrait from `hd_atlas.bin`
/// (`PortraitDetective`, `PortraitFemme`, `PortraitBureaucrat`, `PortraitJoker`) with live stress lamp & smoke!
pub fn draw_hd_noir_portrait(
    canvas: &mut PixelCanvas,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    seed: usize,
    stress: f32,
    t: f32,
) {
    if w < 12 || h < 10 {
        return;
    }
    let sp = match seed % 3 {
        1 => SpriteId::PortraitFemme,
        2 => SpriteId::PortraitBureaucrat,
        _ => SpriteId::PortraitDetective,
    };
    let stress_tint = if stress > 0.62 {
        Some(rgb(232, 84, 92))
    } else {
        None
    };
    blit_atlas_rect(canvas, sp, x0, y0, w, h, stress_tint);

    // Subtle live interrogation lamp pulse + animated curling cigarette smoke on detective
    if stress > 0.55 {
        let pulse = 0.14 + 0.10 * (t * 6.0).sin().abs();
        canvas.radial_glow_hd(x0 + w / 2, y0 + h / 6, w / 2, h / 3, rgb(238, 92, 98), pulse);
    }
    if seed % 3 == 0 {
        let base_x = x0 as f32 + w as f32 * 0.80;
        let base_y = y0 as f32 + h as f32 * 0.54;
        for i in 0..10 {
            let f = i as f32 / 9.0;
            let smx = base_x + (t * 2.2 + f * 4.5).sin() * 3.0;
            let smy = base_y - f * (h as f32 * 0.36);
            canvas.blend_hd(smx as i32, smy as i32, rgb(206, 214, 228), (1.0 - f) * 0.35);
        }
    }
}

// =============================================================================
// 4. 32-Bit/64-Bit AI Pixel-Art Item & Joker Icons (`hd_atlas.bin`!)
// =============================================================================

/// Blits crisp 32-bit/64-bit AI-generated pixel-art game icons natively in `540×130` HD space!
pub fn draw_hd_icon(
    canvas: &mut PixelCanvas,
    hcx: i32,
    hcy: i32,
    r_y: f32,
    kind: &str,
    t: f32,
) {
    let target_h = (r_y * 2.05).clamp(4.8, 30.0);
    let glow_r = (r_y * 1.15).max(4.0) as i32;

    if kind == "joker" {
        let h = target_h.round() as i32;
        let w = h * 2;
        blit_atlas_rect(canvas, SpriteId::PortraitJoker, hcx - w / 2, hcy - h / 2, w, h, None);
        canvas.stroke_rect_hd(hcx - w / 2, hcy - h / 2, w, h, rgb(242, 206, 112));
        return;
    }

    let (sp, glow_col) = match kind {
        "cat" => (SpriteId::IconCat, None),
        "bee" => (SpriteId::IconBee, Some(rgb(248, 206, 82))),
        "flower" => (SpriteId::IconFlower, Some(rgb(240, 114, 152))),
        "chest" => (SpriteId::IconChest, Some(rgb(246, 196, 86))),
        "key" => (SpriteId::IconKey, Some(rgb(248, 212, 98))),
        "diamond" | "gem" => (SpriteId::IconDiamond, Some(rgb(104, 224, 252))),
        "coin" | "gold" | "star" => (SpriteId::IconCoin, Some(rgb(248, 206, 88))),
        "milk" => (SpriteId::IconMilk, None),
        "emerald" => (SpriteId::IconEmerald, Some(rgb(96, 228, 152))),
        "bomb" | "mine" => (SpriteId::IconBomb, Some(rgb(246, 118, 68))),
        "crown" => (SpriteId::IconCrown, Some(rgb(250, 214, 96))),
        "skull" => (SpriteId::IconSkull, None),
        _ => (SpriteId::IconCoin, Some(rgb(246, 204, 96))),
    };

    if let Some(gc) = glow_col {
        let pulse = 0.16 + 0.08 * (t * 3.0).sin().abs();
        canvas.radial_glow_hd(hcx, hcy, glow_r * 2, glow_r, gc, pulse);
    }
    let bob = if kind == "bee" { (t * 14.0).sin() * 1.1 } else { 0.0 };
    blit_atlas(canvas, sp, hcx as f32, hcy as f32 + bob, target_h, false, false, None, None);
}
