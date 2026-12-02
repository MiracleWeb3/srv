//! Ultra-fast 32-bit/64-bit AI-generated Pixel-Art Sprite Atlas (`hd_atlas.bin` — 52 theme-matched sprites!).
//! Stores up to 255 TrueColor RGB shades per sprite at native `2×2` Quadrant HD aspect (`540×130`),
//! decoded once on startup in <1ms via `OnceLock`, and blitted with zero allocations using
//! outline-preserving area-filtered downsampling so silhouettes stay razor-sharp at EVERY zoom level!

#![allow(dead_code)]

use crate::engine::canvas::PixelCanvas;
use crate::engine::{lerp_rgb, rgb, unpack, Rgb};
use std::sync::OnceLock;

static ATLAS_BYTES: &[u8] = include_bytes!("../assets/hd_atlas.bin");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum SpriteId {
    // Sheet 1: Arcade Heroes & Enemies (0..3)
    CyberRunner = 0,
    Samurai = 1,
    RiotMech = 2,
    SecurityDrone = 3,
    // Sheet 2: Sci-Fi Vehicles & Bosses (4..7)
    StarfighterUp = 4,
    DreadnoughtBoss = 5,
    CyberRoach = 6,
    Submarine = 7,
    // Sheet 3: RPG Units & Rocket (8..11)
    CyberKnight = 8,
    BattleMage = 9,
    ArcticWorker = 10,
    SpaceRocket = 11,
    // Sheet 4: 64-Bit Chiaroscuro Noir Portraits & Balatro Joker (12..15)
    PortraitDetective = 12,
    PortraitFemme = 13,
    PortraitBureaucrat = 14,
    PortraitJoker = 15,
    // Sheet 5: Icons Set A (16..21)
    IconCat = 16,
    IconBee = 17,
    IconFlower = 18,
    IconChest = 19,
    IconKey = 20,
    IconDiamond = 21,
    // Sheet 6: Icons Set B (22..27)
    IconCoin = 22,
    IconMilk = 23,
    IconEmerald = 24,
    IconBomb = 25,
    IconCrown = 26,
    IconSkull = 27,
    // Sheet 7: Arcade & RPG Extras (28..31)
    TacticalGunner = 28,
    CyberAssassin = 29,
    CyberArcher = 30,
    DemonBoss = 31,
    // Sheet 8: Action Poses & Props (32..35)
    CyberRunnerJump = 32,
    SamuraiSlash = 33,
    InterceptorRight = 34,
    NoirShotgun = 35,
    // Sheet 9: Gothic Vampire Survivors Pack (36..39)
    VampireHunter = 36,
    VampireBat = 37,
    SkeletonWarrior = 38,
    GrimReaperBoss = 39,
    // Sheet 10: Deep Space Enemy Fleet Pack (40..43)
    AlienDartDown = 40,
    AlienBomberDown = 41,
    AlienCruiserDown = 42,
    SpacePowerCore = 43,
    // Sheet 11: Microscopic Bio-Cell AutoWar Pack (44..47)
    BioMacrophage = 44,
    BioVirusStriker = 45,
    BioPlasmaMicrobe = 46,
    BioMitosisBoss = 47,
    // Sheet 12: Buckshot Dealer, EVA Crew, Cargo Freighter & Cyber Hazard (48..51)
    NoirDealer = 48,
    EvaAstronaut = 49,
    CargoFreighter = 50,
    CyberLaserSpike = 51,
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
/// Uses **outline-preserving area-filtered downsampling** when `dst < src` so visors, faces, weapons
/// and crisp dark silhouettes NEVER shred into pixel noise at zoomed-out sizes!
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
    let dst_h = target_h.round().max(4.0) as i32;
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
    let downsample = dst_h < sh || dst_w < sw;

    for dy in cy0..cy1 {
        let dst_row = dy as usize * hdw;
        if !downsample {
            let sy = (((dy - y0) * sh) / dst_h).clamp(0, sh - 1) as usize;
            let src_row = sy * sp.w;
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
        } else {
            // Outline-preserving box-filter area downsampling (prevents skipping eyes/weapons/outlines!)
            let sy0 = (((dy - y0) * sh) / dst_h).clamp(0, sh - 1);
            let sy1 = ((((dy - y0 + 1) * sh) + dst_h - 1) / dst_h).clamp(sy0 + 1, sh);
            for dx in cx0..cx1 {
                let raw_x0 = (((dx - x0) * sw) / dst_w).clamp(0, sw - 1);
                let raw_x1 = ((((dx - x0 + 1) * sw) + dst_w - 1) / dst_w).clamp(raw_x0 + 1, sw);
                let (sx0, sx1) = if flip_x {
                    (sw - raw_x1, sw - raw_x0)
                } else {
                    (raw_x0, raw_x1)
                };

                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                let mut opaque = 0u32;
                let mut total = 0u32;
                let mut darkest = u32::MAX;
                let mut darkest_col = 0u32;

                for sy in sy0..sy1 {
                    let row_off = sy as usize * sp.w;
                    for sx in sx0..sx1 {
                        total += 1;
                        let idx = sp.indices[row_off + sx as usize] as usize;
                        if idx == 0 {
                            continue;
                        }
                        let c = sp.palette[idx];
                        let (r, g, b) = unpack(c);
                        let lum = r as u32 + g as u32 + b as u32;
                        if lum < darkest {
                            darkest = lum;
                            darkest_col = c;
                        }
                        sr += r as u32;
                        sg += g as u32;
                        sb += b as u32;
                        opaque += 1;
                    }
                }
                if opaque == 0 || opaque * 2 < total {
                    continue;
                }
                // Preserve crisp 1px dark silhouette edge where opaque meets transparent!
                let mut col = if opaque < total && darkest < 120 {
                    darkest_col
                } else {
                    rgb((sr / opaque) as u8, (sg / opaque) as u8, (sb / opaque) as u8)
                };
                if let Some(t) = tint {
                    col = apply_tint(col, t);
                }
                if let Some(f) = flash {
                    col = lerp_rgb(col, f, 0.72);
                }
                canvas.hd_pixels[dst_row + dx as usize] = col;
            }
        }
    }
    true
}

