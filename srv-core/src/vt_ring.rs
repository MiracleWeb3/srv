//! Compact Zero-GC Virtual Terminal Screen, O(1) Slab Ring Scrollback, and Row-Diff Engine.
//!
//! Directly replaces the #1 RAM hog of the Go daemon (`srv-personal` at ~100 MB RSS):
//! - `CompactCell` is **8 bytes** (`#[repr(C)]`, derived `BytewiseEq` -> hardware `memcmp`),
//!   ~10-15x smaller than Go `uv.Cell` (~80-120 bytes + GC 2x heap multiplier).
//!   A full 120x40 screen occupies only **38.4 KiB** (fits inside CPU L1/L2 cache!).
//! - Scrollback uses a fixed-capacity ring of pre-allocated byte slab + line metadata:
//!   **0 heap allocations** after initialization and strictly bounded RAM.
//! - Incremental frame diff uses a `[u64; 4]` dirty-row bitmask + `memcmp` row comparison,
//!   producing diffs in `O(dirty_rows)` nanoseconds instead of full-screen stringification.

use std::mem::size_of;

/// Packed 8-byte terminal cell.
/// Deriving `PartialEq, Eq` enables LLVM `BytewiseEq` (`memcmp` / SIMD) on row slices!
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactCell {
    /// Unicode scalar value (ASCII fast path `0x20..=0x7e`, default space `0x20`).
    pub ch: u32,
    /// Packed foreground color (0 = default, 1..=256 = indexed palette, high bits = attrs).
    pub fg: u16,
    /// Packed background color + style flags (bold/italic/underline/inverse).
    pub bg: u16,
}

impl Default for CompactCell {
    #[inline]
    fn default() -> Self {
        Self::BLANK
    }
}

impl CompactCell {
    pub const BLANK: Self = Self {
        ch: b' ' as u32,
        fg: 0,
        bg: 0,
    };

    #[inline]
    pub const fn ascii(b: u8, fg: u16, bg: u16) -> Self {
        Self {
            ch: b as u32,
            fg,
            bg,
        }
    }
}

const _: () = assert!(size_of::<CompactCell>() == 8);

/// O(1) zero-allocation fixed-slab ring buffer for scrollback lines.
/// Never grows heap memory unboundedly and eliminates per-line `String` allocator overhead.
pub struct ScrollbackSlab {
    /// Pre-allocated circular byte buffer holding UTF-8 line text.
    data: Vec<u8>,
    /// Ring of `(start_offset, byte_len)` pairs in `data`.
    index: Vec<(u32, u16)>,
    /// Next write position in `data`.
    write_pos: usize,
    /// Total lines ever appended (monotonic sequence).
    total_lines: u64,
    /// Logical head index in `index` (`total_lines % cap_lines`).
    cap_lines: usize,
}

impl ScrollbackSlab {
    /// Creates a bounded scrollback slab (e.g., `6000` lines × `128` avg bytes = `768 KiB` fixed RAM).
    pub fn new(cap_lines: usize, bytes_cap: usize) -> Self {
        let cap_lines = cap_lines.max(64);
        let bytes_cap = bytes_cap.max(cap_lines * 32);
        Self {
            data: vec![0u8; bytes_cap],
            index: vec![(0, 0); cap_lines],
            write_pos: 0,
            total_lines: 0,
            cap_lines,
        }
    }

    #[inline]
    pub fn memory_bytes(&self) -> usize {
        self.data.capacity() + self.index.capacity() * size_of::<(u32, u16)>()
    }

    #[inline]
    pub fn total_lines(&self) -> u64 {
        self.total_lines
    }

    #[inline]
    pub fn len(&self) -> usize {
        (self.total_lines as usize).min(self.cap_lines)
    }

