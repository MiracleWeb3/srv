use alacritty_terminal::vte::ansi::CursorShape;
use gpui::{
    fill, outline, point, px, relative, size, App, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, ShapedLine, SharedString, StrikethroughStyle,
    Style, TextRun, UnderlineStyle, Window,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use crate::terminal::emulator::{CellStyle, PredictionState, Side, SnapshotCell, TerminalSnapshot};
use crate::theme;

struct BgSpan {
    row: usize,
    col_start: usize,
    col_len: usize,
    color: (u8, u8, u8),
}

struct SelSpan {
    row: usize,
    col_start: usize,
    col_len: usize,
}

struct PtrRowCacheEntry {
    frame_gen: u64,
    default_bg: (u8, u8, u8),
    _keep_alive: Arc<[SnapshotCell]>,
    bg_spans: Vec<(usize, usize, (u8, u8, u8))>,
    sel_spans: Vec<(usize, usize)>,
    shaped: Option<ShapedLine>,
}

/// Content-addressed + pointer-memoized GPU text shaping cache: scrolling shifts rows
/// without losing cached `ShapedLine` entries, while undamaged `Arc<[SnapshotCell]>` rows
/// skip per-cell span scans and hashing altogether.
#[derive(Default)]
pub struct RowShapeCache {
    font_size_bits: u32,
    line_height_bits: u32,
    font_family: String,
    cell_width: Pixels,
    line_height: Pixels,
    last_bounds: Bounds<Pixels>,
    last_pad_x: Pixels,
    last_pad_y: Pixels,
    frame_gen: u64,
    by_hash: HashMap<u64, (u64, ShapedLine)>,
    by_ptr: HashMap<usize, PtrRowCacheEntry>,
}

impl RowShapeCache {
    pub fn invalidate(&mut self) {
        self.font_size_bits = 0;
        self.line_height_bits = 0;
        self.font_family.clear();
        self.by_hash.clear();
        self.by_ptr.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.by_hash.is_empty() && self.by_ptr.is_empty()
    }

    pub fn clear_entries(&mut self) {
        self.by_hash = HashMap::new();
        self.by_ptr = HashMap::new();
    }

    /// Returns measured `(cell_width, line_height)` in pixels, falling back to font metrics before first paint.
    pub fn cell_metrics_px(&self, font_size: Pixels, line_height_mult: f32) -> (f32, f32) {
        let lh_mult = line_height_mult.clamp(1.10, 1.60);
        let cw = f32::from(self.cell_width);
        let lh = f32::from(self.line_height);
        if self.font_size_bits == f32::from(font_size).to_bits()
            && self.line_height_bits == lh_mult.to_bits()
            && cw >= 1.0
            && lh >= 1.0
        {
            (cw, lh)
        } else {
            let fs = f32::from(font_size);
            ((fs * 0.6).max(3.5), (fs * lh_mult).round().max(7.0))
        }
    }

    /// Maps a window-space pointer position to 1-based terminal `(col, row)` cell coordinates.
    pub fn cell_coords_1based(
        &self,
        pos: gpui::Point<Pixels>,
        cols: usize,
        rows: usize,
    ) -> (usize, usize) {
        let cw = f32::from(self.cell_width);
        let lh = f32::from(self.line_height);
        if cw < 1.0 || lh < 1.0 || f32::from(self.last_bounds.size.width) < 1.0 {
            return ((cols / 2).max(1), (rows / 2).max(1));
        }
        let rel_x = f32::from(pos.x - self.last_bounds.origin.x - self.last_pad_x).max(0.0);
        let rel_y = f32::from(pos.y - self.last_bounds.origin.y - self.last_pad_y).max(0.0);
        let col = ((rel_x / cw).floor() as usize + 1).clamp(1, cols.max(1));
        let row = ((rel_y / lh).floor() as usize + 1).clamp(1, rows.max(1));
        (col, row)
    }

    pub fn cell_coords_and_side(
        &self,
        pos: gpui::Point<Pixels>,
        cols: usize,
        rows: usize,
    ) -> (usize, usize, Side) {
        let cw = f32::from(self.cell_width);
        let lh = f32::from(self.line_height);
        if cw < 1.0 || lh < 1.0 || f32::from(self.last_bounds.size.width) < 1.0 {
            return ((cols / 2).max(1), (rows / 2).max(1), Side::Left);
        }
        let rel_x = f32::from(pos.x - self.last_bounds.origin.x - self.last_pad_x).max(0.0);
        let rel_y = f32::from(pos.y - self.last_bounds.origin.y - self.last_pad_y).max(0.0);
        let col = ((rel_x / cw).floor() as usize + 1).clamp(1, cols.max(1));
        let row = ((rel_y / lh).floor() as usize + 1).clamp(1, rows.max(1));
        let frac = rel_x - ((col - 1) as f32 * cw);
        let side = if frac >= cw * 0.5 { Side::Right } else { Side::Left };
        (col, row, side)
    }

    /// Returns signed scroll-lines per tick when dragging a selection near or past the
    /// top/bottom edges of the terminal viewport: `+1..=5` scrolls up into history,
    /// `-1..=-5` scrolls down toward live output, `0` inside the safe center zone.
    pub fn drag_scroll_delta(&self, pos: gpui::Point<Pixels>) -> i32 {
        let lh = f32::from(self.line_height);
        let h = f32::from(self.last_bounds.size.height);
        if lh < 1.0 || h < lh * 3.0 {
            return 0;
        }
        let top = f32::from(self.last_bounds.origin.y);
        let bottom = top + h;
        let y = f32::from(pos.y);
        let margin = (lh * 0.85).min(h * 0.15);
        if y <= top + margin {
            let over = (top + margin - y).max(0.0);
            ((over / (lh * 1.4)).floor() as i32 + 1).clamp(1, 5)
        } else if y >= bottom - margin {
            let over = (y - (bottom - margin)).max(0.0);
            -(((over / (lh * 1.4)).floor() as i32 + 1).clamp(1, 5))
        } else {
            0
        }
    }
}

pub fn hash_row(row: &[SnapshotCell], last_non_blank: usize) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, last_non_blank as u64);
    for cell in &row[..last_non_blank] {
        mix(&mut h, cell.c as u64);
        let style_bits = ((cell.style.fg.0 as u64) << 24)
            | ((cell.style.fg.1 as u64) << 16)
            | ((cell.style.fg.2 as u64) << 8)
            | ((cell.selected as u64) << 5)
            | ((cell.style.bold as u64) << 4)
            | ((cell.style.italic as u64) << 3)
            | ((cell.style.underline as u64) << 2)
            | ((cell.style.strikeout as u64) << 1)
            | (cell.wide_spacer as u64);
        mix(&mut h, style_bits);
    }
    h
}