/// Blits a full-bleed 64-bit portrait sprite scaled cleanly to fill `(x0, y0, w, h)` with area-filtered clarity!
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
        let vf0 = v0 + ((dy - y0) as f32 / h as f32) * v_span;
        let vf1 = v0 + ((dy - y0 + 1) as f32 / h as f32) * v_span;
        let sy0 = ((vf0 * sp.h as f32) as usize).min(sp.h - 1);
        let sy1 = ((vf1 * sp.h as f32).ceil() as usize).clamp(sy0 + 1, sp.h);
        let dst_row = dy as usize * hdw;
        for dx in cx0..cx1 {
            let uf0 = u0 + ((dx - x0) as f32 / w as f32) * u_span;
            let uf1 = u0 + ((dx - x0 + 1) as f32 / w as f32) * u_span;
            let sx0 = ((uf0 * sp.w as f32) as usize).min(sp.w - 1);
            let sx1 = ((uf1 * sp.w as f32).ceil() as usize).clamp(sx0 + 1, sp.w);
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut cnt = 0u32;
            for sy in sy0..sy1 {
                let srow = sy * sp.w;
                for sx in sx0..sx1 {
                    let idx = sp.indices[srow + sx] as usize;
                    if idx != 0 {
                        let (r, g, b) = unpack(sp.palette[idx]);
                        sr += r as u32;
                        sg += g as u32;
                        sb += b as u32;
                        cnt += 1;
                    }
                }
            }
            if cnt == 0 {
                continue;
            }
            let mut col = rgb((sr / cnt) as u8, (sg / cnt) as u8, (sb / cnt) as u8);
            if let Some(t) = tint {
                col = lerp_rgb(col, t, 0.25);
            }
            canvas.hd_pixels[dst_row + dx as usize] = col;
        }
    }
    true
}
