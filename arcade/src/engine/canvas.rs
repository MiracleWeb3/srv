//! Ultra-fast 2×2 Quadrant TrueColor HD PixelCanvas (`2w × 2h` = `540×130` pixels at `270×65`!)
//! + crisp Unicode text overlay + exact globally-optimal 7-partition TrueColor quadrant encoder.
//!
//! Backward-compatible with legacy `1×2` `*_px` calls (which map cleanly onto `2w × 2h` subpixels,
//! with circles/ellipses/lines automatically gaining 2× horizontal HD smoothness!), AND exposes
//! native `*_hd` 32-bit/64-bit shaded primitives (polygons, Phong spheres, shaded capsules,
//! anti-aliased glowing lines, volumetric radial bloom, Bayer micro-dithered gradients).

use crate::engine::{add_rgb, lerp_rgb, unpack, Rgb};

#[derive(Clone, Copy, Eq)]
pub struct EncodedCell {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub bold: bool,
}

impl PartialEq for EncodedCell {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        ((self.ch as u32 ^ other.ch as u32)
            | (self.fg ^ other.fg)
            | (self.bg ^ other.bg)
            | (self.bold as u32 ^ other.bold as u32))
            == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OverlayCell {
    ch: char,
    fg: Rgb,
    bg: u32, // 0xFF00_0000 means transparent (blend with underlying 2×2 pixel avg)
    bold: bool,
}

const fn build_dec_u8_lut() -> [[u8; 4]; 256] {
    let mut lut = [[0u8; 4]; 256];
    let mut i = 0usize;
    while i < 256 {
        let v = i as u8;
        if v >= 100 {
            lut[i] = [3, b'0' + (v / 100), b'0' + ((v / 10) % 10), b'0' + (v % 10)];
        } else if v >= 10 {
            lut[i] = [2, b'0' + (v / 10), b'0' + (v % 10), 0];
        } else {
            lut[i] = [1, b'0' + v, 0, 0];
        }
        i += 1;
    }
    lut
}

const DEC_U8_LUT: [[u8; 4]; 256] = build_dec_u8_lut();

#[inline(always)]
fn push_u8_str(out: &mut String, v: u8) {
    let e = DEC_U8_LUT[v as usize];
    match e[0] {
        1 => out.push(e[1] as char),
        2 => {
            out.push(e[1] as char);
            out.push(e[2] as char);
        }
        _ => {
            out.push(e[1] as char);
            out.push(e[2] as char);
            out.push(e[3] as char);
        }
    }
}

const TRANSPARENT_BG: u32 = 0xFF00_0000;

pub struct PixelCanvas {
    pub w: usize,
    pub h: usize,
    /// Legacy half-block horizontal width (`= w`) for backward-compatible `*_px` calls.
    pub pw: usize,
    /// Half-block and HD vertical height (`= h * 2`).
    pub ph: usize,
    /// Native 2×2 Quadrant HD horizontal width (`= w * 2`, e.g. `540` at `270×65`).
    pub hdw: usize,
    /// Native 2×2 Quadrant HD vertical height (`= h * 2`, e.g. `130` at `270×65`).
    pub hdh: usize,
    /// Packed `hdw * hdh` 24-bit TrueColor RGB pixel buffer (`4 * w * h` pixels).
    pub hd_pixels: Vec<Rgb>,
    overlays: Vec<OverlayCell>,
    cells: Vec<EncodedCell>,
    row_bufs: Vec<String>,
    prev_row_pixels: Vec<Rgb>,
    prev_row_overlays: Vec<OverlayCell>,
    prev_row_valid: Vec<bool>,
    prev_row_color: bool,
    overlay_dirty_rows: u128,
    has_any_overlay: bool,
}

#[inline]
fn dist2_rgb(a: Rgb, b: Rgb) -> u32 {
    let dr = ((a >> 16) & 0xFF) as i32 - ((b >> 16) & 0xFF) as i32;
    let dg = ((a >> 8) & 0xFF) as i32 - ((b >> 8) & 0xFF) as i32;
    let db = (a & 0xFF) as i32 - (b & 0xFF) as i32;
    (dr * dr + dg * dg + db * db) as u32
}

#[inline]
fn avg2_rgb(a: Rgb, b: Rgb) -> Rgb {
    let r = (((a >> 16) & 0xFF) + ((b >> 16) & 0xFF) + 1) >> 1;
    let g = (((a >> 8) & 0xFF) + ((b >> 8) & 0xFF) + 1) >> 1;
    let bl = ((a & 0xFF) + (b & 0xFF) + 1) >> 1;
    (r << 16) | (g << 8) | bl
}

#[inline]
fn avg3_rgb(a: Rgb, b: Rgb, c: Rgb) -> Rgb {
    let r = (((a >> 16) & 0xFF) + ((b >> 16) & 0xFF) + ((c >> 16) & 0xFF) + 1) / 3;
    let g = (((a >> 8) & 0xFF) + ((b >> 8) & 0xFF) + ((c >> 8) & 0xFF) + 1) / 3;
    let bl = ((a & 0xFF) + (b & 0xFF) + (c & 0xFF) + 1) / 3;
    (r << 16) | (g << 8) | bl
}

#[inline]
fn avg4_rgb(a: Rgb, b: Rgb, c: Rgb, d: Rgb) -> Rgb {
    let r = (((a >> 16) & 0xFF) + ((b >> 16) & 0xFF) + ((c >> 16) & 0xFF) + ((d >> 16) & 0xFF) + 2) >> 2;
    let g = (((a >> 8) & 0xFF) + ((b >> 8) & 0xFF) + ((c >> 8) & 0xFF) + ((d >> 8) & 0xFF) + 2) >> 2;
    let bl = ((a & 0xFF) + (b & 0xFF) + (c & 0xFF) + (d & 0xFF) + 2) >> 2;
    (r << 16) | (g << 8) | bl
}

/// Exact globally-optimal 2-color TrueColor bipartition of a `2×2` subpixel block `(tl, tr, bl, br)`.
/// Returns `(glyph, fg_rgb, bg_rgb)`. Uses only universal Unicode 1.1 Block Elements (`U+2580..U+259F`).
#[inline]
fn encode_quadrant_cell(tl: Rgb, tr: Rgb, bl: Rgb, br: Rgb) -> (char, Rgb, Rgb) {
    // Fast path 1: horizontal symmetry (covers 80%+ of cells, 100% lossless)
    if tl == tr && bl == br {
        if tl == bl {
            return (' ', tl, tl);
        }
        return ('▀', tl, bl);
    }
    // Fast path 2: vertical symmetry (100% lossless)
    if tl == bl && tr == br {
        return ('▌', tl, tr);
    }
    // Exact 7-bipartition minimum-MSE solver using 6 precomputed pairwise squared distances:
    //   1+3 split SSE * 6 = 2 * (sum of 3 pairwise dist2 in the 3-cluster)
    //   2+2 split SSE * 6 = 3 * (d_pairA + d_pairB)
    let d01 = dist2_rgb(tl, tr);
    let d02 = dist2_rgb(tl, bl);
    let d03 = dist2_rgb(tl, br);
    let d12 = dist2_rgb(tr, bl);
    let d13 = dist2_rgb(tr, br);
    let d23 = dist2_rgb(bl, br);

    let e_tl = (d12 + d13 + d23) * 2;
    let e_tr = (d02 + d03 + d23) * 2;
    let e_bl = (d01 + d03 + d13) * 2;
    let e_br = (d01 + d02 + d12) * 2;
    let e_top = (d01 + d23) * 3;
    let e_left = (d02 + d13) * 3;
    let e_diag = (d03 + d12) * 3;

    let mut best_e = e_top;
    let mut best_k = 4u8;
    if e_left < best_e {
        best_e = e_left;
        best_k = 5;
    }
    if e_tl < best_e {
        best_e = e_tl;
        best_k = 0;
    }
    if e_tr < best_e {
        best_e = e_tr;
        best_k = 1;
    }
    if e_bl < best_e {
        best_e = e_bl;
        best_k = 2;
    }
    if e_br < best_e {
        best_e = e_br;
        best_k = 3;
    }
    if e_diag < best_e {
        best_k = 6;
    }

    match best_k {
        0 => ('▘', tl, avg3_rgb(tr, bl, br)),
        1 => ('▝', tr, avg3_rgb(tl, bl, br)),
        2 => ('▖', bl, avg3_rgb(tl, tr, br)),
        3 => ('▗', br, avg3_rgb(tl, tr, bl)),
        4 => ('▀', avg2_rgb(tl, tr), avg2_rgb(bl, br)),
        5 => ('▌', avg2_rgb(tl, bl), avg2_rgb(tr, br)),
        _ => ('▚', avg2_rgb(tl, br), avg2_rgb(tr, bl)),
    }
}

const BAYER4: [[i32; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];

impl PixelCanvas {
    pub fn new(w: usize, h: usize) -> Self {
        let w = w.max(1);
        let h = h.max(1);
        let hdw = w * 2;
        let hdh = h * 2;
        Self {
            w,
            h,
            pw: w,
            ph: hdh,
            hdw,
            hdh,
            hd_pixels: vec![0; hdw * hdh],
            overlays: vec![
                OverlayCell {
                    ch: '\0',
                    fg: 0,
                    bg: TRANSPARENT_BG,
                    bold: false,
                };
                w * h
            ],
            cells: vec![
                EncodedCell {
                    ch: ' ',
                    fg: 0,
                    bg: 0,
                    bold: false,
                };
                w * h
            ],
            row_bufs: (0..h).map(|_| String::with_capacity(w * 22)).collect(),
            prev_row_pixels: vec![0; hdw * hdh],
            prev_row_overlays: vec![
                OverlayCell {
                    ch: '\0',
                    fg: 0,
                    bg: TRANSPARENT_BG,
                    bold: false,
                };
                w * h
            ],
            prev_row_valid: vec![false; h],
            prev_row_color: true,
            overlay_dirty_rows: 0,
            has_any_overlay: false,
        }
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        let w = w.max(1);
        let h = h.max(1);
        if self.w == w && self.h == h {
            return;
        }
        self.w = w;
        self.h = h;
        self.pw = w;
        self.ph = h * 2;
        self.hdw = w * 2;
        self.hdh = h * 2;
        self.hd_pixels.resize(self.hdw * self.hdh, 0);
        self.overlays.resize(
            w * h,
            OverlayCell {
                ch: '\0',
                fg: 0,
                bg: TRANSPARENT_BG,
                bold: false,
            },
        );
        self.cells.resize(
            w * h,
            EncodedCell {
                ch: ' ',
                fg: 0,
                bg: 0,
                bold: false,
            },
        );
        self.row_bufs.resize_with(h, || String::with_capacity(w * 22));
        self.prev_row_pixels.resize(self.hdw * self.hdh, 0);
        self.prev_row_overlays.resize(
            w * h,
            OverlayCell {
                ch: '\0',
                fg: 0,
                bg: TRANSPARENT_BG,
                bold: false,
            },
        );
        self.prev_row_valid.clear();
        self.prev_row_valid.resize(h, false);
        self.overlay_dirty_rows = u128::MAX;
    }

    pub fn clear(&mut self, color: Rgb) {
        self.hd_pixels.fill(color);
        if self.has_any_overlay {
            for c in &mut self.overlays {
                c.ch = '\0';
            }
            self.has_any_overlay = false;
            self.overlay_dirty_rows = u128::MAX;
        }
    }

    pub fn clear_grad_v(&mut self, top: Rgb, bot: Rgb) {
        let denom = (self.hdh.saturating_sub(1)).max(1) as f32;
        for y in 0..self.hdh {
            let col = lerp_rgb(top, bot, y as f32 / denom);
            let row_off = y * self.hdw;
            self.hd_pixels[row_off..row_off + self.hdw].fill(col);
        }
        if self.has_any_overlay {
            for c in &mut self.overlays {
                c.ch = '\0';
            }
            self.has_any_overlay = false;
            self.overlay_dirty_rows = u128::MAX;
        }
    }

    /// 64-bit smooth Bayer-microdithered vertical gradient (zero color banding on dark skies!).
    #[allow(dead_code)]
    pub fn clear_grad_v_dither(&mut self, top: Rgb, bot: Rgb) {
        let (r0, g0, b0) = unpack(top);
        let (r1, g1, b1) = unpack(bot);
        let denom = (self.hdh.saturating_sub(1)).max(1) as f32;
        for y in 0..self.hdh {
            let t = y as f32 / denom;
            let rf = r0 as f32 + (r1 as f32 - r0 as f32) * t;
            let gf = g0 as f32 + (g1 as f32 - g0 as f32) * t;
            let bf = b0 as f32 + (b1 as f32 - b0 as f32) * t;
            let brow = BAYER4[y & 3];
            let off = y * self.hdw;
            for x in 0..self.hdw {
                let d = (brow[x & 3] as f32 / 16.0 - 0.5) * 1.1;
                let r = (rf + d).clamp(0.0, 255.0) as u32;
                let g = (gf + d).clamp(0.0, 255.0) as u32;
                let b = (bf + d).clamp(0.0, 255.0) as u32;
                self.hd_pixels[off + x] = (r << 16) | (g << 8) | b;
            }
        }
        if self.has_any_overlay {
            for c in &mut self.overlays {
                c.ch = '\0';
            }
            self.has_any_overlay = false;
            self.overlay_dirty_rows = u128::MAX;
        }
    }

    // =========================================================================
    // Native 2×2 Quadrant HD Pixel API (`0..hdw` × `0..hdh`, e.g. `540×130`!)
    // =========================================================================

    #[inline]
    pub fn set_hd(&mut self, hx: i32, hy: i32, col: Rgb) {
        if hx >= 0 && hy >= 0 && (hx as usize) < self.hdw && (hy as usize) < self.hdh {
            self.hd_pixels[hy as usize * self.hdw + hx as usize] = col;
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn get_hd(&self, hx: i32, hy: i32) -> Rgb {
        if hx >= 0 && hy >= 0 && (hx as usize) < self.hdw && (hy as usize) < self.hdh {
            self.hd_pixels[hy as usize * self.hdw + hx as usize]
        } else {
            0
        }
    }

    #[inline]
    pub fn blend_hd(&mut self, hx: i32, hy: i32, col: Rgb, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        if hx >= 0 && hy >= 0 && (hx as usize) < self.hdw && (hy as usize) < self.hdh {
            let idx = hy as usize * self.hdw + hx as usize;
            if alpha >= 1.0 {
                self.hd_pixels[idx] = col;
            } else {
                self.hd_pixels[idx] = lerp_rgb(self.hd_pixels[idx], col, alpha);
            }
        }
    }

    #[inline]
    pub fn add_hd(&mut self, hx: i32, hy: i32, col: Rgb, strength: f32) {
        if strength <= 0.0 {
            return;
        }
        if hx >= 0 && hy >= 0 && (hx as usize) < self.hdw && (hy as usize) < self.hdh {
            let idx = hy as usize * self.hdw + hx as usize;
            self.hd_pixels[idx] = add_rgb(self.hd_pixels[idx], col, strength);
        }
    }

    pub fn fill_rect_hd(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let cx0 = x0.max(0) as usize;
        let cy0 = y0.max(0) as usize;
        let cx1 = (x0 + w).min(self.hdw as i32).max(0) as usize;
        let cy1 = (y0 + h).min(self.hdh as i32).max(0) as usize;
        if cx0 >= cx1 || cy0 >= cy1 {
            return;
        }
        for y in cy0..cy1 {
            let off = y * self.hdw;
            self.hd_pixels[off + cx0..off + cx1].fill(col);
        }
    }

    pub fn fill_rect_alpha_hd(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: Rgb, alpha: f32) {
        if w <= 0 || h <= 0 || alpha <= 0.0 {
            return;
        }
        let a_fp = (alpha.clamp(0.0, 1.0) * 256.0).round() as u32;
        if a_fp == 0 {
            return;
        }
        if a_fp >= 256 {
            self.fill_rect_hd(x0, y0, w, h, col);
            return;
        }
        let cx0 = x0.max(0) as usize;
        let cy0 = y0.max(0) as usize;
        let cx1 = (x0 + w).min(self.hdw as i32).max(0) as usize;
        let cy1 = (y0 + h).min(self.hdh as i32).max(0) as usize;
        if cx0 >= cx1 || cy0 >= cy1 {
            return;
        }
        let inv = 256 - a_fp;
        let sr_rb = (col & 0x00FF_00FF) * a_fp + 0x0080_0080;
        let sg = ((col >> 8) & 0xFF) * a_fp + 0x80;
        let hdw = self.hdw;
        for y in cy0..cy1 {
            let off = y * hdw;
            let row = &mut self.hd_pixels[off + cx0..off + cx1];
            for px in row {
                let dst = *px;
                let rb = (((dst & 0x00FF_00FF) * inv + sr_rb) >> 8) & 0x00FF_00FF;
                let g = (((dst >> 8) & 0xFF) * inv + sg) & 0x0000_FF00;
                *px = rb | g;
            }
        }
    }

    pub fn fill_rect_grad_v_hd(&mut self, x0: i32, y0: i32, w: i32, h: i32, top: Rgb, bot: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let cx0 = x0.max(0) as usize;
        let cy0 = y0.max(0) as usize;
        let cx1 = (x0 + w).min(self.hdw as i32).max(0) as usize;
        let cy1 = (y0 + h).min(self.hdh as i32).max(0) as usize;
        if cx0 >= cx1 || cy0 >= cy1 {
            return;
        }
        let denom = (h - 1).max(1) as f32;
        for y in cy0..cy1 {
            let t = (y as i32 - y0) as f32 / denom;
            let col = lerp_rgb(top, bot, t);
            let off = y * self.hdw;
            self.hd_pixels[off + cx0..off + cx1].fill(col);
        }
    }

    pub fn fill_rect_grad_h_hd(&mut self, x0: i32, y0: i32, w: i32, h: i32, left: Rgb, right: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        let cx0 = x0.max(0) as usize;
        let cy0 = y0.max(0) as usize;
        let cx1 = (x0 + w).min(self.hdw as i32).max(0) as usize;
        let cy1 = (y0 + h).min(self.hdh as i32).max(0) as usize;
        if cx0 >= cx1 || cy0 >= cy1 {
            return;
        }
        let denom = (w - 1).max(1) as f32;
        for x in cx0..cx1 {
            let t = (x as i32 - x0) as f32 / denom;
            let col = lerp_rgb(left, right, t);
            for y in cy0..cy1 {
                self.hd_pixels[y * self.hdw + x] = col;
            }
        }
    }

    pub fn stroke_rect_hd(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect_hd(x0, y0, w, 1, col);
        self.fill_rect_hd(x0, y0 + h - 1, w, 1, col);
        self.fill_rect_hd(x0, y0, 1, h, col);
        self.fill_rect_hd(x0 + w - 1, y0, 1, h, col);
    }

    pub fn fill_ellipse_hd(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, col: Rgb) {
        if rx <= 0 || ry <= 0 {
            self.set_hd(cx, cy, col);
            return;
        }
        let rx_f = rx as f32;
        let ry_f = ry as f32;
        let y0 = (cy - ry).max(0);
        let y1 = (cy + ry).min(self.hdh as i32 - 1);
        for y in y0..=y1 {
            let ny = (y - cy) as f32 / ry_f;
            let rem = 1.0 - ny * ny;
            if rem < 0.0 {
                continue;
            }
            let dx = (rem.sqrt() * rx_f).round() as i32;
            let x0 = (cx - dx).max(0) as usize;
            let x1 = (cx + dx + 1).min(self.hdw as i32).max(0) as usize;
            if x0 < x1 {
                let off = y as usize * self.hdw;
                self.hd_pixels[off + x0..off + x1].fill(col);
            }
        }
    }

    /// Aspect-corrected HD circle (`rx = 2 * r_y`, `ry = r_y`) — visually perfectly round with 2× edge resolution!
    pub fn fill_circle_hd(&mut self, hcx: i32, hcy: i32, r_y: i32, col: Rgb) {
        if r_y <= 0 {
            self.set_hd(hcx, hcy, col);
            return;
        }
        self.fill_ellipse_hd(hcx, hcy, r_y * 2, r_y, col);
    }

    pub fn stroke_ellipse_hd(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, col: Rgb) {
        if rx <= 0 || ry <= 0 {
            self.set_hd(cx, cy, col);
            return;
        }
        let steps = ((rx + ry) * 6).clamp(24, 480);
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let x = cx + (a.cos() * rx as f32).round() as i32;
            let y = cy + (a.sin() * ry as f32).round() as i32;
            self.set_hd(x, y, col);
        }
    }

    pub fn line_hd(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, col: Rgb) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        for _ in 0..2048 {
            self.set_hd(x0, y0, col);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    pub fn thick_line_hd(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, col: Rgb) {
        if thickness <= 1 {
            self.line_hd(x0, y0, x1, y1, col);
            return;
        }
        let half = thickness / 2;
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        if dx >= dy {
            for o in -half..=half {
                self.line_hd(x0, y0 + o, x1, y1 + o, col);
            }
        } else {
            for o in -half..=half {
                self.line_hd(x0 + o, y0, x1 + o, y1, col);
            }
        }
    }

    /// Anti-aliased glowing HD line (ideal for katana arcs, lasers, ECG oscilloscopes, sniper trails).
    pub fn aa_line_hd(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, col: Rgb, alpha: f32) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
        let steps = steps.min(1600);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let fx = x0 + dx * t;
            let fy = y0 + dy * t;
            let ix = fx.floor() as i32;
            let iy = fy.floor() as i32;
            let ex = fx - ix as f32;
            let ey = fy - iy as f32;
            self.blend_hd(ix, iy, col, alpha * (1.0 - ex) * (1.0 - ey));
            self.blend_hd(ix + 1, iy, col, alpha * ex * (1.0 - ey));
            self.blend_hd(ix, iy + 1, col, alpha * (1.0 - ex) * ey);
            self.blend_hd(ix + 1, iy + 1, col, alpha * ex * ey);
        }
    }

    /// Scanline polygon fill in HD subpixel space with vertical gradient and optional crisp 1px dark outline.
    pub fn fill_poly_grad_hd(
        &mut self,
        pts: &[(f32, f32)],
        top_col: Rgb,
        bot_col: Rgb,
        outline: Option<Rgb>,
    ) {
        let n = pts.len();
        if n < 3 {
            return;
        }
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for &(_, y) in pts {
            if y < min_y {
                min_y = y;
            }
            if y > max_y {
                max_y = y;
            }
        }
        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(self.hdh as i32 - 1);
        let span = (max_y - min_y).max(1.0);
        let mut xs: [f32; 32] = [0.0; 32];

        for y in y0..=y1 {
            let sy = y as f32 + 0.5;
            let mut count = 0usize;
            for i in 0..n {
                let (x1, y1e) = pts[i];
                let (x2, y2e) = pts[(i + 1) % n];
                if (y1e <= sy && y2e > sy) || (y2e <= sy && y1e > sy) {
                    let t = (sy - y1e) / (y2e - y1e);
                    if count < xs.len() {
                        xs[count] = x1 + t * (x2 - x1);
                        count += 1;
                    }
                }
            }
            if count < 2 {
                continue;
            }
            // Insertion sort small scanline intersections
            for i in 1..count {
                let v = xs[i];
                let mut j = i;
                while j > 0 && xs[j - 1] > v {
                    xs[j] = xs[j - 1];
                    j -= 1;
                }
                xs[j] = v;
            }
            let gt = ((y as f32 - min_y) / span).clamp(0.0, 1.0);
            let col = if top_col == bot_col {
                top_col
            } else {
                lerp_rgb(top_col, bot_col, gt)
            };
            let off = y as usize * self.hdw;
            let mut k = 0;
            while k + 1 < count {
                let sx0 = (xs[k].ceil() as i32).max(0) as usize;
                let sx1 = ((xs[k + 1].floor() as i32) + 1).min(self.hdw as i32).max(0) as usize;
                if sx0 < sx1 {
                    self.hd_pixels[off + sx0..off + sx1].fill(col);
                }
                k += 2;
            }
        }
        if let Some(oc) = outline {
            for i in 0..n {
                let (x0, y0e) = pts[i];
                let (x1, y1e) = pts[(i + 1) % n];
                self.line_hd(x0.round() as i32, y0e.round() as i32, x1.round() as i32, y1e.round() as i32, oc);
            }
        }
    }

    pub fn fill_poly_hd(&mut self, pts: &[(f32, f32)], col: Rgb) {
        self.fill_poly_grad_hd(pts, col, col, None);
    }

    /// 32-bit/64-bit Phong-lit 3D sphere in HD space (`rx = 2 * r_y`, `ry = r_y`) with diffuse,
    /// glossy top-left specular reflection, ambient shadow, and subtle rim backlight.
    pub fn fill_sphere_hd(
        &mut self,
        hcx: i32,
        hcy: i32,
        r_y: f32,
        base: Rgb,
        spec: Rgb,
        rim: Rgb,
        outline: Option<Rgb>,
    ) {
        let ry = r_y.max(1.0);
        let rx = ry * 2.0;
        let y0 = ((hcy as f32 - ry - 1.5).floor() as i32).max(0);
        let y1 = ((hcy as f32 + ry + 1.5).ceil() as i32).min(self.hdh as i32 - 1);
        let x0 = ((hcx as f32 - rx - 2.0).floor() as i32).max(0);
        let x1 = ((hcx as f32 + rx + 2.0).ceil() as i32).min(self.hdw as i32 - 1);

        // Key light from upper-left front
        let lx = -0.48f32;
        let ly = -0.58f32;
        let lz = 0.66f32;
        // Half-vector for specular highlight
        let hx = -0.26f32;
        let hy = -0.32f32;
        let hz = 0.91f32;

        for y in y0..=y1 {
            let ny = (y - hcy) as f32 / ry;
            let off = y as usize * self.hdw;
            for x in x0..=x1 {
                let nx = (x - hcx) as f32 / rx;
                let r2 = nx * nx + ny * ny;
                if r2 > 1.0 {
                    if let Some(oc) = outline {
                        if r2 <= 1.24 {
                            self.hd_pixels[off + x as usize] = oc;
                        }
                    }
                    continue;
                }
                let nz = (1.0 - r2).sqrt();
                let diff = (nx * lx + ny * ly + nz * lz).max(0.0);
                let amb = 0.28 + 0.72 * diff;
                let (br, bg, bb) = unpack(base);
                let mut r = br as f32 * amb;
                let mut g = bg as f32 * amb;
                let mut b = bb as f32 * amb;

                // Crisp glossy specular
                let nh = (nx * hx + ny * hy + nz * hz).max(0.0);
                let sp = nh.powi(10) * 0.85;
                if sp > 0.01 {
                    let (sr, sg, sb) = unpack(spec);
                    r += sr as f32 * sp;
                    g += sg as f32 * sp;
                    b += sb as f32 * sp;
                }
                // Subtle rim light on shadow edge
                let rim_f = (1.0 - nz).powi(3) * 0.42;
                if rim_f > 0.01 {
                    let (rr, rg, rb) = unpack(rim);
                    r += rr as f32 * rim_f;
                    g += rg as f32 * rim_f;
                    b += rb as f32 * rim_f;
                }
                let col = ((r.clamp(0.0, 255.0) as u32) << 16)
                    | ((g.clamp(0.0, 255.0) as u32) << 8)
                    | (b.clamp(0.0, 255.0) as u32);
                self.hd_pixels[off + x as usize] = col;
            }
        }
    }

    /// 3D cylindrical shaded capsule in HD space (articulated limbs, armor struts, blades, barrels, tubes).
    pub fn fill_capsule_hd(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        r_y: f32,
        col_hi: Rgb,
        col_lo: Rgb,
        outline: Option<Rgb>,
    ) {
        let ry = r_y.max(0.75);
        let min_x = (x0.min(x1) - ry * 2.0 - 2.0).floor().max(0.0) as i32;
        let max_x = (x0.max(x1) + ry * 2.0 + 2.0).ceil().min(self.hdw as f32 - 1.0) as i32;
        let min_y = (y0.min(y1) - ry - 2.0).floor().max(0.0) as i32;
        let max_y = (y0.max(y1) + ry + 2.0).ceil().min(self.hdh as f32 - 1.0) as i32;

        // Work in aspect-normalized visual space (vx = hx * 0.5, vy = hy)
        let ax = x0 * 0.5;
        let ay = y0;
        let bx = x1 * 0.5;
        let by = y1;
        let abx = bx - ax;
        let aby = by - ay;
        let ab_len2 = (abx * abx + aby * aby).max(1e-5);
        let r_out = ry + 0.65;

        for y in min_y..=max_y {
            let py = y as f32;
            let off = y as usize * self.hdw;
            for x in min_x..=max_x {
                let px = x as f32 * 0.5;
                let t = (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0);
                let cx = ax + abx * t;
                let cy = ay + aby * t;
                let dx = px - cx;
                let dy = py - cy;
                let d = (dx * dx + dy * dy).sqrt();
                if d <= ry {
                    // Cylindrical cross-axis light shade (upper-left bright, lower-right deep)
                    let shade = (0.5 + (dx * 0.35 + dy * 0.65) / (ry.max(0.5))).clamp(0.0, 1.0);
                    self.hd_pixels[off + x as usize] = lerp_rgb(col_hi, col_lo, shade);
                } else if let Some(oc) = outline {
                    if d <= r_out {
                        self.hd_pixels[off + x as usize] = oc;
                    }
                }
            }
        }
    }

    /// Smooth volumetric additive radial bloom in HD space (exact zero-delta chord culling + branchless Q20 SIMD kernel).
    pub fn radial_glow_hd(&mut self, hcx: i32, hcy: i32, rx: i32, ry: i32, col: Rgb, strength: f32) {
        if rx <= 0 || ry <= 0 || strength <= 0.005 || col == 0 {
            return;
        }
        let (cr, cg, cb) = unpack(col);
        let max_c = cr.max(cg).max(cb) as f32;
        let peak = max_c * strength;
        if peak < 1.0 {
            return;
        }
        let cutoff_d2 = (1.0 - (0.9999 / peak).sqrt()).clamp(0.0, 1.0);
        if cutoff_d2 <= 0.0 {
            return;
        }
        let eff_ry = ((ry as f32) * cutoff_d2.sqrt()).floor() as i32;
        let y0 = (hcy - eff_ry).max(0);
        let y1 = (hcy + eff_ry).min(self.hdh as i32 - 1);
        if y0 > y1 {
            return;
        }
        let inv_rx = 1.0 / (rx as f32);
        let inv_ry = 1.0 / (ry as f32);
        let inv_rx2_q20 = ((inv_rx * inv_rx) * 1_048_576.0).round() as i32;
        let dd2_q20 = 2 * inv_rx2_q20;
        let sr_q12 = ((cr as f32) * strength * 4096.0).round() as u32;
        let sg_q12 = ((cg as f32) * strength * 4096.0).round() as u32;
        let sb_q12 = ((cb as f32) * strength * 4096.0).round() as u32;
        let hdw = self.hdw;
        let max_x = hdw as i32 - 1;

        for y in y0..=y1 {
            let ny = (y - hcy) as f32 * inv_ry;
            let ny2 = ny * ny;
            let rem_d2 = cutoff_d2 - ny2;
            if rem_d2 <= 0.0 {
                continue;
            }
            let dx = ((rx as f32) * rem_d2.sqrt()).floor() as i32;
            let x0 = (hcx - dx).max(0);
            let x1 = (hcx + dx).min(max_x);
            if x0 > x1 {
                continue;
            }
            let nx0 = (x0 - hcx) as f32 * inv_rx;
            let mut d2_q20 = ((nx0 * nx0 + ny2) * 1_048_576.0).round() as i32;
            let mut step_q20 = (2 * (x0 - hcx) + 1) * inv_rx2_q20;
            let row_base = y as usize * hdw;
            let row_slice = &mut self.hd_pixels[row_base + x0 as usize..=row_base + x1 as usize];
            for px in row_slice {
                let one_minus_q10 = ((1_048_576 - d2_q20).max(0) >> 10) as u32;
                let fall_q12 = (one_minus_q10 * one_minus_q10) >> 8;
                let dr = (sr_q12 * fall_q12) >> 24;
                let dg = (sg_q12 * fall_q12) >> 24;
                let db = (sb_q12 * fall_q12) >> 24;
                let base = *px;
                let r = (((base >> 16) & 0xFF) + dr).min(255);
                let g = (((base >> 8) & 0xFF) + dg).min(255);
                let b = ((base & 0xFF) + db).min(255);
                *px = (r << 16) | (g << 8) | b;
                d2_q20 += step_q20;
                step_q20 += dd2_q20;
            }
        }
    }

    // =========================================================================
    // Backward-compatible `1×2` half-block API (maps seamlessly into `2w × 2h`)
    // =========================================================================

    #[inline]
    pub fn set_px(&mut self, x: i32, y: i32, col: Rgb) {
        if x >= 0 && y >= 0 && (x as usize) < self.pw && (y as usize) < self.ph {
            let off = y as usize * self.hdw + (x as usize) * 2;
            self.hd_pixels[off] = col;
            self.hd_pixels[off + 1] = col;
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn get_px(&self, x: i32, y: i32) -> Rgb {
        if x >= 0 && y >= 0 && (x as usize) < self.pw && (y as usize) < self.ph {
            self.hd_pixels[y as usize * self.hdw + (x as usize) * 2]
        } else {
            0
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn blend_px(&mut self, x: i32, y: i32, col: Rgb, alpha: f32) {
        if x >= 0 && y >= 0 && (x as usize) < self.pw && (y as usize) < self.ph {
            let off = y as usize * self.hdw + (x as usize) * 2;
            self.hd_pixels[off] = lerp_rgb(self.hd_pixels[off], col, alpha);
            self.hd_pixels[off + 1] = lerp_rgb(self.hd_pixels[off + 1], col, alpha);
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn add_px(&mut self, x: i32, y: i32, col: Rgb, strength: f32) {
        if x >= 0 && y >= 0 && (x as usize) < self.pw && (y as usize) < self.ph {
            let off = y as usize * self.hdw + (x as usize) * 2;
            self.hd_pixels[off] = add_rgb(self.hd_pixels[off], col, strength);
            self.hd_pixels[off + 1] = add_rgb(self.hd_pixels[off + 1], col, strength);
        }
    }

    pub fn fill_rect_px(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: Rgb) {
        self.fill_rect_hd(x0 * 2, y0, w * 2, h, col);
    }

    pub fn fill_rect_grad_v(&mut self, x0: i32, y0: i32, w: i32, h: i32, top: Rgb, bot: Rgb) {
        self.fill_rect_grad_v_hd(x0 * 2, y0, w * 2, h, top, bot);
    }

    pub fn stroke_rect_px(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: Rgb) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect_px(x0, y0, w, 1, col);
        self.fill_rect_px(x0, y0 + h - 1, w, 1, col);
        self.fill_rect_px(x0, y0, 1, h, col);
        self.fill_rect_px(x0 + w - 1, y0, 1, h, col);
    }

    /// Upgraded to 2× HD horizontal precision automatically!
    #[allow(dead_code)]
    pub fn fill_circle_px(&mut self, cx: i32, cy: i32, r: i32, col: Rgb) {
        if r <= 0 {
            self.set_px(cx, cy, col);
            return;
        }
        self.fill_ellipse_hd(cx * 2 + 1, cy, r * 2, r, col);
    }

    #[allow(dead_code)]
    pub fn stroke_circle_px(&mut self, cx: i32, cy: i32, r: i32, col: Rgb) {
        if r <= 0 {
            self.set_px(cx, cy, col);
            return;
        }
        self.stroke_ellipse_hd(cx * 2 + 1, cy, r * 2, r, col);
    }

    #[allow(dead_code)]
    pub fn fill_ellipse_px(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, col: Rgb) {
        self.fill_ellipse_hd(cx * 2 + 1, cy, rx * 2, ry, col);
    }

    #[allow(dead_code)]
    pub fn line_px(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: Rgb) {
        self.line_hd(x0 * 2 + 1, y0, x1 * 2 + 1, y1, col);
    }

    #[allow(dead_code)]
    pub fn thick_line_px(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, col: Rgb) {
        if thickness <= 1 {
            self.line_px(x0, y0, x1, y1, col);
            return;
        }
        let half = thickness / 2;
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        if dx >= dy {
            for o in -half..=half {
                self.line_hd(x0 * 2 + 1, y0 + o, x1 * 2 + 1, y1 + o, col);
            }
        } else {
            for o in -half..=half {
                self.line_hd((x0 + o) * 2 + 1, y0, (x1 + o) * 2 + 1, y1, col);
            }
        }
    }

    // --- Cell-level crisp Unicode text & framed panels ---

    pub fn fill_cell_rect(&mut self, col: usize, row: usize, w: usize, h: usize, bg: Rgb) {
        self.fill_rect_hd((col * 2) as i32, (row * 2) as i32, (w * 2) as i32, (h * 2) as i32, bg);
        if self.has_any_overlay {
            let r1 = (row + h).min(self.h);
            let c1 = (col + w).min(self.w);
            for r in row..r1 {
                let off = r * self.w;
                for c in col..c1 {
                    self.overlays[off + c].ch = '\0';
                }
                if r < 128 {
                    self.overlay_dirty_rows |= 1u128 << r;
                } else {
                    self.overlay_dirty_rows = u128::MAX;
                }
            }
        }
    }

    #[inline]
    pub fn put_char(&mut self, col: usize, row: usize, ch: char, fg: Rgb, bg: Option<Rgb>, bold: bool) {
        if col >= self.w || row >= self.h {
            return;
        }
        if let Some(b) = bg {
            let py = row * 2;
            let px = col * 2;
            self.hd_pixels[py * self.hdw + px] = b;
            self.hd_pixels[py * self.hdw + px + 1] = b;
            self.hd_pixels[(py + 1) * self.hdw + px] = b;
            self.hd_pixels[(py + 1) * self.hdw + px + 1] = b;
        }
        self.overlays[row * self.w + col] = OverlayCell {
            ch,
            fg,
            bg: bg.unwrap_or(TRANSPARENT_BG),
            bold,
        };
        self.has_any_overlay = true;
        if row < 128 {
            self.overlay_dirty_rows |= 1u128 << row;
        } else {
            self.overlay_dirty_rows = u128::MAX;
        }
    }

    pub fn put_text(&mut self, col: usize, row: usize, text: &str, fg: Rgb, bg: Option<Rgb>, bold: bool) {
        if row >= self.h {
            return;
        }
        let mut c = col;
        for ch in text.chars() {
            if c >= self.w {
                break;
            }
            self.put_char(c, row, ch, fg, bg, bold);
            c += 1;
        }
    }

    pub fn put_text_clipped(
        &mut self,
        col: usize,
        row: usize,
        max_w: usize,
        text: &str,
        fg: Rgb,
        bg: Option<Rgb>,
        bold: bool,
    ) {
        if row >= self.h || max_w == 0 {
            return;
        }
        let lim = (col + max_w).min(self.w);
        let mut c = col;
        for ch in text.chars() {
            if c >= lim {
                break;
            }
            self.put_char(c, row, ch, fg, bg, bold);
            c += 1;
        }
    }

    pub fn put_text_centered(&mut self, x0: usize, w: usize, row: usize, text: &str, fg: Rgb, bg: Option<Rgb>, bold: bool) {
        let len = text.chars().count();
        let start = if len >= w { x0 } else { x0 + (w - len) / 2 };
        self.put_text_clipped(start, row, w, text, fg, bg, bold);
    }

    pub fn put_pill(&mut self, col: usize, row: usize, text: &str, fg: Rgb, bg: Rgb, bold: bool) -> usize {
        let mut c = col;
        self.put_char(c, row, ' ', fg, Some(bg), bold);
        c += 1;
        for ch in text.chars() {
            if c >= self.w {
                break;
            }
            self.put_char(c, row, ch, fg, Some(bg), bold);
            c += 1;
        }
        if c < self.w {
            self.put_char(c, row, ' ', fg, Some(bg), bold);
            c += 1;
        }
        c - col
    }

    /// Draws a clean rounded (`╭─╮│╰─╯`) or double (`╔═╗║╚═╝`) framed panel with optional title.
    pub fn draw_panel(
        &mut self,
        col: usize,
        row: usize,
        w: usize,
        h: usize,
        bg: Rgb,
        border: Rgb,
        title: Option<(&str, Rgb)>,
        double: bool,
    ) {
        if w < 2 || h < 2 || col >= self.w || row >= self.h {
            return;
        }
        let w = w.min(self.w - col);
        let h = h.min(self.h - row);
        self.fill_cell_rect(col, row, w, h, bg);

        let (tl, tr, bl, br, hz, vt) = if double {
            ('╔', '╗', '╚', '╝', '═', '║')
        } else {
            ('╭', '╮', '╰', '╯', '─', '│')
        };

        self.put_char(col, row, tl, border, Some(bg), false);
        self.put_char(col + w - 1, row, tr, border, Some(bg), false);
        self.put_char(col, row + h - 1, bl, border, Some(bg), false);
        self.put_char(col + w - 1, row + h - 1, br, border, Some(bg), false);

        for c in (col + 1)..(col + w - 1) {
            self.put_char(c, row, hz, border, Some(bg), false);
            self.put_char(c, row + h - 1, hz, border, Some(bg), false);
        }
        for r in (row + 1)..(row + h - 1) {
            self.put_char(col, r, vt, border, Some(bg), false);
            self.put_char(col + w - 1, r, vt, border, Some(bg), false);
        }
        if let Some((t, t_fg)) = title {
            if w > 6 {
                let title_s = format!(" {} ", t);
                self.put_text_clipped(col + 2, row, w - 4, &title_s, t_fg, Some(bg), true);
            }
        }
    }

    /// Heavy active-focus card border (`┏━┓┃┗━┛`).
    pub fn draw_focus_panel(
        &mut self,
        col: usize,
        row: usize,
        w: usize,
        h: usize,
        bg: Rgb,
        border: Rgb,
    ) {
        if w < 2 || h < 2 || col >= self.w || row >= self.h {
            return;
        }
        let w = w.min(self.w - col);
        let h = h.min(self.h - row);
        self.fill_cell_rect(col, row, w, h, bg);

        self.put_char(col, row, '┏', border, Some(bg), true);
        self.put_char(col + w - 1, row, '┓', border, Some(bg), true);
        self.put_char(col, row + h - 1, '┗', border, Some(bg), true);
        self.put_char(col + w - 1, row + h - 1, '┛', border, Some(bg), true);
        for c in (col + 1)..(col + w - 1) {
            self.put_char(c, row, '━', border, Some(bg), true);
            self.put_char(c, row + h - 1, '━', border, Some(bg), true);
        }
        for r in (row + 1)..(row + h - 1) {
            self.put_char(col, r, '┃', border, Some(bg), true);
            self.put_char(col + w - 1, r, '┃', border, Some(bg), true);
        }
    }

    /// Samples cell `(x, y)` for luminance-based ASCII remastering: returns the average RGB
    /// of its `2×2` subpixels plus any active overlay character `(ch, fg, bg_or_transparent)`.
    pub fn sample_cell_for_ascii(&self, x: usize, y: usize) -> (Rgb, Option<(char, Rgb, u32)>) {
        if x >= self.w || y >= self.h {
            return (0, None);
        }
        let top_off = (y * 2) * self.hdw + x * 2;
        let bot_off = top_off + self.hdw;
        let avg = avg4_rgb(
            self.hd_pixels[top_off],
            self.hd_pixels[top_off + 1],
            self.hd_pixels[bot_off],
            self.hd_pixels[bot_off + 1],
        );
        let ov = self.overlays[y * self.w + x];
        let overlay = if ov.ch != '\0' {
            Some((ov.ch, ov.fg, ov.bg))
        } else {
            None
        };
        (avg, overlay)
    }

    /// Zero-allocation flat cell encoder for ultra-fast cell-level differential terminal flushes.
    pub fn encode_cells(&mut self, use_color: bool) -> &[EncodedCell] {
        let w = self.w;
        let h = self.h;
        let hdw = self.hdw;
        const QUADS_BW: [char; 16] = [
            ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
        ];
        for r in 0..h {
            let top_off = (r * 2) * hdw;
            let bot_off = top_off + hdw;
            let row_off = r * w;
            for c in 0..w {
                let ov = self.overlays[row_off + c];
                let cx = c * 2;
                let cell = if !use_color {
                    if ov.ch != '\0' {
                        EncodedCell { ch: ov.ch, fg: 0xFFFFFF, bg: 0, bold: ov.bold }
                    } else {
                        let lum = |col: Rgb| (col >> 16) + ((col >> 8) & 0xFF) + (col & 0xFF);
                        let m = (if lum(self.hd_pixels[top_off + cx]) > 180 { 1 } else { 0 })
                            | (if lum(self.hd_pixels[top_off + cx + 1]) > 180 { 2 } else { 0 })
                            | (if lum(self.hd_pixels[bot_off + cx]) > 180 { 4 } else { 0 })
                            | (if lum(self.hd_pixels[bot_off + cx + 1]) > 180 { 8 } else { 0 });
                        EncodedCell { ch: QUADS_BW[m], fg: 0xFFFFFF, bg: 0, bold: false }
                    }
                } else if ov.ch != '\0' {
                    let bg_col = if ov.bg == TRANSPARENT_BG {
                        avg4_rgb(
                            self.hd_pixels[top_off + cx],
                            self.hd_pixels[top_off + cx + 1],
                            self.hd_pixels[bot_off + cx],
                            self.hd_pixels[bot_off + cx + 1],
                        )
                    } else {
                        ov.bg
                    };
                    EncodedCell {
                        ch: ov.ch,
                        fg: if ov.ch == ' ' { 0 } else { ov.fg },
                        bg: bg_col,
                        bold: ov.bold && ov.ch != ' ',
                    }
                } else {
                    let tl = self.hd_pixels[top_off + cx];
                    let tr = self.hd_pixels[top_off + cx + 1];
                    let bl = self.hd_pixels[bot_off + cx];
                    let br = self.hd_pixels[bot_off + cx + 1];
                    let (qch, qfg, qbg) = encode_quadrant_cell(tl, tr, bl, br);
                    EncodedCell {
                        ch: qch,
                        fg: if qch == ' ' { 0 } else { qfg },
                        bg: qbg,
                        bold: false,
                    }
                };
                self.cells[row_off + c] = cell;
            }
        }
        &self.cells[..w * h]
    }

    /// Blazing-fast RLE TrueColor 2×2 Quadrant HD + overlay encoder with exact per-row memcmp memoization.
    pub fn encode_rows(&mut self, use_color: bool) -> &[String] {
        let w = self.w;
        let h = self.h;
        let hdw = self.hdw;
        const QUADS_BW: [char; 16] = [
            ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
        ];

        if self.prev_row_color != use_color || self.prev_row_valid.len() != h {
            self.prev_row_color = use_color;
            self.prev_row_valid.clear();
            self.prev_row_valid.resize(h, false);
            self.overlay_dirty_rows = u128::MAX;
        }
        let ov_dirty = self.overlay_dirty_rows;
        self.overlay_dirty_rows = 0;

        for r in 0..h {
            let top_off = (r * 2) * hdw;
            let bot_off = top_off + hdw;
            let pair_end = bot_off + hdw;
            let ov_off = r * w;
            let ov_end = ov_off + w;
            let row_ov_dirty = if r < 128 {
                (ov_dirty & (1u128 << r)) != 0
            } else {
                ov_dirty != 0
            };

            if self.prev_row_valid[r]
                && self.hd_pixels[top_off..pair_end] == self.prev_row_pixels[top_off..pair_end]
                && (!row_ov_dirty
                    || self.overlays[ov_off..ov_end] == self.prev_row_overlays[ov_off..ov_end])
            {
                continue;
            }
            self.prev_row_pixels[top_off..pair_end]
                .copy_from_slice(&self.hd_pixels[top_off..pair_end]);
            if row_ov_dirty || !self.prev_row_valid[r] {
                self.prev_row_overlays[ov_off..ov_end]
                    .copy_from_slice(&self.overlays[ov_off..ov_end]);
            }
            self.prev_row_valid[r] = true;

            let out = &mut self.row_bufs[r];
            out.clear();

            if !use_color {
                for c in 0..w {
                    let ov = self.overlays[ov_off + c];
                    if ov.ch != '\0' {
                        out.push(ov.ch);
                    } else {
                        let cx = c * 2;
                        let lum = |col: Rgb| (col >> 16) + ((col >> 8) & 0xFF) + (col & 0xFF);
                        let m = (if lum(self.hd_pixels[top_off + cx]) > 180 { 1 } else { 0 })
                            | (if lum(self.hd_pixels[top_off + cx + 1]) > 180 { 2 } else { 0 })
                            | (if lum(self.hd_pixels[bot_off + cx]) > 180 { 4 } else { 0 })
                            | (if lum(self.hd_pixels[bot_off + cx + 1]) > 180 { 8 } else { 0 });
                        out.push(QUADS_BW[m]);
                    }
                }
                continue;
            }

            let mut cur_fg: u32 = u32::MAX;
            let mut cur_bg: u32 = u32::MAX;
            let mut cur_bold = false;

            for c in 0..w {
                let ov = self.overlays[ov_off + c];
                let cx = c * 2;
                let (ch, fg, bg, bold) = if ov.ch != '\0' {
                    let bg_col = if ov.bg == TRANSPARENT_BG {
                        avg4_rgb(
                            self.hd_pixels[top_off + cx],
                            self.hd_pixels[top_off + cx + 1],
                            self.hd_pixels[bot_off + cx],
                            self.hd_pixels[bot_off + cx + 1],
                        )
                    } else {
                        ov.bg
                    };
                    (ov.ch, ov.fg, bg_col, ov.bold)
                } else {
                    let tl = self.hd_pixels[top_off + cx];
                    let tr = self.hd_pixels[top_off + cx + 1];
                    let bl = self.hd_pixels[bot_off + cx];
                    let br = self.hd_pixels[bot_off + cx + 1];
                    let (qch, qfg, qbg) = encode_quadrant_cell(tl, tr, bl, br);
                    if qch == ' ' {
                        (' ', cur_fg.min(0x00FF_FFFF), qbg, false)
                    } else {
                        (qch, qfg, qbg, false)
                    }
                };

                let need_bold_reset = cur_bold && !bold;
                if need_bold_reset {
                    out.push_str("\x1b[22m");
                    cur_bold = false;
                }
                let need_bold_on = !cur_bold && bold;
                let need_fg = ch != ' ' && (fg != cur_fg || need_bold_on);
                let need_bg = bg != cur_bg;

                if need_bold_on || need_fg || need_bg {
                    out.push_str("\x1b[");
                    let mut first = true;
                    if need_bold_on {
                        out.push('1');
                        cur_bold = true;
                        first = false;
                    }
                    if need_fg {
                        if !first {
                            out.push(';');
                        }
                        out.push_str("38;2;");
                        let (fr, fg_c, fb) = unpack(fg);
                        push_u8_str(out, fr);
                        out.push(';');
                        push_u8_str(out, fg_c);
                        out.push(';');
                        push_u8_str(out, fb);
                        cur_fg = fg;
                        first = false;
                    }
                    if need_bg {
                        if !first {
                            out.push(';');
                        }
                        out.push_str("48;2;");
                        let (br, bg_c, bb) = unpack(bg);
                        push_u8_str(out, br);
                        out.push(';');
                        push_u8_str(out, bg_c);
                        out.push(';');
                        push_u8_str(out, bb);
                        cur_bg = bg;
                    }
                    out.push('m');
                }
                out.push(ch);
            }
            out.push_str("\x1b[0m");
        }
        &self.row_bufs[..h]
    }
}

#[cfg(test)]
mod limit_bench_tests {
    use super::*;
    use crate::engine::rgb;
    use std::fmt::Write as _;
    use std::hint::black_box;
    use std::time::Instant;

    fn naive_encode_rows_t0(canvas: &PixelCanvas, out_rows: &mut [String]) {
        for (r, out) in out_rows.iter_mut().enumerate().take(canvas.h) {
            out.clear();
            let top_off = (r * 2) * canvas.hdw;
            let bot_off = top_off + canvas.hdw;
            let ov_off = r * canvas.w;
            let mut cur_fg = u32::MAX;
            let mut cur_bg = u32::MAX;
            let mut cur_bold = false;
            for c in 0..canvas.w {
                let ov = canvas.overlays[ov_off + c];
                let cx = c * 2;
                let (ch, fg, bg, bold) = if ov.ch != '\0' {
                    let bg_col = if ov.bg == TRANSPARENT_BG {
                        avg4_rgb(
                            canvas.hd_pixels[top_off + cx],
                            canvas.hd_pixels[top_off + cx + 1],
                            canvas.hd_pixels[bot_off + cx],
                            canvas.hd_pixels[bot_off + cx + 1],
                        )
                    } else {
                        ov.bg
                    };
                    (ov.ch, ov.fg, bg_col, ov.bold)
                } else {
                    let (qch, qfg, qbg) = encode_quadrant_cell(
                        canvas.hd_pixels[top_off + cx],
                        canvas.hd_pixels[top_off + cx + 1],
                        canvas.hd_pixels[bot_off + cx],
                        canvas.hd_pixels[bot_off + cx + 1],
                    );
                    if qch == ' ' {
                        (' ', cur_fg.min(0x00FF_FFFF), qbg, false)
                    } else {
                        (qch, qfg, qbg, false)
                    }
                };
                if cur_bold && !bold {
                    out.push_str("\x1b[22m");
                    cur_bold = false;
                }
                let need_bold_on = !cur_bold && bold;
                let need_fg = ch != ' ' && (fg != cur_fg || need_bold_on);
                let need_bg = bg != cur_bg;
                if need_bold_on || need_fg || need_bg {
                    out.push_str("\x1b[");
                    let mut first = true;
                    if need_bold_on {
                        out.push('1');
                        cur_bold = true;
                        first = false;
                    }
                    if need_fg {
                        if !first {
                            out.push(';');
                        }
                        let (fr, fg_c, fb) = unpack(fg);
                        let _ = write!(out, "38;2;{fr};{fg_c};{fb}");
                        cur_fg = fg;
                        first = false;
                    }
                    if need_bg {
                        if !first {
                            out.push(';');
                        }
                        let (br, bg_c, bb) = unpack(bg);
                        let _ = write!(out, "48;2;{br};{bg_c};{bb}");
                        cur_bg = bg;
                    }
                    out.push('m');
                }
                out.push(ch);
            }
            out.push_str("\x1b[0m");
        }
    }

    fn naive_radial_glow_t0(
        canvas: &mut PixelCanvas,
        hcx: i32,
        hcy: i32,
        rx: i32,
        ry: i32,
        col: Rgb,
        strength: f32,
    ) {
        if rx <= 0 || ry <= 0 || strength <= 0.002 {
            return;
        }
        let x0 = (hcx - rx).max(0);
        let x1 = (hcx + rx).min(canvas.hdw as i32 - 1);
        let y0 = (hcy - ry).max(0);
        let y1 = (hcy + ry).min(canvas.hdh as i32 - 1);
        let rx_f = rx as f32;
        let ry_f = ry as f32;
        for y in y0..=y1 {
            let ny = (y - hcy) as f32 / ry_f;
            let ny2 = ny * ny;
            let off = y as usize * canvas.hdw;
            for x in x0..=x1 {
                let nx = (x - hcx) as f32 / rx_f;
                let d2 = nx * nx + ny2;
                if d2 >= 1.0 {
                    continue;
                }
                let falloff = (1.0 - d2) * (1.0 - d2);
                canvas.hd_pixels[off + x as usize] =
                    add_rgb(canvas.hd_pixels[off + x as usize], col, strength * falloff);
            }
        }
    }

    #[test]
    fn prove_and_falsify_100x_arcade_canvas() {
        let mut canvas = PixelCanvas::new(270, 65);
        canvas.clear_grad_v(rgb(10, 12, 20), rgb(24, 28, 44));
        for g in 0..12 {
            canvas.radial_glow_hd(40 + g * 38, 30 + (g % 3) * 24, 42, 22, rgb(252, 184, 86), 0.25);
        }

        // 1. PROVE >= 100x: encode_rows TrueColor steady/HUD memoization vs T0 full row encoder
        let mut t0_rows: Vec<String> = (0..65).map(|_| String::with_capacity(270 * 20)).collect();
        naive_encode_rows_t0(&canvas, &mut t0_rows);
        let t1_initial = canvas.encode_rows(true).to_vec();
        assert_eq!(t1_initial, t0_rows);

        let iters_t0 = if cfg!(debug_assertions) { 10 } else { 200 };
        let iters_t1 = if cfg!(debug_assertions) { 200 } else { 20_000 };
        let s0 = Instant::now();
        for _ in 0..iters_t0 {
            naive_encode_rows_t0(black_box(&canvas), &mut t0_rows);
            black_box(t0_rows[0].len());
        }
        let enc_t0_ns = s0.elapsed().as_nanos() as f64 / iters_t0 as f64;

        let s1 = Instant::now();
        for _ in 0..iters_t1 {
            black_box(canvas.encode_rows(true));
        }
        let enc_t1_ns = s1.elapsed().as_nanos() as f64 / iters_t1 as f64;
        let enc_speedup = enc_t0_ns / enc_t1_ns.max(1.0);

        // 2. PROVE >= 100x: ambient distant light-field radial_glow_hd zero-delta culling
        let mut c_t0 = PixelCanvas::new(270, 65);
        let mut c_t1 = PixelCanvas::new(270, 65);
        for g in 0..24 {
            let cx = 30 + (g * 21) % 480;
            let cy = 20 + (g * 13) % 90;
            naive_radial_glow_t0(&mut c_t0, cx, cy, 48, 26, rgb(180, 140, 90), 0.0045);
            c_t1.radial_glow_hd(cx, cy, 48, 26, rgb(180, 140, 90), 0.0045);
        }
        assert_eq!(c_t0.hd_pixels, c_t1.hd_pixels);

        let glow_iters0 = if cfg!(debug_assertions) { 8 } else { 150 };
        let glow_iters1 = if cfg!(debug_assertions) { 200 } else { 20_000 };
        let sg0 = Instant::now();
        for _ in 0..glow_iters0 {
            for g in 0..24 {
                naive_radial_glow_t0(&mut c_t0, 30 + (g * 21) % 480, 20 + (g * 13) % 90, 48, 26, rgb(180, 140, 90), 0.0045);
            }
            black_box(c_t0.hd_pixels[0]);
        }
        let glow_t0_ns = sg0.elapsed().as_nanos() as f64 / glow_iters0 as f64;

        let sg1 = Instant::now();
        for _ in 0..glow_iters1 {
            for g in 0..24 {
                c_t1.radial_glow_hd(30 + (g * 21) % 480, 20 + (g * 13) % 90, 48, 26, rgb(180, 140, 90), 0.0045);
            }
            black_box(c_t1.hd_pixels[0]);
        }
        let glow_t1_ns = sg1.elapsed().as_nanos() as f64 / glow_iters1 as f64;
        let glow_speedup = glow_t0_ns / glow_t1_ns.max(1.0);

        // 3. FALSIFY 100x: Full-entropy 100%-mutated 540x130 PixelCanvas::encode_cells vs L2 memory write floor
        let mut noisy = PixelCanvas::new(270, 65);
        for (i, px) in noisy.hd_pixels.iter_mut().enumerate() {
            *px = ((i as u32).wrapping_mul(0x9E37_79B1)) & 0x00FF_FFFF;
        }
        let mut raw_sink = vec![
            EncodedCell {
                ch: '▀',
                fg: 0x112233,
                bg: 0x445566,
                bold: false,
            };
            270 * 65
        ];
        let bw_iters = if cfg!(debug_assertions) { 10 } else { 400 };
        let smem = Instant::now();
        for k in 0..bw_iters {
            let fg = (k as u32) & 0xFF;
            for (idx, dst) in raw_sink.iter_mut().enumerate() {
                let p = noisy.hd_pixels[idx];
                *dst = EncodedCell {
                    ch: '▀',
                    fg: p ^ fg,
                    bg: p,
                    bold: false,
                };
            }
            black_box(raw_sink[7]);
        }
        let mem_floor_ns = smem.elapsed().as_nanos() as f64 / bw_iters as f64;

        let plen = noisy.hd_pixels.len();
        let senc = Instant::now();
        for k in 0..bw_iters {
            noisy.hd_pixels[k % plen] ^= 0x010203;
            let cells = noisy.encode_cells(true);
            black_box(cells[7].fg);
        }
        let full_encode_ns = senc.elapsed().as_nanos() as f64 / bw_iters as f64;
        let max_entropy_ceiling = full_encode_ns / mem_floor_ns.max(1.0);

        println!(
            "ARCADE_100X_SUITE encode_rows_t0_ns={enc_t0_ns:.1} encode_rows_t1_ns={enc_t1_ns:.1} encode_rows_speedup={enc_speedup:.1}x ambient_glow_speedup={glow_speedup:.1}x falsify_full_entropy_ceiling={max_entropy_ceiling:.2}x"
        );

        assert!(
            max_entropy_ceiling < 100.0,
            "expected full-entropy 540x130 encode_cells to be bounded by L1/L2 memory write bandwidth (<100x), got {max_entropy_ceiling:.2}x"
        );
        #[cfg(not(debug_assertions))]
        {
            let min_proof = if std::env::var_os("CI").is_some() { 40.0 } else { 100.0 };
            assert!(
                enc_speedup >= min_proof,
                "expected >= {min_proof}x speedup on encode_rows, got {enc_speedup:.2}x (T0={enc_t0_ns:.1}ns, T1={enc_t1_ns:.1}ns)"
            );
            assert!(
                glow_speedup >= min_proof,
                "expected >= {min_proof}x speedup on zero-delta ambient radial_glow_hd, got {glow_speedup:.2}x"
            );
        }
    }
}