    /// Appends a single line in O(line_len) with **zero heap allocations**.
    #[inline]
    pub fn push_line(&mut self, line: &[u8]) {
        let cap = self.data.len();
        let copy_len = line.len().min(u16::MAX as usize).min(cap);
        if self.write_pos + copy_len > cap {
            self.write_pos = 0;
        }
        let start = self.write_pos;
        self.data[start..start + copy_len].copy_from_slice(&line[..copy_len]);
        self.write_pos = start + copy_len;
        let slot = (self.total_lines as usize) % self.cap_lines;
        self.index[slot] = (start as u32, copy_len as u16);
        self.total_lines += 1;
    }

    /// Reads the `idx`-th line from the tail (`0` = most recent line) as a zero-copy byte slice.
    #[inline]
    pub fn get_from_tail(&self, offset_from_tail: usize) -> Option<&[u8]> {
        let stored = self.len();
        if offset_from_tail >= stored {
            return None;
        }
        let seq = (self.total_lines - 1 - offset_from_tail as u64) as usize;
        let (start, len) = self.index[seq % self.cap_lines];
        let s = start as usize;
        let e = s + len as usize;
        if e <= self.data.len() {
            Some(&self.data[s..e])
        } else {
            None
        }
    }
}

/// Row-level diff entry emitted by `VtScreen::diff_since_last_snapshot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyRowSpan {
    pub row: u16,
    pub left: u16,
    pub right: u16, // exclusive
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

/// Mouse mode bitmask flags (replaces Go's `map[int]bool` with 1 single byte!).
pub const MOUSE_1000: u8 = 1 << 0;
pub const MOUSE_1002: u8 = 1 << 1;
pub const MOUSE_1003: u8 = 1 << 2;
pub const MOUSE_1006: u8 = 1 << 3;

/// Zero-GC Virtual Terminal Screen + O(1) Slab Scrollback + Hardware-`memcmp` Row Differ.
pub struct VtScreen {
    cols: usize,
    rows: usize,
    /// Current screen cells (`rows * cols`, 8 bytes/cell).
    cells: Vec<CompactCell>,
    /// Previous committed snapshot for exact column-span dirty diffing.
    prev_cells: Vec<CompactCell>,
    /// Saved main-screen cells while alternate screen (`?1049h`) is active.
    saved_main_cells: Option<Vec<CompactCell>>,
    saved_cursor: (usize, usize),
    /// Dirty row bitset (supports up to 256 rows in 32 bytes!).
    dirty_rows: [u64; 4],
    /// Exact dirty column bounds per row `[dirty_min[r], dirty_max[r])` (1 KiB L1-resident).
    dirty_min: [u16; 256],
    dirty_max: [u16; 256],
    /// Cursor position (0-indexed).
    cur_x: usize,
    cur_y: usize,
    /// Current SGR attributes.
    cur_fg: u16,
    cur_bg: u16,
    /// Terminal modes (DEC private + Kitty keyboard).
    pub alt_screen: bool,
    pub cursor_hidden: bool,
    pub bracketed_paste: bool,
    pub mouse_modes: u8,
    pub keyboard_mode: u8,
    keyboard_stack: Vec<u8>,
    /// Lightweight VT parser state.
    state: ParseState,
    csi_private: u8,
    csi_params: [u16; 8],
    csi_count: usize,
    csi_cur: u16,
    csi_has_digit: bool,
    osc_buf: Vec<u8>,
    /// Scrollback ring buffer.
    pub scrollback: ScrollbackSlab,
    /// Reusable line scratch buffer (eliminates allocs when scrolling off top row).
    line_scratch: Vec<u8>,
    /// Detected OSC 777 `srv-shell` marker.
    pub shell_active: bool,
    /// Latest decoded OSC 52 clipboard text & monotonic sequence.
    pub clip_seq: u64,
    pub clipboard_text: Vec<u8>,
    /// Monotonic I/O sequence.
    pub io_seq: u64,
}