pub struct TerminalPrepaint {
    cell_width: Pixels,
    line_height: Pixels,
    pad_x: Pixels,
    pad_y: Pixels,
    bg_spans: Vec<BgSpan>,
    sel_spans: Vec<SelSpan>,
    shaped_rows: Vec<(usize, ShapedLine)>,
    cursor_col: usize,
}

/// Custom GPU-accelerated `gpui::Element` rendering an `alacritty_terminal`
/// grid with batched background quads, per-row `ShapedLine` caching, and
/// Mosh-style predictive local echo overlay.
pub struct TerminalElement {
    id: ElementId,
    snapshot: Arc<TerminalSnapshot>,
    prediction: PredictionState,
    srtt_ms: Option<u32>,
    font_size: Pixels,
    line_height_mult: f32,
    cursor_shape_override: Option<CursorShape>,
    link_spans: Vec<(usize, usize, usize)>,
    font_family: String,
    row_cache: Rc<RefCell<RowShapeCache>>,
    focused: bool,
    on_resize: Option<Rc<dyn Fn(usize, usize)>>,
    smear_trail: Option<crate::motion::SmearTrail>,
}

impl TerminalElement {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<ElementId>,
        snapshot: Arc<TerminalSnapshot>,
        prediction: PredictionState,
        srtt_ms: Option<u32>,
        font_size: Pixels,
        line_height_mult: f32,
        cursor_shape_override: Option<CursorShape>,
        link_spans: Vec<(usize, usize, usize)>,
        font_family: String,
        row_cache: Rc<RefCell<RowShapeCache>>,
        focused: bool,
        on_resize: Option<Rc<dyn Fn(usize, usize)>>,
    ) -> Self {
        Self {
            id: id.into(),
            snapshot,
            prediction,
            srtt_ms,
            font_size,
            line_height_mult: line_height_mult.clamp(1.10, 1.60),
            cursor_shape_override,
            link_spans,
            font_family,
            row_cache,
            focused,
            on_resize,
            smear_trail: None,
        }
    }

    pub fn with_smear_trail(mut self, trail: Option<crate::motion::SmearTrail>) -> Self {
        self.smear_trail = trail;
        self
    }
}

