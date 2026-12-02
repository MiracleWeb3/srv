//! Ultra-fast 32-bit/64-bit AI-generated Pixel-Art Sprite Atlas (`hd_atlas.bin`).
//! Stores up to 255 TrueColor RGB shades per sprite at native `2×2` Quadrant HD aspect (`540×130`),
//! decoded once on startup in <1ms via `OnceLock`, and blitted with zero allocations at 60 FPS!

#![allow(dead_code)]

use crate::engine::canvas::PixelCanvas;
use crate::engine::{lerp_rgb, rgb, unpack, Rgb};
use std::sync::OnceLock;

static ATLAS_BYTES: &[u8] = include_bytes!("../assets/hd_atlas.bin");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum SpriteId {
    // Sheet 1: Arcade Heroes & Enemies
    CyberRunner = 0,
    Samurai = 1,
    RiotMech = 2,
    SecurityDrone = 3,
    // Sheet 2: Sci-Fi Vehicles & Bosses
    StarfighterUp = 4,
    DreadnoughtBoss = 5,
    CyberRoach = 6,
    Submarine = 7,
    // Sheet 3: RPG Units & Rocket
    CyberKnight = 8,
    BattleMage = 9,
    ArcticWorker = 10,
    SpaceRocket = 11,
    // Sheet 4: 64-Bit Chiaroscuro Noir Portraits & Balatro Joker
    PortraitDetective = 12,
    PortraitFemme = 13,
    PortraitBureaucrat = 14,
    PortraitJoker = 15,
    // Sheet 5: Icons Set A
    IconCat = 16,
    IconBee = 17,
    IconFlower = 18,
    IconChest = 19,
    IconKey = 20,
    IconDiamond = 21,
    // Sheet 6: Icons Set B
    IconCoin = 22,
    IconMilk = 23,
    IconEmerald = 24,
    IconBomb = 25,
    IconCrown = 26,
    IconSkull = 27,
    // Sheet 7: Arcade & RPG Extras
    TacticalGunner = 28,
    CyberAssassin = 29,
    CyberArcher = 30,
    DemonBoss = 31,
    // Sheet 8: Action Poses & Props
    CyberRunnerJump = 32,
    SamuraiSlash = 33,
    InterceptorRight = 34,
    NoirShotgun = 35,
}

struct AtlasSprite {
    w: usize,
    h: usize,
    palette: Vec<Rgb>, // index 0 = unused (transparent), 1..=N = TrueColor RGB
    indices: Vec<u8>,  // w * h palette indices (0 = transparent)
}

struct Atlas {
    sprites: Vec<AtlasSprite>,
}

static ATLAS: OnceLock<Atlas> = OnceLock::new();

fn read_u16(b: &[u8], off: usize) -> u16 {
    if off + 2 > b.len() {
        return 0;
    }
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    if off + 4 > b.len() {
        return 0;
    }
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn load_atlas() -> Atlas {
    let b = ATLAS_BYTES;
    if b.len() < 6 || &b[0..4] != b"SHDA" {
        return Atlas { sprites: Vec::new() };
    }
    let count = read_u16(b, 4) as usize;
    let mut sprites = Vec::with_capacity(count);
    for i in 0..count {
        let off = read_u32(b, 6 + i * 4) as usize;
        if off + 9 > b.len() {
            sprites.push(AtlasSprite { w: 0, h: 0, palette: Vec::new(), indices: Vec::new() });
            continue;
        }
        let w = read_u16(b, off) as usize;
        let h = read_u16(b, off + 2) as usize;
        let pal_len = b[off + 4] as usize;
        let pal_off = off + 5;
        let rle_hdr = pal_off + pal_len * 3;
        if rle_hdr + 4 > b.len() {
            sprites.push(AtlasSprite { w: 0, h: 0, palette: Vec::new(), indices: Vec::new() });
            continue;
        }
        let mut palette = Vec::with_capacity(pal_len + 1);
        palette.push(0); // 0 = transparent
        for p in 0..pal_len {
            let po = pal_off + p * 3;
            palette.push(rgb(b[po], b[po + 1], b[po + 2]));
        }
        let rle_len = read_u32(b, rle_hdr) as usize;
        let rle_start = rle_hdr + 4;
        let rle_end = (rle_start + rle_len).min(b.len());
        let rle = &b[rle_start..rle_end];

        let total = w * h;
        let mut indices = Vec::with_capacity(total);
        let mut pos = 0usize;
        while pos < rle.len() && indices.len() < total {
            let tag = rle[pos];
            pos += 1;
            if tag < 128 {
                let run = (tag as usize) + 1;
                let avail = run.min(rle.len() - pos).min(total - indices.len());
                indices.extend_from_slice(&rle[pos..pos + avail]);
                pos += avail;
            } else {
                let run = ((tag - 128) as usize) + 2;
                if pos >= rle.len() {
                    break;
                }
                let val = rle[pos];
                pos += 1;
                let avail = run.min(total - indices.len());
                indices.resize(indices.len() + avail, val);
            }
        }
        indices.resize(total, 0);
        sprites.push(AtlasSprite { w, h, palette, indices });
    }
    Atlas { sprites }
}

#[inline]
fn get_sprite(id: SpriteId) -> Option<&'static AtlasSprite> {
    let atlas = ATLAS.get_or_init(load_atlas);
    atlas.sprites.get(id as usize).filter(|s| s.w > 0 && s.h > 0)
}

