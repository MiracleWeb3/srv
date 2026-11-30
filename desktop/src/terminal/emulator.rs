use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::{cell::Flags, Config as TermConfig, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::theme;

#[derive(Debug, Clone, Copy)]
struct TermDimensions {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermDimensions {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStyle {
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotCell {
    pub c: char,
    pub style: CellStyle,
    pub wide_spacer: bool,
    pub inverse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotCursor {
    pub col: usize,
    pub row: usize,
    pub visible: bool,
    pub shape: CursorShape,
}

#[derive(Debug, Clone)]
pub struct TerminalSnapshot {
    pub cols: usize,
    pub rows: usize,
    #[allow(dead_code)]
    pub generation: u64,
    pub display_offset: usize,
    pub rows_data: Vec<Arc<[SnapshotCell]>>,
    pub cursor: SnapshotCursor,
    /// Detected single-cell inverse-video cursor for TUIs (Claude Code / Ink / Codex)
    /// that hide the hardware cursor (`CSI ? 25 l`) while rendering their own block cursor.
    pub virtual_cursor: Option<(usize, usize)>,
}

impl TerminalSnapshot {
    /// Returns `(col, row, is_virtual)` for the active typing cursor, supporting both
    /// hardware cursors (Agy, shells) and inverse-video virtual cursors (Claude Code, Ink).
    pub fn effective_cursor(&self) -> Option<(usize, usize, bool)> {
        if self.display_offset > 0 {
            return None;
        }
        if self.cursor.visible {
            Some((self.cursor.col, self.cursor.row, false))
        } else {
            self.virtual_cursor.map(|(c, r)| (c, r, true))
        }
    }

    /// Extracts visible plain text lines (useful for tests & copy/search).
    pub fn plain_lines(&self) -> Vec<String> {
        self.rows_data
            .iter()
            .map(|row| {
                let mut s = String::with_capacity(row.len());
                for cell in row.iter() {
                    if !cell.wide_spacer {
                        s.push(cell.c);
                    }
                }
                s.trim_end().to_string()
            })
            .collect()
    }
}

fn hash_snapshot_row(row: &[SnapshotCell]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, row.len() as u64);
    for cell in row {
        mix(&mut h, cell.c as u64);
        let packed = ((cell.style.fg.0 as u64) << 40)
            | ((cell.style.fg.1 as u64) << 32)
            | ((cell.style.fg.2 as u64) << 24)
            | ((cell.style.bg.0 as u64) << 16)
            | ((cell.style.bg.1 as u64) << 8)
            | (cell.style.bg.2 as u64);
        mix(&mut h, packed);
        let flags = ((cell.style.bold as u64) << 5)
            | ((cell.style.italic as u64) << 4)
            | ((cell.style.underline as u64) << 3)
            | ((cell.style.strikeout as u64) << 2)
            | ((cell.wide_spacer as u64) << 1)
            | (cell.inverse as u64);
        mix(&mut h, flags);
    }
    h
}

/// Detects an unambiguous single-cell inverse-video cursor used by Ink / Claude Code / Codex
/// when the hardware terminal cursor is hidden.
fn detect_virtual_cursor(rows: &[Arc<[SnapshotCell]>]) -> Option<(usize, usize)> {
    let mut prompt_hits: Vec<(usize, usize)> = Vec::new();
    let mut any_hits: Vec<(usize, usize)> = Vec::new();

    for (r_idx, row) in rows.iter().enumerate() {
        let len = row.len();
        let mut c = 0;
        let mut has_prompt_prefix = false;
        while c < len {
            let cell = &row[c];
            if !cell.inverse {
                if matches!(cell.c, '❯' | '›' | '>' | '┃' | '│' | '$') && c < 12 {
                    has_prompt_prefix = true;
                }
                c += 1;
                continue;
            }
            let start = c;
            while c < len && row[c].inverse {
                c += 1;
            }
            let span_len = c - start;
            if span_len == 1 && !row[start].wide_spacer && !row[start].c.is_control() {
                if has_prompt_prefix {
                    prompt_hits.push((start, r_idx));
                }
                any_hits.push((start, r_idx));
            }
        }
    }

    if prompt_hits.len() == 1 {
        return prompt_hits.pop();
    }
    if any_hits.len() == 1 {
        return any_hits.pop();
    }
    None
}

pub struct TerminalEmulator {
    term: Term<VoidListener>,
    processor: Processor,
    cols: usize,
    rows: usize,
    generation: u64,
    scratch_rows: Vec<Vec<SnapshotCell>>,
    cached_rows: Vec<(u64, Arc<[SnapshotCell]>)>,
}

impl TerminalEmulator {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let cfg = TermConfig {
            scrolling_history: 1000,
            ..TermConfig::default()
        };
        let dims = TermDimensions { cols, rows };
        let term = Term::new(cfg, &dims, VoidListener);
        Self {
            term,
            processor: Processor::new(),
            cols,
            rows,
            generation: 1,
            scratch_rows: Vec::new(),
            cached_rows: Vec::new(),
        }
    }

    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.processor.advance(&mut self.term, bytes);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        if cols == self.cols && rows == self.rows {
            return false;
        }
        self.cols = cols;
        self.rows = rows;
        self.term.resize(TermDimensions { cols, rows });
        self.cached_rows.clear();
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        self.term.scroll_display(Scroll::Delta(delta));
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.term.grid().display_offset() > 0 {
            self.term.scroll_display(Scroll::Bottom);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    pub fn snapshot(&mut self) -> TerminalSnapshot {
        let content = self.term.renderable_content();
        let display_offset = content.display_offset;
        let default_fg = theme::terminal_default_fg();
        let default_bg = theme::terminal_default_bg();
        let default_style = CellStyle {
            fg: default_fg,
            bg: default_bg,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
        };
        let blank_cell = SnapshotCell {
            c: ' ',
            style: default_style,
            wide_spacer: false,
            inverse: false,
        };

        if self.scratch_rows.len() != self.rows
            || self.scratch_rows.first().map(|r| r.len()) != Some(self.cols)
        {
            self.scratch_rows = vec![vec![blank_cell.clone(); self.cols]; self.rows];
            self.cached_rows.clear();
        } else {
            for row in &mut self.scratch_rows {
                row.fill(blank_cell.clone());
            }
        }

        for indexed in content.display_iter {
            let line_idx = indexed.point.line.0 + display_offset as i32;
            let col_idx = indexed.point.column.0;
            if line_idx < 0 || (line_idx as usize) >= self.rows || col_idx >= self.cols {
                continue;
            }
            let cell = indexed.cell;
            let flags = cell.flags;
            let inverse = flags.contains(Flags::INVERSE);

            let mut fg = resolve_color(
                cell.fg,
                content.colors,
                default_fg,
                default_bg,
                flags.contains(Flags::BOLD),
            );
            let mut bg = resolve_color(cell.bg, content.colors, default_fg, default_bg, false);

            if inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::DIM) {
                fg = dim_rgb(fg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }

            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            self.scratch_rows[line_idx as usize][col_idx] = SnapshotCell {
                c: ch,
                style: CellStyle {
                    fg,
                    bg,
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    strikeout: flags.contains(Flags::STRIKEOUT),
                },
                wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                inverse,
            };
        }

        let mut rows_data = Vec::with_capacity(self.rows);
        if self.cached_rows.len() != self.rows {
            self.cached_rows.clear();
            for row in &self.scratch_rows {
                let h = hash_snapshot_row(row);
                let arc: Arc<[SnapshotCell]> = Arc::from(row.as_slice());
                self.cached_rows.push((h, arc.clone()));
                rows_data.push(arc);
            }
        } else {
            for (idx, row) in self.scratch_rows.iter().enumerate() {
                let h = hash_snapshot_row(row);
                if self.cached_rows[idx].0 == h && self.cached_rows[idx].1.as_ref() == row.as_slice() {
                    rows_data.push(self.cached_rows[idx].1.clone());
                } else {
                    let arc: Arc<[SnapshotCell]> = Arc::from(row.as_slice());
                    self.cached_rows[idx] = (h, arc.clone());
                    rows_data.push(arc);
                }
            }
        }

        let cur_line = content.cursor.point.line.0 + display_offset as i32;
        let cur_col = content.cursor.point.column.0;
        let cursor_visible = display_offset == 0
            && content.cursor.shape != CursorShape::Hidden
            && cur_line >= 0
            && (cur_line as usize) < self.rows
            && cur_col < self.cols;

        let virtual_cursor = if !cursor_visible && display_offset == 0 {
            detect_virtual_cursor(&rows_data)
        } else {
            None
        };

        TerminalSnapshot {
            cols: self.cols,
            rows: self.rows,
            generation: self.generation,
            display_offset,
            rows_data,
            cursor: SnapshotCursor {
                col: cur_col.min(self.cols.saturating_sub(1)),
                row: cur_line.clamp(0, self.rows.saturating_sub(1) as i32) as usize,
                visible: cursor_visible,
                shape: content.cursor.shape,
            },
            virtual_cursor,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictedChar {
    pub col: usize,
    pub c: char,
    pub sent_at: Instant,
}

/// Mosh-style predictive local echo: renders typed characters and backspaces at
/// 0ms over high-RTT links for both hardware-cursor TUIs (Agy, shells) and
/// inverse-video virtual-cursor TUIs (Claude Code, Ink, Codex).
#[derive(Debug, Clone, Default)]
pub struct PredictionState {
    pub row: Option<usize>,
    pub base_col: usize,
    pub entries: Vec<PredictedChar>,
    pub backspaces: usize,
    pub suppressed_until: Option<Instant>,
    pub virtual_mode: bool,
    confirmed_any: bool,
}

impl PredictionState {
    pub fn is_active(&self) -> bool {
        self.row.is_some() && (!self.entries.is_empty() || self.backspaces > 0)
    }

    pub fn reset(&mut self) {
        self.row = None;
        self.base_col = 0;
        self.entries.clear();
        self.backspaces = 0;
        self.virtual_mode = false;
        self.confirmed_any = false;
    }

    pub fn predict_char(&mut self, snap: &TerminalSnapshot, ch: char) -> bool {
        self.predict_char_at(snap, ch, Instant::now())
    }

    pub fn predict_char_at(&mut self, snap: &TerminalSnapshot, ch: char, now: Instant) -> bool {
        let Some((cur_c, cur_r, is_virt)) = snap.effective_cursor() else {
            return false;
        };
        if ch.is_control() {
            return false;
        }
        if self.suppressed_until.map(|t| now < t).unwrap_or(false) {
            return false;
        }
        // Only predict single-cell characters; skip wide CJK/emoji to avoid width drift.
        if (ch as u32) >= 0x2E80 {
            return false;
        }
        if self.row != Some(cur_r) {
            self.reset();
            self.row = Some(cur_r);
            self.base_col = cur_c;
            self.virtual_mode = is_virt;
        }
        let next_col = self.predicted_cursor_col(cur_c, snap.cols);
        if next_col + 1 >= snap.cols {
            return false;
        }
        self.entries.push(PredictedChar {
            col: next_col,
            c: ch,
            sent_at: now,
        });
        true
    }

    pub fn predict_backspace(&mut self, snap: &TerminalSnapshot) -> bool {
        let Some((cur_c, cur_r, is_virt)) = snap.effective_cursor() else {
            return false;
        };
        if self.row == Some(cur_r) && !self.entries.is_empty() {
            self.entries.pop();
            if self.entries.is_empty() && self.backspaces == 0 {
                self.row = None;
                self.virtual_mode = false;
            }
            return true;
        }
        if self.row != Some(cur_r) {
            self.reset();
            self.row = Some(cur_r);
            self.base_col = cur_c;
            self.virtual_mode = is_virt;
        }
        let eff = self.base_col.saturating_sub(self.backspaces);
        if eff == 0 {
            return false;
        }
        self.backspaces += 1;
        true
    }

    pub fn predicted_cursor_col(&self, real_col: usize, cols: usize) -> usize {
        if !self.is_active() {
            return real_col;
        }
        let after_bs = self.base_col.saturating_sub(self.backspaces);
        let col = after_bs + self.entries.len();
        col.min(cols.saturating_sub(1))
    }

    pub fn reconcile(&mut self, snap: &TerminalSnapshot, rtt_ms: Option<u32>) {
        self.reconcile_at(snap, rtt_ms, Instant::now());
    }

    pub fn reconcile_at(&mut self, snap: &TerminalSnapshot, rtt_ms: Option<u32>, now: Instant) {
        let Some(pred_row) = self.row else {
            return;
        };
        let Some((cur_c, cur_r, _)) = snap.effective_cursor() else {
            self.reset();
            return;
        };
        if cur_r != pred_row {
            self.reset();
            return;
        }
        let timeout = Duration::from_millis((rtt_ms.unwrap_or(500) as u64 + 350).max(950));

        // 1. Confirm pending backspaces if real cursor moved left.
        if self.backspaces > 0 {
            if cur_c < self.base_col {
                let moved = self.base_col - cur_c;
                self.backspaces = self.backspaces.saturating_sub(moved);
                self.base_col = cur_c;
                self.confirmed_any = true;
            }
        }

        // 2. Confirm leading predicted characters that now match the authoritative screen row.
        if let Some(screen_row) = snap.rows_data.get(pred_row) {
            while let Some(front) = self.entries.first() {
                let matched_cell = screen_row
                    .get(front.col)
                    .map(|cell| cell.c == front.c)
                    .unwrap_or(false);
                if matched_cell && cur_c > front.col {
                    self.entries.remove(0);
                    self.base_col = cur_c;
                    self.confirmed_any = true;
                } else {
                    break;
                }
            }
        }

        // 3. Expire unconfirmed predictions (e.g. password prompt or non-echo TUI mode).
        if let Some(oldest) = self.entries.first() {
            if now.duration_since(oldest.sent_at) > timeout {
                let suppress = !self.confirmed_any;
                self.reset();
                if suppress {
                    self.suppressed_until = Some(now + Duration::from_millis(450));
                }
                return;
            }
        }

        if self.entries.is_empty() && self.backspaces == 0 {
            self.reset();
        }
    }

    /// Applies predicted edits onto a row copy for GPU rendering without mutating emulator state.
    pub fn apply_to_row(&self, row_idx: usize, row: &[SnapshotCell]) -> Option<Vec<SnapshotCell>> {
        if !self.is_active() || self.row != Some(row_idx) {
            return None;
        }
        let mut patched = row.to_vec();
        let default_fg = theme::terminal_default_fg();
        let default_bg = theme::terminal_default_bg();

        // In virtual-cursor mode, clear the stale inverse block at base_col so the
        // predicted cursor glides smoothly to the new end of the typed word.
        if self.virtual_mode {
            if let Some(base_cell) = patched.get_mut(self.base_col) {
                if base_cell.inverse {
                    base_cell.inverse = false;
                    base_cell.style.fg = default_fg;
                    base_cell.style.bg = default_bg;
                }
            }
        }

        // Blank backspaced cells immediately.
        let bs_start = self.base_col.saturating_sub(self.backspaces);
        for c in bs_start..self.base_col.min(patched.len()) {
            patched[c].c = ' ';
            patched[c].wide_spacer = false;
            patched[c].inverse = false;
            patched[c].style.fg = default_fg;
            patched[c].style.bg = default_bg;
            patched[c].style.underline = false;
        }

        // Overlay predicted characters with subtle underline until server confirms.
        for pred in &self.entries {
            if let Some(cell) = patched.get_mut(pred.col) {
                cell.c = pred.c;
                cell.wide_spacer = false;
                cell.inverse = false;
                cell.style.fg = default_fg;
                cell.style.bg = default_bg;
                cell.style.underline = true;
            }
        }
        Some(patched)
    }
}

fn dim_rgb((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    (
        ((r as u16 * 165) / 255) as u8,
        ((g as u16 * 165) / 255) as u8,
        ((b as u16 * 165) / 255) as u8,
    )
}

fn resolve_color(
    color: Color,
    palette: &alacritty_terminal::term::color::Colors,
    default_fg: (u8, u8, u8),
    default_bg: (u8, u8, u8),
    bold_bright: bool,
) -> (u8, u8, u8) {
    match color {
        Color::Spec(rgb) => (rgb.r, rgb.g, rgb.b),
        Color::Indexed(idx) => {
            if let Some(rgb) = palette[idx as usize] {
                (rgb.r, rgb.g, rgb.b)
            } else {
                theme::xterm_256_rgb(idx)
            }
        }
        Color::Named(named) => {
            if let Some(rgb) = palette[named] {
                return (rgb.r, rgb.g, rgb.b);
            }
            match named {
                NamedColor::Foreground | NamedColor::BrightForeground => default_fg,
                NamedColor::DimForeground => dim_rgb(default_fg),
                NamedColor::Background => default_bg,
                NamedColor::Cursor => theme::terminal_cursor_rgb(),
                NamedColor::Black => theme::ansi_color(if bold_bright { 8 } else { 0 }),
                NamedColor::Red => theme::ansi_color(if bold_bright { 9 } else { 1 }),
                NamedColor::Green => theme::ansi_color(if bold_bright { 10 } else { 2 }),
                NamedColor::Yellow => theme::ansi_color(if bold_bright { 11 } else { 3 }),
                NamedColor::Blue => theme::ansi_color(if bold_bright { 12 } else { 4 }),
                NamedColor::Magenta => theme::ansi_color(if bold_bright { 13 } else { 5 }),
                NamedColor::Cyan => theme::ansi_color(if bold_bright { 14 } else { 6 }),
                NamedColor::White => theme::ansi_color(if bold_bright { 15 } else { 7 }),
                NamedColor::BrightBlack => theme::ansi_color(8),
                NamedColor::BrightRed => theme::ansi_color(9),
                NamedColor::BrightGreen => theme::ansi_color(10),
                NamedColor::BrightYellow => theme::ansi_color(11),
                NamedColor::BrightBlue => theme::ansi_color(12),
                NamedColor::BrightMagenta => theme::ansi_color(13),
                NamedColor::BrightCyan => theme::ansi_color(14),
                NamedColor::BrightWhite => theme::ansi_color(15),
                NamedColor::DimBlack => dim_rgb(theme::ansi_color(0)),
                NamedColor::DimRed => dim_rgb(theme::ansi_color(1)),
                NamedColor::DimGreen => dim_rgb(theme::ansi_color(2)),
                NamedColor::DimYellow => dim_rgb(theme::ansi_color(3)),
                NamedColor::DimBlue => dim_rgb(theme::ansi_color(4)),
                NamedColor::DimMagenta => dim_rgb(theme::ansi_color(5)),
                NamedColor::DimCyan => dim_rgb(theme::ansi_color(6)),
                NamedColor::DimWhite => dim_rgb(theme::ansi_color(7)),
            }
        }
    }
}

fn csi_modifier(shift: bool, alt: bool, ctrl: bool) -> u8 {
    1 + (if shift { 1 } else { 0 }) + (if alt { 2 } else { 0 }) + (if ctrl { 4 } else { 0 })
}

/// Encodes a GPUI keystroke into exact VT/xterm escape sequences for binary WS input.
pub fn encode_keystroke(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    let lower = key.to_ascii_lowercase();
    let mod_code = csi_modifier(shift, alt, ctrl);

    match lower.as_str() {
        "enter" | "return" => {
            if alt {
                return Some(b"\x1b\r".to_vec());
            }
            if shift {
                return Some(b"\x1b\r".to_vec());
            }
            return Some(b"\r".to_vec());
        }
        "tab" => {
            if shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(b"\t".to_vec());
        }
        "backspace" => {
            if alt {
                return Some(b"\x1b\x7f".to_vec());
            }
            if ctrl {
                return Some(vec![0x08]);
            }
            return Some(vec![0x7f]);
        }
        "escape" => return Some(vec![0x1b]),
        "space" => {
            if ctrl {
                return Some(vec![0x00]);
            }
            if alt {
                return Some(b"\x1b ".to_vec());
            }
            return Some(b" ".to_vec());
        }
        "up" | "down" | "right" | "left" => {
            let ch = match lower.as_str() {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                _ => 'D',
            };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{ch}").into_bytes());
            }
            return Some(format!("\x1b[{ch}").into_bytes());
        }
        "home" | "end" => {
            let ch = if lower == "home" { 'H' } else { 'F' };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{ch}").into_bytes());
            }
            return Some(format!("\x1b[{ch}").into_bytes());
        }
        "insert" | "delete" | "pageup" | "pagedown" => {
            let num = match lower.as_str() {
                "insert" => 2,
                "delete" => 3,
                "pageup" => 5,
                _ => 6,
            };
            if mod_code > 1 {
                return Some(format!("\x1b[{num};{mod_code}~").into_bytes());
            }
            return Some(format!("\x1b[{num}~").into_bytes());
        }
        "f1" | "f2" | "f3" | "f4" => {
            let ch = match lower.as_str() {
                "f1" => 'P',
                "f2" => 'Q',
                "f3" => 'R',
                _ => 'S',
            };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            return Some(format!("\x1bO{ch}").into_bytes());
        }
        "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" => {
            let num = match lower.as_str() {
                "f5" => 15,
                "f6" => 17,
                "f7" => 18,
                "f8" => 19,
                "f9" => 20,
                "f10" => 21,
                "f11" => 23,
                _ => 24,
            };
            if mod_code > 1 {
                return Some(format!("\x1b[{num};{mod_code}~").into_bytes());
            }
            return Some(format!("\x1b[{num}~").into_bytes());
        }
        _ => {}
    }

    if ctrl {
        let mut chars = lower.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            let ctrl_byte = match c {
                'a'..='z' => Some((c as u8) - b'a' + 1),
                '@' | '2' => Some(0x00),
                '[' | '3' => Some(0x1b),
                '\\' | '4' => Some(0x1c),
                ']' | '5' => Some(0x1d),
                '^' | '6' => Some(0x1e),
                '_' | '/' | '7' => Some(0x1f),
                _ => None,
            };
            if let Some(b) = ctrl_byte {
                return Some(if alt { vec![0x1b, b] } else { vec![b] });
            }
        }
        return None;
    }

    if alt {
        if let Some(text) = key_char {
            if !text.is_empty() {
                let mut out = Vec::with_capacity(text.len() + 1);
                out.push(0x1b);
                out.extend_from_slice(text.as_bytes());
                return Some(out);
            }
        }
        if key.chars().count() == 1 {
            let mut out = Vec::with_capacity(key.len() + 1);
            out.push(0x1b);
            out.extend_from_slice(key.as_bytes());
            return Some(out);
        }
        return None;
    }

    if let Some(text) = key_char {
        if !text.is_empty() {
            return Some(text.as_bytes().to_vec());
        }
    }
    if key.chars().count() == 1 {
        let s = if shift {
            key.to_uppercase()
        } else {
            key.to_string()
        };
        return Some(s.into_bytes());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_ansi_colors_cursor_and_scrollback() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"\x1b[32mREADY\x1b[0m \x1b[38;2;56;189;248mSRV\x1b[0m\r\nsecond line");
        let snap = emu.snapshot();
        let lines = snap.plain_lines();
        assert_eq!(lines[0], "READY SRV");
        assert_eq!(lines[1], "second line");
        assert_eq!(snap.rows_data[0][0].style.fg, theme::ansi_color(2));
        assert_eq!(snap.rows_data[0][6].style.fg, (56, 189, 248));
        assert!(snap.cursor.visible);
        assert_eq!(snap.cursor.row, 1);
        assert_eq!(snap.cursor.col, 11);

        // Push lines into scrollback and scroll up.
        for i in 0..20 {
            emu.feed_bytes(format!("\r\nline-{i}").as_bytes());
        }
        let bottom = emu.snapshot();
        assert!(bottom.plain_lines().iter().any(|l| l.contains("line-19")));
        emu.scroll_lines(10);
        let scrolled = emu.snapshot();
        assert!(scrolled.display_offset > 0);
        assert!(!scrolled.cursor.visible);
    }

    #[test]
    fn encodes_vt_keys_accurately() {
        assert_eq!(encode_keystroke("enter", None, false, false, false, false), Some(b"\r".to_vec()));
        assert_eq!(encode_keystroke("tab", None, false, false, true, false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(encode_keystroke("up", None, false, false, false, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(encode_keystroke("up", None, false, false, false, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(encode_keystroke("c", None, true, false, false, false), Some(vec![0x03]));
        assert_eq!(encode_keystroke("b", None, false, true, false, false), Some(b"\x1bb".to_vec()));
        assert_eq!(encode_keystroke("delete", None, false, false, false, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(encode_keystroke("a", Some("π"), false, false, false, false), Some("π".as_bytes().to_vec()));
    }

    #[test]
    fn predictive_echo_types_backspaces_confirms_and_times_out() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"$ ");
        let snap0 = emu.snapshot();
        assert_eq!(snap0.cursor.col, 2);

        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        assert!(pred.predict_char_at(&snap0, 'l', t0));
        assert!(pred.predict_char_at(&snap0, 's', t0));
        assert!(pred.predict_char_at(&snap0, 'x', t0));
        assert!(pred.predict_backspace(&snap0));
        assert_eq!(pred.entries.len(), 2);
        assert_eq!(pred.predicted_cursor_col(snap0.cursor.col, snap0.cols), 4);

        let patched = pred.apply_to_row(0, &snap0.rows_data[0]).unwrap();
        assert_eq!(patched[2].c, 'l');
        assert_eq!(patched[3].c, 's');
        assert!(patched[2].style.underline);

        // Server confirms 'l' first.
        emu.feed_bytes(b"l");
        let snap1 = emu.snapshot();
        pred.reconcile_at(&snap1, Some(600), t0 + Duration::from_millis(300));
        assert_eq!(pred.entries.len(), 1);
        assert_eq!(pred.entries[0].c, 's');

        // Server confirms 's'.
        emu.feed_bytes(b"s");
        let snap2 = emu.snapshot();
        pred.reconcile_at(&snap2, Some(600), t0 + Duration::from_millis(620));
        assert!(!pred.is_active());

        // Non-echoing password prompt expires cleanly and suppresses briefly.
        assert!(pred.predict_char_at(&snap2, 'p', t0));
        pred.reconcile_at(&snap2, Some(400), t0 + Duration::from_millis(1200));
        assert!(!pred.is_active());
        assert!(!pred.predict_char_at(&snap2, 'w', t0 + Duration::from_millis(1300)));
    }

    #[test]
    fn claude_code_hidden_cursor_virtual_prediction_and_reconcile() {
        let mut emu = TerminalEmulator::new(40, 6);
        // Simulate Ink / Claude Code: hide hardware cursor, draw multi-cell status bar,
        // and draw prompt `❯ ` with a single-cell inverse block cursor.
        emu.feed_bytes(
            b"\x1b[?25l\x1b[1;1H\x1b[7m STATUS BAR \x1b[0m\x1b[3;1H\xe2\x9d\xaf \x1b[7m \x1b[0m",
        );
        let snap0 = emu.snapshot();
        assert!(!snap0.cursor.visible);
        assert_eq!(snap0.virtual_cursor, Some((2, 2)));
        assert_eq!(snap0.effective_cursor(), Some((2, 2, true)));

        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        assert!(pred.predict_char_at(&snap0, 'h', t0));
        assert!(pred.predict_char_at(&snap0, 'i', t0));
        assert!(pred.virtual_mode);
        let patched = pred.apply_to_row(2, &snap0.rows_data[2]).unwrap();
        assert_eq!(patched[2].c, 'h');
        assert_eq!(patched[3].c, 'i');
        assert!(!patched[2].inverse);

        // Remote Ink redraws `❯ hi█`.
        emu.feed_bytes(b"\x1b[3;1H\x1b[2K\xe2\x9d\xaf hi\x1b[7m \x1b[0m");
        let snap1 = emu.snapshot();
        assert_eq!(snap1.virtual_cursor, Some((4, 2)));
        pred.reconcile_at(&snap1, Some(500), t0 + Duration::from_millis(250));
        assert!(!pred.is_active());
    }
}