impl IntoElement for TerminalElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TerminalPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        style.flex_grow = 1.0;
        style.flex_shrink = 1.0;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let pad_x = px(8.0);
        let pad_y = px(6.0);
        let font_bits = f32::from(self.font_size).to_bits();
        let lh_bits = self.line_height_mult.to_bits();

        let mut cache = self.row_cache.borrow_mut();
        cache.frame_gen = cache.frame_gen.wrapping_add(1);
        let frame_gen = cache.frame_gen;
        cache.last_bounds = bounds;
        cache.last_pad_x = pad_x;
        cache.last_pad_y = pad_y;
        if cache.font_size_bits != font_bits
            || cache.line_height_bits != lh_bits
            || cache.font_family != self.font_family
        {
            let base_font = theme::mono_font_with_family(&self.font_family, false, false);
            let sample = "MMMMMMMMMM";
            let sample_run = TextRun {
                len: sample.len(),
                font: base_font,
                color: theme::ink_primary().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped_sample = window.text_system().shape_line(
                SharedString::from(sample),
                self.font_size,
                &[sample_run],
                None,
            );
            cache.cell_width = (shaped_sample.width / 10.0).max(px(3.5));
            cache.line_height =
                px((f32::from(self.font_size) * self.line_height_mult).round().max(7.0));
            cache.font_size_bits = font_bits;
            cache.line_height_bits = lh_bits;
            cache.font_family = self.font_family.clone();
            cache.by_hash.clear();
            cache.by_ptr.clear();
        }
        if cache.by_hash.len() > 256 {
            cache
                .by_hash
                .retain(|_, (g, _)| frame_gen.saturating_sub(*g) <= 2);
            if cache.by_hash.capacity() > 512 {
                cache.by_hash.shrink_to(256);
            }
        }
        if cache.by_ptr.len() > 256 {
            cache
                .by_ptr
                .retain(|_, entry| frame_gen.saturating_sub(entry.frame_gen) <= 2);
            if cache.by_ptr.capacity() > 512 {
                cache.by_ptr.shrink_to(256);
            }
        }

        let cell_width = cache.cell_width;
        let line_height = cache.line_height;

        let inner_w = (f32::from(bounds.size.width) - f32::from(pad_x) * 2.0).max(0.0);
        let inner_h = (f32::from(bounds.size.height) - f32::from(pad_y) * 2.0).max(0.0);
        let target_cols = (inner_w / f32::from(cell_width)).floor().clamp(20.0, 240.0) as usize;
        let target_rows = (inner_h / f32::from(line_height)).floor().clamp(6.0, 240.0) as usize;

        if let Some(ref cb) = self.on_resize {
            if inner_w > 40.0
                && inner_h > 40.0
                && (target_cols != self.snapshot.cols || target_rows != self.snapshot.rows)
            {
                cb(target_cols, target_rows);
            }
        }

        let default_bg = theme::terminal_default_bg();
        let now = Instant::now();
        let mut bg_spans = Vec::new();
        let mut sel_spans = Vec::new();
        let mut shaped_rows = Vec::with_capacity(self.snapshot.rows);

        for (row_idx, raw_row) in self.snapshot.rows_data.iter().enumerate() {
            let overlay =
                self.prediction
                    .apply_to_row_at(row_idx, raw_row.as_ref(), now, self.srtt_ms);

            if overlay.is_none() {
                let ptr_key = raw_row.as_ptr() as usize;
                if let Some(entry) = cache.by_ptr.get_mut(&ptr_key) {
                    if entry.default_bg == default_bg {
                        entry.frame_gen = frame_gen;
                        for &(col_start, col_len, color) in &entry.bg_spans {
                            bg_spans.push(BgSpan {
                                row: row_idx,
                                col_start,
                                col_len,
                                color,
                            });
                        }
                        for &(col_start, col_len) in &entry.sel_spans {
                            sel_spans.push(SelSpan {
                                row: row_idx,
                                col_start,
                                col_len,
                            });
                        }
                        if let Some(ref shaped) = entry.shaped {
                            shaped_rows.push((row_idx, shaped.clone()));
                        }
                        continue;
                    }
                }
            }

            let row: &[SnapshotCell] = overlay.as_deref().unwrap_or(raw_row.as_ref());

            // 1. Batch contiguous non-default background cells and selected cells into minimal quads.
            let mut row_bgs: Vec<(usize, usize, (u8, u8, u8))> = Vec::new();
            let mut col = 0;
            while col < row.len() {
                let bg = row[col].style.bg;
                if bg == default_bg {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < row.len() && row[col].style.bg == bg {
                    col += 1;
                }
                bg_spans.push(BgSpan {
                    row: row_idx,
                    col_start: start,
                    col_len: col - start,
                    color: bg,
                });
                if overlay.is_none() {
                    row_bgs.push((start, col - start, bg));
                }
            }
            let mut row_sels: Vec<(usize, usize)> = Vec::new();
            let mut scol = 0;
            while scol < row.len() {
                if !row[scol].selected {
                    scol += 1;
                    continue;
                }
                let start = scol;
                while scol < row.len() && row[scol].selected {
                    scol += 1;
                }
                sel_spans.push(SelSpan {
                    row: row_idx,
                    col_start: start,
                    col_len: scol - start,
                });
                if overlay.is_none() {
                    row_sels.push((start, scol - start));
                }
            }

            // Trim trailing plain spaces so idle/empty rows cost zero text shaping.
            let mut last_non_blank = 0;
            for (i, cell) in row.iter().enumerate() {
                if !cell.wide_spacer
                    && (cell.c != ' ' || cell.style.underline || cell.style.strikeout)
                {
                    last_non_blank = i + 1;
                    if i + 1 < row.len() && row[i + 1].wide_spacer {
                        last_non_blank = i + 2;
                    }
                }
            }
            if last_non_blank == 0 {
                if overlay.is_none() {
                    cache.by_ptr.insert(
                        raw_row.as_ptr() as usize,
                        PtrRowCacheEntry {
                            frame_gen,
                            default_bg,
                            _keep_alive: raw_row.clone(),
                            bg_spans: row_bgs,
                            sel_spans: row_sels,
                            shaped: None,
                        },
                    );
                }
                continue;
            }

            let row_hash = hash_row(row, last_non_blank);
            if let Some((g, cached_line)) = cache.by_hash.get_mut(&row_hash) {
                *g = frame_gen;
                let shaped = cached_line.clone();
                if overlay.is_none() {
                    cache.by_ptr.insert(
                        raw_row.as_ptr() as usize,
                        PtrRowCacheEntry {
                            frame_gen,
                            default_bg,
                            _keep_alive: raw_row.clone(),
                            bg_spans: row_bgs,
                            sel_spans: row_sels,
                            shaped: Some(shaped.clone()),
                        },
                    );
                }
                shaped_rows.push((row_idx, shaped));
                continue;
            }

            // 2. Build row text and batched TextRuns for consecutive same-style cells.
            // With `force_width: Some(cell_width)`, every character advances by exact `cell_width`
            // (eliminating cursor drift on Cyrillic/fallback fonts), and emitting `' '` for
            // `wide_spacer` ensures 2-column emojis/CJK advance by exact `2 * cell_width`.
            let mut text = String::with_capacity(last_non_blank);
            let mut runs: Vec<TextRun> = Vec::with_capacity(8);
            let mut current_style: Option<CellStyle> = None;
            let mut current_byte_len = 0usize;

            for cell in &row[..last_non_blank] {
                let ch = if cell.wide_spacer || cell.c == '\n' || cell.c == '\r' || cell.c == '\0' {
                    ' '
                } else {
                    cell.c
                };
                let ch_len = ch.len_utf8();
                let style_key = CellStyle {
                    bg: default_bg,
                    ..cell.style
                };
                if current_style == Some(style_key) {
                    text.push(ch);
                    current_byte_len += ch_len;
                } else {
                    if let Some(prev) = current_style.take() {
                        if current_byte_len > 0 {
                            runs.push(make_text_run(&self.font_family, prev, current_byte_len));
                        }
                    }
                    text.push(ch);
                    current_style = Some(style_key);
                    current_byte_len = ch_len;
                }
            }
            if let Some(prev) = current_style {
                if current_byte_len > 0 {
                    runs.push(make_text_run(&self.font_family, prev, current_byte_len));
                }
            }

            let mut row_shaped_opt: Option<ShapedLine> = None;
            if !text.is_empty() && !runs.is_empty() {
                let shaped = window.text_system().shape_line(
                    SharedString::from(text),
                    self.font_size,
                    &runs,
                    Some(cell_width),
                );
                cache.by_hash.insert(row_hash, (frame_gen, shaped.clone()));
                row_shaped_opt = Some(shaped.clone());
                shaped_rows.push((row_idx, shaped));
            }
            if overlay.is_none() {
                cache.by_ptr.insert(
                    raw_row.as_ptr() as usize,
                    PtrRowCacheEntry {
                        frame_gen,
                        default_bg,
                        _keep_alive: raw_row.clone(),
                        bg_spans: row_bgs,
                        sel_spans: row_sels,
                        shaped: row_shaped_opt,
                    },
                );
            }
        }

        let base_cursor_col = self
            .snapshot
            .effective_cursor()
            .map(|(c, _, _)| c)
            .unwrap_or(self.snapshot.cursor.col);
        let cursor_col = self
            .prediction
            .predicted_cursor_col(base_cursor_col, self.snapshot.cols);

        TerminalPrepaint {
            cell_width,
            line_height,
            pad_x,
            pad_y,
            bg_spans,
            sel_spans,
            shaped_rows,
            cursor_col,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.paint_quad(fill(bounds, theme::bg_terminal()));

        let origin_x = bounds.origin.x + prepaint.pad_x;
        let origin_y = bounds.origin.y + prepaint.pad_y;

        for span in &prepaint.bg_spans {
            let x = origin_x + prepaint.cell_width * (span.col_start as f32);
            let y = origin_y + prepaint.line_height * (span.row as f32);
            let w = prepaint.cell_width * (span.col_len as f32);
            let h = prepaint.line_height;
            if y + h > bounds.origin.y + bounds.size.height {
                continue;
            }
            let color = theme::hsla_from_rgb(span.color.0, span.color.1, span.color.2);
            window.paint_quad(fill(Bounds::new(point(x, y), size(w, h)), color));
        }

        if !prepaint.sel_spans.is_empty() {
            let mut sel_color: gpui::Hsla = theme::terminal_selection_tint().into();
            sel_color.a = 0.72;
            for span in &prepaint.sel_spans {
                let x = origin_x + prepaint.cell_width * (span.col_start as f32);
                let y = origin_y + prepaint.line_height * (span.row as f32);
                let w = prepaint.cell_width * (span.col_len as f32);
                let h = prepaint.line_height;
                if y + h > bounds.origin.y + bounds.size.height {
                    continue;
                }
                window.paint_quad(fill(Bounds::new(point(x, y), size(w, h)), sel_color));
            }
        }

        for (row_idx, shaped) in &prepaint.shaped_rows {
            let y = origin_y + prepaint.line_height * (*row_idx as f32);
            if y + prepaint.line_height > bounds.origin.y + bounds.size.height {
                continue;
            }
            let _ = shaped.paint(point(origin_x, y), prepaint.line_height, window, cx);
        }

        if !self.link_spans.is_empty() {
            let link_color = theme::accent_link();
            for &(row_idx, col_start, col_end) in &self.link_spans {
                let len = col_end.saturating_sub(col_start);
                if len == 0 {
                    continue;
                }
                let x = origin_x + prepaint.cell_width * (col_start as f32);
                let y = origin_y + prepaint.line_height * ((row_idx + 1) as f32) - px(1.5);
                if y > bounds.origin.y + bounds.size.height {
                    continue;
                }
                let w = prepaint.cell_width * (len as f32);
                window.paint_quad(fill(Bounds::new(point(x, y), size(w, px(1.2))), link_color));
            }
        }

        if self.focused {
            if let Some(trail) = self.smear_trail {
                // Single-pass quad comet smear (no paint_path => zero full-viewport intermediate
                // VRAM texture allocation and zero 3-pass render target split on every keystroke).
                let ox = f32::from(origin_x);
                let oy = f32::from(origin_y);
                let (hx, hy, hw, hh) = trail.head_rect;
                let (tx, ty, tw, th) = trail.tail_rect;
                let base_color: gpui::Hsla = theme::terminal_cursor().into();
                const SEGMENTS: usize = 5;
                for i in 0..SEGMENTS {
                    // t runs from 0.0 (tail) up to ~0.92 (flush against live cursor head)
                    let t = (i as f32 + 0.5) / SEGMENTS as f32;
                    let sx = tx + (hx - tx) * t;
                    let sy = ty + (hy - ty) * t;
                    let sw = tw + (hw - tw) * t;
                    let sh = th + (hh - th) * t;
                    let mut seg_color = base_color;
                    seg_color.a = (trail.intensity * (0.22 + 0.78 * t * t)).clamp(0.02, 0.36);
                    window.paint_quad(
                        fill(
                            Bounds::new(point(px(ox + sx), px(oy + sy)), size(px(sw), px(sh))),
                            seg_color,
                        )
                        .corner_radii(px(1.2)),
                    );
                }
            }
        }

        let cursor = self.snapshot.cursor;
        let virt_pred_row = if !cursor.visible && self.prediction.is_active() && self.prediction.virtual_mode {
            self.prediction.row
        } else {
            None
        };
        if cursor.visible || virt_pred_row.is_some() {
            let draw_row = virt_pred_row.unwrap_or(cursor.row);
            let draw_shape = if virt_pred_row.is_some() {
                CursorShape::Block
            } else if cursor.shape == CursorShape::Hidden {
                CursorShape::Hidden
            } else {
                self.cursor_shape_override.unwrap_or(cursor.shape)
            };
            let cx_pos = origin_x + prepaint.cell_width * (prepaint.cursor_col as f32);
            let cy_pos = origin_y + prepaint.line_height * (draw_row as f32);
            if cy_pos + prepaint.line_height <= bounds.origin.y + bounds.size.height {
                let cursor_color = if self.focused {
                    theme::terminal_cursor()
                } else {
                    theme::ink_muted()
                };
                match (self.focused, draw_shape) {
                    (false, _) | (true, CursorShape::HollowBlock) => {
                        let rect = Bounds::new(
                            point(cx_pos, cy_pos),
                            size(prepaint.cell_width, prepaint.line_height),
                        );
                        window.paint_quad(outline(rect, cursor_color, gpui::BorderStyle::Solid));
                    }
                    (true, CursorShape::Beam) => {
                        let rect = Bounds::new(
                            point(cx_pos, cy_pos),
                            size(px(2.0), prepaint.line_height),
                        );
                        window.paint_quad(fill(rect, cursor_color));
                    }
                    (true, CursorShape::Underline) => {
                        let rect = Bounds::new(
                            point(cx_pos, cy_pos + prepaint.line_height - px(2.0)),
                            size(prepaint.cell_width, px(2.0)),
                        );
                        window.paint_quad(fill(rect, cursor_color));
                    }
                    (true, CursorShape::Block) => {
                        let rect = Bounds::new(
                            point(cx_pos, cy_pos),
                            size(prepaint.cell_width, prepaint.line_height),
                        );
                        let mut c: gpui::Hsla = cursor_color.into();
                        c.a = 0.35;
                        window.paint_quad(fill(rect, c));
                        window.paint_quad(outline(rect, cursor_color, gpui::BorderStyle::Solid));
                    }
                    (true, CursorShape::Hidden) => {}
                }
            }
        }
    }
}

fn make_text_run(font_family: &str, style: CellStyle, len: usize) -> TextRun {
    let fg = theme::hsla_from_rgb(style.fg.0, style.fg.1, style.fg.2);
    TextRun {
        len,
        font: theme::mono_font_with_family(font_family, style.bold, style.italic),
        color: fg,
        background_color: None,
        underline: if style.underline {
            Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(fg),
                wavy: false,
            })
        } else {
            None
        },
        strikethrough: if style.strikeout {
            Some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(fg),
            })
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_hash_detects_text_and_style_changes() {
        let base_style = CellStyle {
            fg: (204, 204, 204),
            bg: (31, 31, 31),
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
        };
        let row_a = vec![
            SnapshotCell { c: 'a', style: base_style, wide_spacer: false, inverse: false, selected: false },
            SnapshotCell { c: 'b', style: base_style, wide_spacer: false, inverse: false, selected: false },
        ];
        let mut row_b = row_a.clone();
        row_b[1].c = 'c';
        let mut row_c = row_a.clone();
        row_c[0].style.underline = true;

        assert_eq!(hash_row(&row_a, 2), hash_row(&row_a, 2));
        assert_ne!(hash_row(&row_a, 2), hash_row(&row_b, 2));
        assert_ne!(hash_row(&row_a, 2), hash_row(&row_c, 2));
    }

    #[test]
    fn drag_scroll_delta_scrolls_at_top_and_bottom_edges_only() {
        let mut cache = RowShapeCache::default();
        cache.line_height = px(16.0);
        cache.last_bounds = Bounds {
            origin: point(px(100.0), px(50.0)),
            size: size(px(600.0), px(320.0)),
        };
        assert_eq!(cache.drag_scroll_delta(point(px(200.0), px(200.0))), 0);
        // Near & above top edge -> positive delta (scroll up into history)
        assert!(cache.drag_scroll_delta(point(px(200.0), px(52.0))) >= 1);
        assert!(cache.drag_scroll_delta(point(px(200.0), px(10.0))) > 1);
        // Near & below bottom edge -> negative delta (scroll down toward live output)
        assert!(cache.drag_scroll_delta(point(px(200.0), px(368.0))) <= -1);
        assert!(cache.drag_scroll_delta(point(px(200.0), px(420.0))) < -1);
    }

    #[test]
    fn clear_entries_frees_cached_capacity() {
        let mut cache = RowShapeCache::default();
        cache.by_hash.reserve(512);
        assert!(cache.by_hash.capacity() >= 512);
        cache.clear_entries();
        assert!(cache.is_empty());
        assert_eq!(cache.by_hash.capacity(), 0);
    }
}