#[inline]
fn apply_tint(base: Rgb, tint: Rgb) -> Rgb {
    let (r, g, b) = unpack(base);
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    // Keep dark outlines and pure bright highlights/eyes crisp!
    if max_c < 46 {
        return base;
    }
    let lum = (r as f32 * 0.30 + g as f32 * 0.59 + b as f32 * 0.11) / 255.0;
    let sat = if max_c > 0 { (max_c - min_c) as f32 / max_c as f32 } else { 0.0 };
    if sat < 0.14 && lum > 0.78 {
        return base;
    }
    let (tr, tg, tb) = unpack(tint);
    let shade = (lum * 1.38).clamp(0.18, 1.25);
    let nr = ((tr as f32 * shade).clamp(0.0, 255.0)) as u8;
    let ng = ((tg as f32 * shade).clamp(0.0, 255.0)) as u8;
    let nb = ((tb as f32 * shade).clamp(0.0, 255.0)) as u8;
    lerp_rgb(base, rgb(nr, ng, nb), 0.76)
}

/// Blits a 32-bit/64-bit AI-generated sprite from `hd_atlas.bin` into `PixelCanvas` HD space (`540×130`).
/// - `target_h`: desired height in HD rows (width automatically preserves exact sprite aspect ratio!)
/// - `anchor_bottom`: if `true`, `anchor_y` is the bottom feet/base row; if `false`, `anchor_y` is vertical center.
/// Returns `true` if the sprite was present and drawn.
pub fn blit_atlas(
    canvas: &mut PixelCanvas,
    id: SpriteId,
    hcx: f32,
    anchor_y: f32,
    target_h: f32,
    anchor_bottom: bool,
    flip_x: bool,
    tint: Option<Rgb>,
    flash: Option<Rgb>,
) -> bool {
    let Some(sp) = get_sprite(id) else {
        return false;
    };
    let dst_h = target_h.round().max(3.0) as i32;
    let dst_w = ((sp.w as f32 / sp.h as f32) * dst_h as f32).round().max(4.0) as i32;
    let x0 = hcx.round() as i32 - dst_w / 2;
    let y0 = if anchor_bottom {
        anchor_y.round() as i32 - dst_h
    } else {
        anchor_y.round() as i32 - dst_h / 2
    };

    let sw = sp.w as i32;
    let sh = sp.h as i32;
    let cy0 = y0.max(0);
    let cy1 = (y0 + dst_h).min(canvas.hdh as i32);
    let cx0 = x0.max(0);
    let cx1 = (x0 + dst_w).min(canvas.hdw as i32);
    if cx0 >= cx1 || cy0 >= cy1 {
        return true;
    }

    let hdw = canvas.hdw;
    for dy in cy0..cy1 {
        let sy = (((dy - y0) * sh) / dst_h).clamp(0, sh - 1) as usize;
        let src_row = sy * sp.w;
        let dst_row = dy as usize * hdw;
        for dx in cx0..cx1 {
            let mut sx = (((dx - x0) * sw) / dst_w).clamp(0, sw - 1);
            if flip_x {
                sx = sw - 1 - sx;
            }
            let idx = sp.indices[src_row + sx as usize] as usize;
            if idx == 0 {
                continue;
            }
            let mut col = sp.palette[idx];
            if let Some(t) = tint {
                col = apply_tint(col, t);
            }
            if let Some(f) = flash {
                col = lerp_rgb(col, f, 0.72);
            }
            canvas.hd_pixels[dst_row + dx as usize] = col;
        }
    }
    true
}

/// Blits a full-bleed 64-bit portrait sprite (`PortraitDetective`, `PortraitFemme`, `PortraitBureaucrat`, `PortraitJoker`)
/// scaled cleanly to fill the exact HD rectangle `(x0, y0, w, h)` with aspect-preserving center crop!
pub fn blit_atlas_rect(
    canvas: &mut PixelCanvas,
    id: SpriteId,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    tint: Option<Rgb>,
) -> bool {
    let Some(sp) = get_sprite(id) else {
        return false;
    };
    if w <= 2 || h <= 2 {
        return false;
    }
    let cx0 = x0.max(0);
    let cy0 = y0.max(0);
    let cx1 = (x0 + w).min(canvas.hdw as i32);
    let cy1 = (y0 + h).min(canvas.hdh as i32);
    if cx0 >= cx1 || cy0 >= cy1 {
        return true;
    }

    // Center-crop preserving visual aspect (both dst and src are already in 2:1 HD space!)
    let src_ar = sp.w as f32 / sp.h as f32;
    let dst_ar = w as f32 / h as f32;
    let (u0, u_span, v0, v_span) = if dst_ar > src_ar {
        let vs = src_ar / dst_ar;
        (0.0, 1.0, (1.0 - vs) * 0.5, vs)
    } else {
        let us = dst_ar / src_ar;
        ((1.0 - us) * 0.5, us, 0.0, 1.0)
    };

    let hdw = canvas.hdw;
    for dy in cy0..cy1 {
        let vf = v0 + ((dy - y0) as f32 + 0.5) / h as f32 * v_span;
        let sy = ((vf * sp.h as f32) as usize).min(sp.h - 1);
        let src_row = sy * sp.w;
        let dst_row = dy as usize * hdw;
        for dx in cx0..cx1 {
            let uf = u0 + ((dx - x0) as f32 + 0.5) / w as f32 * u_span;
            let sx = ((uf * sp.w as f32) as usize).min(sp.w - 1);
            let idx = sp.indices[src_row + sx] as usize;
            if idx == 0 {
                continue;
            }
            let mut col = sp.palette[idx];
            if let Some(t) = tint {
                col = lerp_rgb(col, t, 0.25);
            }
            canvas.hd_pixels[dst_row + dx as usize] = col;
        }
    }
    true
}