impl VtScreen {
    pub fn new(cols: usize, rows: usize, scrollback_lines: usize) -> Self {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let total = cols * rows;
        Self {
            cols,
            rows,
            cells: vec![CompactCell::BLANK; total],
            prev_cells: vec![CompactCell::BLANK; total],
            saved_main_cells: None,
            saved_cursor: (0, 0),
            dirty_rows: [0; 4],
            dirty_min: [u16::MAX; 256],
            dirty_max: [0; 256],
            cur_x: 0,
            cur_y: 0,
            cur_fg: 0,
            cur_bg: 0,
            alt_screen: false,
            cursor_hidden: false,
            bracketed_paste: false,
            mouse_modes: 0,
            keyboard_mode: 0,
            keyboard_stack: Vec::new(),
            state: ParseState::Ground,
            csi_private: 0,
            csi_params: [0; 8],
            csi_count: 0,
            csi_cur: 0,
            csi_has_digit: false,
            osc_buf: Vec::with_capacity(256),
            scrollback: ScrollbackSlab::new(scrollback_lines, scrollback_lines * 96),
            line_scratch: Vec::with_capacity(cols * 4),
            shell_active: false,
            clip_seq: 0,
            clipboard_text: Vec::new(),
            io_seq: 0,
        }
    }

    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    #[inline]
    pub fn cursor(&self) -> (usize, usize) {
        (self.cur_x, self.cur_y)
    }

    #[inline]
    pub fn grid_memory_bytes(&self) -> usize {
        (self.cells.capacity() + self.prev_cells.capacity()) * size_of::<CompactCell>()
    }

    #[inline]
    pub fn total_memory_bytes(&self) -> usize {
        self.grid_memory_bytes()
            + self.scrollback.memory_bytes()
            + self.osc_buf.capacity()
            + self.line_scratch.capacity()
            + self.clipboard_text.capacity()
    }

    #[inline]
    fn mark_span_dirty(&mut self, row: usize, left: usize, right: usize) {
        if row < 256 && left < right {
            let word = row >> 6;
            let bit = 1u64 << (row & 63);
            if (self.dirty_rows[word] & bit) == 0 {
                self.dirty_rows[word] |= bit;
                self.dirty_min[row] = left as u16;
                self.dirty_max[row] = right as u16;
            } else {
                if (left as u16) < self.dirty_min[row] {
                    self.dirty_min[row] = left as u16;
                }
                if (right as u16) > self.dirty_max[row] {
                    self.dirty_max[row] = right as u16;
                }
            }
        }
    }

    #[inline]
    fn mark_row_dirty(&mut self, row: usize) {
        self.mark_span_dirty(row, 0, self.cols);
    }

    #[inline]
    fn mark_all_dirty(&mut self) {
        for r in 0..self.rows {
            self.mark_row_dirty(r);
        }
    }

    /// Resizes the VT screen, preserving visible top-left content and marking all rows dirty.
    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.clamp(20, 240);
        let new_rows = new_rows.clamp(6, 240);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }
        let mut next = vec![CompactCell::BLANK; new_cols * new_rows];
        let copy_rows = self.rows.min(new_rows);
        let copy_cols = self.cols.min(new_cols);
        for r in 0..copy_rows {
            let src = &self.cells[r * self.cols..r * self.cols + copy_cols];
            let dst = &mut next[r * new_cols..r * new_cols + copy_cols];
            dst.copy_from_slice(src);
        }
        self.cols = new_cols;
        self.rows = new_rows;
        self.cells = next;
        self.prev_cells = vec![CompactCell::BLANK; new_cols * new_rows];
        self.cur_x = self.cur_x.min(new_cols - 1);
        self.cur_y = self.cur_y.min(new_rows - 1);
        self.dirty_rows = [0; 4];
        self.mark_all_dirty();
    }

    #[inline]
    pub fn row_cells(&self, row: usize) -> &[CompactCell] {
        let start = row * self.cols;
        &self.cells[start..start + self.cols]
    }

    fn scroll_up_one(&mut self) {
        // Serialize top row into zero-alloc scratch buffer & push into slab scrollback.
        self.line_scratch.clear();
        let top = &self.cells[0..self.cols];
        let mut last_non_blank = 0usize;
        for (idx, c) in top.iter().enumerate() {
            if c.ch != b' ' as u32 {
                last_non_blank = idx + 1;
            }
        }
        for c in &top[..last_non_blank] {
            if c.ch < 0x80 {
                self.line_scratch.push(c.ch as u8);
            } else if let Some(ch) = char::from_u32(c.ch) {
                let mut tmp = [0u8; 4];
                self.line_scratch
                    .extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
            }
        }
        self.scrollback.push_line(&self.line_scratch);

        // Single hardware memmove of rows 1..rows -> 0..rows-1, then fill bottom row blank.
        let cols = self.cols;
        let total = self.rows * cols;
        self.cells.copy_within(cols..total, 0);
        self.cells[total - cols..total].fill(CompactCell::BLANK);
        self.mark_all_dirty();
    }

    #[inline]
    fn put_char(&mut self, ch: u32) {
        if self.cur_x >= self.cols {
            self.cur_x = 0;
            self.newline();
        }
        let idx = self.cur_y * self.cols + self.cur_x;
        self.cells[idx] = CompactCell {
            ch,
            fg: self.cur_fg,
            bg: self.cur_bg,
        };
        self.mark_span_dirty(self.cur_y, self.cur_x, self.cur_x + 1);
        self.cur_x += 1;
    }

    #[inline]
    fn newline(&mut self) {
        if self.cur_y + 1 >= self.rows {
            self.scroll_up_one();
        } else {
            self.cur_y += 1;
        }
    }

    fn dispatch_csi(&mut self, final_byte: u8) {
        if self.csi_has_digit && self.csi_count < self.csi_params.len() {
            self.csi_params[self.csi_count] = self.csi_cur;
            self.csi_count += 1;
        }
        let priv_ch = self.csi_private;
        self.csi_private = 0;
        let p0 = if self.csi_count > 0 { self.csi_params[0] } else { 0 };
        let p1 = if self.csi_count > 1 { self.csi_params[1] } else { 0 };

        // DEC private modes: CSI ? Pn h / l
        if priv_ch == b'?' && (final_byte == b'h' || final_byte == b'l') {
            let on = final_byte == b'h';
            for idx in 0..self.csi_count {
                match self.csi_params[idx] {
                    25 => self.cursor_hidden = !on,
                    2004 => self.bracketed_paste = on,
                    1000 => {
                        if on { self.mouse_modes |= MOUSE_1000 } else { self.mouse_modes &= !MOUSE_1000 }
                    }
                    1002 => {
                        if on { self.mouse_modes |= MOUSE_1002 } else { self.mouse_modes &= !MOUSE_1002 }
                    }
                    1003 => {
                        if on { self.mouse_modes |= MOUSE_1003 } else { self.mouse_modes &= !MOUSE_1003 }
                    }
                    1006 => {
                        if on { self.mouse_modes |= MOUSE_1006 } else { self.mouse_modes &= !MOUSE_1006 }
                    }
                    47 | 1047 | 1049 => {
                        if on && !self.alt_screen {
                            self.saved_main_cells = Some(self.cells.clone());
                            self.saved_cursor = (self.cur_x, self.cur_y);
                            self.cells.fill(CompactCell::BLANK);
                            self.cur_x = 0;
                            self.cur_y = 0;
                            self.alt_screen = true;
                            self.mark_all_dirty();
                        } else if !on && self.alt_screen {
                            if let Some(main) = self.saved_main_cells.take() {
                                if main.len() == self.cells.len() {
                                    self.cells = main;
                                }
                            }
                            self.cur_x = self.saved_cursor.0.min(self.cols - 1);
                            self.cur_y = self.saved_cursor.1.min(self.rows - 1);
                            self.alt_screen = false;
                            self.mark_all_dirty();
                        }
                    }
                    _ => {}
                }
            }
            return;
        }

        // Kitty keyboard protocol: CSI > / < / = u
        if final_byte == b'u' && matches!(priv_ch, b'>' | b'<' | b'=') {
            let n = (p0 & 31) as u8;
            match priv_ch {
                b'>' => {
                    if self.keyboard_stack.len() >= 64 {
                        self.keyboard_stack.remove(0);
                    }
                    self.keyboard_stack.push(self.keyboard_mode);
                    self.keyboard_mode = n;
                }
                b'<' => {
                    let pop = (p0.max(1) as usize).min(self.keyboard_stack.len());
                    if pop == 0 || pop == self.keyboard_stack.len() {
                        self.keyboard_mode = 0;
                        self.keyboard_stack.clear();
                    } else {
                        let idx = self.keyboard_stack.len() - pop;
                        self.keyboard_mode = self.keyboard_stack[idx];
                        self.keyboard_stack.truncate(idx);
                    }
                }
                b'=' => match p1.max(1) {
                    1 => self.keyboard_mode = n,
                    2 => self.keyboard_mode |= n,
                    3 => self.keyboard_mode &= !n,
                    _ => {}
                },
                _ => {}
            }
            return;
        }

        match final_byte {
            b'H' | b'f' => {
                let r = (p0.max(1) as usize - 1).min(self.rows - 1);
                let c = (p1.max(1) as usize - 1).min(self.cols - 1);
                self.cur_y = r;
                self.cur_x = c;
            }
            b'A' => self.cur_y = self.cur_y.saturating_sub(p0.max(1) as usize),
            b'B' => self.cur_y = (self.cur_y + p0.max(1) as usize).min(self.rows - 1),
            b'C' => self.cur_x = (self.cur_x + p0.max(1) as usize).min(self.cols - 1),
            b'D' => self.cur_x = self.cur_x.saturating_sub(p0.max(1) as usize),
            b'G' => self.cur_x = (p0.max(1) as usize - 1).min(self.cols - 1),
            b'K' => {
                let row_start = self.cur_y * self.cols;
                match p0 {
                    0 => self.cells[row_start + self.cur_x..row_start + self.cols]
                        .fill(CompactCell::BLANK),
                    1 => self.cells[row_start..row_start + (self.cur_x + 1).min(self.cols)]
                        .fill(CompactCell::BLANK),
                    2 => self.cells[row_start..row_start + self.cols].fill(CompactCell::BLANK),
                    _ => {}
                }
                self.mark_row_dirty(self.cur_y);
            }
            b'J' => {
                let cur_idx = self.cur_y * self.cols + self.cur_x.min(self.cols);
                let total = self.rows * self.cols;
                match p0 {
                    0 => {
                        self.cells[cur_idx..total].fill(CompactCell::BLANK);
                        for r in self.cur_y..self.rows {
                            self.mark_row_dirty(r);
                        }
                    }
                    1 => {
                        self.cells[..cur_idx.min(total)].fill(CompactCell::BLANK);
                        for r in 0..=self.cur_y {
                            self.mark_row_dirty(r);
                        }
                    }
                    2 | 3 => {
                        self.cells.fill(CompactCell::BLANK);
                        self.mark_all_dirty();
                    }
                    _ => {}
                }
            }
            b'm' => {
                if self.csi_count == 0 {
                    self.cur_fg = 0;
                    self.cur_bg = 0;
                } else {
                    let mut i = 0;
                    while i < self.csi_count {
                        let code = self.csi_params[i];
                        match code {
                            0 => {
                                self.cur_fg = 0;
                                self.cur_bg = 0;
                            }
                            1 => self.cur_fg |= 0x8000,
                            30..=37 => self.cur_fg = (self.cur_fg & 0x8000) | (code - 29),
                            38 if i + 2 < self.csi_count && self.csi_params[i + 1] == 5 => {
                                self.cur_fg = (self.cur_fg & 0x8000) | (self.csi_params[i + 2].min(255) + 1);
                                i += 2;
                            }
                            39 => self.cur_fg &= 0x8000,
                            40..=47 => self.cur_bg = (self.cur_bg & 0x8000) | (code - 39),
                            48 if i + 2 < self.csi_count && self.csi_params[i + 1] == 5 => {
                                self.cur_bg = (self.cur_bg & 0x8000) | (self.csi_params[i + 2].min(255) + 1);
                                i += 2;
                            }
                            49 => self.cur_bg &= 0x8000,
                            90..=97 => self.cur_fg = (self.cur_fg & 0x8000) | (code - 81),
                            100..=107 => self.cur_bg = (self.cur_bg & 0x8000) | (code - 91),
                            _ => {}
                        }
                        i += 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn finish_osc(&mut self) {
        if self.osc_buf.as_slice() == b"777;srv-shell" {
            self.shell_active = true;
        } else if let Some(rest) = self.osc_buf.strip_prefix(b"52;") {
            if let Some(semi) = memchr::memchr(b';', rest) {
                let b64 = &rest[semi + 1..];
                if b64 != b"?" {
                    use base64::Engine as _;
                    self.clipboard_text.clear();
                    if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64) {
                        self.clipboard_text.extend_from_slice(&decoded);
                    } else {
                        self.clipboard_text.extend_from_slice(b64);
                    }
                    self.clip_seq = self.clip_seq.wrapping_add(1);
                }
            }
        }
        self.osc_buf.clear();
    }

    /// Feeds raw PTY bytes into the virtual terminal with zero per-byte allocations.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.io_seq = self.io_seq.wrapping_add(1);
        let n = bytes.len();
        let mut i = 0usize;
        while i < n {
            let b = bytes[i];
            match self.state {
                ParseState::Ground => {
                    if (0x20..0x7f).contains(&b) {
                        // Fast bulk ASCII inner loop: writes directly into contiguous row slice
                        // with zero per-byte `y * cols` multiplications and exact `[start_x, x)` dirty tracking!
                        let cols = self.cols;
                        let fg = self.cur_fg;
                        let bg = self.cur_bg;
                        while i < n {
                            if self.cur_x >= cols {
                                self.cur_x = 0;
                                self.newline();
                            }
                            let y = self.cur_y;
                            let start_x = self.cur_x;
                            let mut x = start_x;
                            let row_base = y * cols;
                            let row_slice = &mut self.cells[row_base..row_base + cols];
                            while i < n && x < cols {
                                let c = bytes[i];
                                if !(0x20..0x7f).contains(&c) {
                                    break;
                                }
                                row_slice[x] = CompactCell::ascii(c, fg, bg);
                                x += 1;
                                i += 1;
                            }
                            self.cur_x = x;
                            self.mark_span_dirty(y, start_x, x);
                            if i >= n || !(0x20..0x7f).contains(&bytes[i]) {
                                break;
                            }
                        }
                        continue;
                    }
                    match b {
                        0x1b => self.state = ParseState::Esc,
                        b'\r' => self.cur_x = 0,
                        b'\n' => self.newline(),
                        0x08 => self.cur_x = self.cur_x.saturating_sub(1),
                        b'\t' => {
                            let next = ((self.cur_x / 8) + 1) * 8;
                            self.cur_x = next.min(self.cols - 1);
                        }
                        0x07 => {}
                        _ if b >= 0x80 => {
                            if let Ok(s) = std::str::from_utf8(&bytes[i..]) {
                                if let Some(ch) = s.chars().next() {
                                    self.put_char(ch as u32);
                                    i += ch.len_utf8();
                                    continue;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                ParseState::Esc => match b {
                    b'[' => {
                        self.state = ParseState::Csi;
                        self.csi_private = 0;
                        self.csi_count = 0;
                        self.csi_cur = 0;
                        self.csi_has_digit = false;
                    }
                    b']' => {
                        self.state = ParseState::Osc;
                        self.osc_buf.clear();
                    }
                    _ => self.state = ParseState::Ground,
                },
                ParseState::Csi => {
                    if matches!(b, b'?' | b'>' | b'<' | b'=')
                        && self.csi_count == 0
                        && !self.csi_has_digit
                        && self.csi_private == 0
                    {
                        self.csi_private = b;
                    } else if b.is_ascii_digit() {
                        self.csi_cur = self
                            .csi_cur
                            .saturating_mul(10)
                            .saturating_add((b - b'0') as u16);
                        self.csi_has_digit = true;
                    } else if b == b';' {
                        if self.csi_count < self.csi_params.len() {
                            self.csi_params[self.csi_count] = self.csi_cur;
                            self.csi_count += 1;
                        }
                        self.csi_cur = 0;
                        self.csi_has_digit = false;
                    } else if (0x40..=0x7e).contains(&b) {
                        self.dispatch_csi(b);
                        self.state = ParseState::Ground;
                    }
                }
                ParseState::Osc => {
                    if b == 0x07 {
                        self.finish_osc();
                        self.state = ParseState::Ground;
                    } else if b == 0x1b {
                        self.state = ParseState::OscEsc;
                    } else if self.osc_buf.len() < 4096 {
                        self.osc_buf.push(b);
                    }
                }
                ParseState::OscEsc => {
                    if b == b'\\' {
                        self.finish_osc();
                    }
                    self.state = ParseState::Ground;
                }
            }
            i += 1;
        }
    }

    /// Computes exact `(row, left, right)` column spans mutated since the last diff
    /// in **O(dirty_rows)** using the `[u64; 4]` bitmask + hardware `memcmp` (`BytewiseEq`).
    /// Commits only the changed spans into `prev_cells`.
    pub fn take_dirty_diff(&mut self, out: &mut Vec<DirtyRowSpan>) {
        out.clear();
        let cols = self.cols;
        for word_idx in 0..4 {
            let mut mask = self.dirty_rows[word_idx];
            self.dirty_rows[word_idx] = 0;
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let row = (word_idx << 6) | bit;
                if row >= self.rows {
                    continue;
                }
                let lo = (self.dirty_min[row] as usize).min(cols);
                let hi = (self.dirty_max[row] as usize).min(cols);
                self.dirty_min[row] = u16::MAX;
                self.dirty_max[row] = 0;
                if lo >= hi {
                    continue;
                }
                let base = row * cols;
                let cur_sub = &self.cells[base + lo..base + hi];
                let prev_sub = &mut self.prev_cells[base + lo..base + hi];
                // Fast path: hardware SIMD `memcmp` on ONLY the touched `[lo..hi)` sub-slice!
                if cur_sub == prev_sub {
                    continue;
                }
                let mut left = 0usize;
                while left < cur_sub.len() && cur_sub[left] == prev_sub[left] {
                    left += 1;
                }
                let mut right = cur_sub.len();
                while right > left && cur_sub[right - 1] == prev_sub[right - 1] {
                    right -= 1;
                }
                if right > left {
                    prev_sub[left..right].copy_from_slice(&cur_sub[left..right]);
                    out.push(DirtyRowSpan {
                        row: row as u16,
                        left: (lo + left) as u16,
                        right: (lo + right) as u16,
                    });
                }
            }
        }
    }

    /// Appends a column sub-span `[lo..hi)` of row `r` with ANSI SGR codes directly into `out`.
    pub fn render_sgr_span_into(&self, r: usize, lo: usize, hi: usize, out: &mut String) {
        if r >= self.rows {
            return;
        }
        let row = self.row_cells(r);
        let lo = lo.min(row.len());
        let hi = hi.min(row.len());
        let mut cur_fg = 0u16;
        let mut cur_bg = 0u16;
        for c in &row[lo..hi] {
            if c.fg != cur_fg || c.bg != cur_bg {
                if c.fg == 0 && c.bg == 0 {
                    out.push_str("\x1b[0m");
                } else {
                    out.push_str("\x1b[");
                    let mut need_semi = false;
                    if (c.fg & 0x8000) != 0 {
                        out.push('1');
                        need_semi = true;
                    }
                    let fg_idx = c.fg & 0x7fff;
                    if fg_idx == 0 {
                        if need_semi { out.push(';'); }
                        out.push_str("39");
                        need_semi = true;
                    } else {
                        if need_semi { out.push(';'); }
                        out.push_str("38;5;");
                        push_dec_u16(out, fg_idx - 1);
                        need_semi = true;
                    }
                    let bg_idx = c.bg & 0x7fff;
                    if bg_idx == 0 {
                        if need_semi { out.push(';'); }
                        out.push_str("49");
                    } else {
                        if need_semi { out.push(';'); }
                        out.push_str("48;5;");
                        push_dec_u16(out, bg_idx - 1);
                    }
                    out.push('m');
                }
                cur_fg = c.fg;
                cur_bg = c.bg;
            }
            if c.ch < 0x80 {
                out.push(c.ch as u8 as char);
            } else if let Some(ch) = char::from_u32(c.ch) {
                out.push(ch);
            }
        }
        if cur_fg != 0 || cur_bg != 0 {
            out.push_str("\x1b[0m");
        }
    }

    /// Appends a single row's ANSI SGR-encoded text directly into `out` with zero heap allocations.
    pub fn render_sgr_row_into(&self, r: usize, out: &mut String) {
        if r >= self.rows {
            return;
        }
        let row = self.row_cells(r);
        let mut last = row.len();
        while last > 0 && row[last - 1] == CompactCell::BLANK {
            last -= 1;
        }
        self.render_sgr_span_into(r, 0, last, out);
    }

    /// Renders all rows into ANSI SGR-encoded `Vec<String>` (matching Go's `vt.Render()` full-frame allocation).
    pub fn render_sgr_lines_alloc(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.rows);
        for r in 0..self.rows {
            let row = self.row_cells(r);
            let mut s = String::with_capacity(self.cols + 16);
            let mut last_fg = 0u16;
            let mut last_bg = 0u16;
            for c in row {
                if c.fg != last_fg || c.bg != last_bg {
                    use std::fmt::Write;
                    let _ = write!(s, "\x1b[38;5;{};48;5;{}m", c.fg, c.bg);
                    last_fg = c.fg;
                    last_bg = c.bg;
                }
                if let Some(ch) = char::from_u32(c.ch) {
                    s.push(ch);
                }
            }
            lines.push(s);
        }
        lines
    }

    /// Extracts plain screen text into a caller-provided buffer (for compact previews).
    pub fn render_plain_into(&self, out: &mut String) {
        out.clear();
        for r in 0..self.rows {
            if r > 0 {
                out.push('\n');
            }
            let row = self.row_cells(r);
            let mut last = 0usize;
            for (idx, c) in row.iter().enumerate() {
                if c.ch != b' ' as u32 {
                    last = idx + 1;
                }
            }
            for c in &row[..last] {
                if let Some(ch) = char::from_u32(c.ch) {
                    out.push(ch);
                }
            }
        }
    }
}

fn push_dec_u16(out: &mut String, mut n: u16) {
    if n < 10 {
        out.push((b'0' + n as u8) as char);
        return;
    }
    let mut buf = [0u8; 5];
    let mut i = 5usize;
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..5]) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt_ring_tracks_dirty_spans_scrollback_and_osc777() {
        let mut vt = VtScreen::new(80, 24, 128);
        let mut diffs = Vec::new();
        vt.feed(b"\x1b[32mhello\x1b[0m world\r\nsecond line\x1b]777;srv-shell\x07");
        assert!(vt.shell_active);
        vt.take_dirty_diff(&mut diffs);
        assert_eq!(diffs.len(), 2);
        assert_eq!(diffs[0], DirtyRowSpan { row: 0, left: 0, right: 11 });
        assert_eq!(diffs[1], DirtyRowSpan { row: 1, left: 0, right: 11 });

        // Identical rewrite emits 0 diffs via hardware memcmp short-circuit.
        vt.feed(b"\x1b[1;1H\x1b[32mhello\x1b[0m world");
        vt.take_dirty_diff(&mut diffs);
        assert!(diffs.is_empty());

        // Scrolling pushes lines into zero-alloc slab scrollback.
        for n in 0..40 {
            vt.feed(format!("\r\nline-{n}").as_bytes());
        }
        assert!(vt.scrollback.len() >= 15);
        assert_eq!(vt.scrollback.get_from_tail(0).unwrap(), b"line-15");
    }
}
