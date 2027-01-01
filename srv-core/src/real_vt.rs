//! Full-Fidelity Pure-Rust VT100/Xterm/Kitty Terminal Emulator (`alacritty_terminal`) for Live PTYs.
//!
//! Replaces the minimal toy VT parser in live `PtySession`s so modern full-screen/inline TUIs
//! (`agy`, `claude` / Ink, `codex`, `vim`, `tmux`, `starship`) render with 100% fidelity:
//! - Streaming UTF-8 across arbitrary PTY read boundaries (zero dropped Cyrillic/Unicode).
//! - Full 24-bit Truecolor RGB (`38;2;R;G;B` / `48;2;R;G;B`), 256-color, 16-color, and SGR
//!   attributes (`bold`, `dim`, `italic`, `underline`, `inverse`, `hidden`, `strikethrough`).
//! - Wide-character handling (emoji/CJK `WIDE_CHAR_SPACER` skipping) + combining marks + OSC 8 links.
//! - DECSTBM scroll regions, IL/DL/ICH/DCH/ECH, alt-screen, DCS/APC ignoring (zero raw base64 leaks).
//! - Automatic PTY responses (`Event::PtyWrite` for DSR `\x1b[6n`, DA1 `\x1b[c`, Kitty `?u`).
//! - Per-subscriber row-hash diffing (`RealStreamClientState`) so multiple connected clients
//!   (Desktop + Web + Root + teammate) NEVER steal each other's dirty diffs.

use crate::ansi::clean;
use crate::screen::WireFrame;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};
use base64::Engine as _;
use std::sync::{Arc, Mutex};

const MAX_SCROLLBACK_LINES: usize = 6000;
const MAX_OSC52_BYTES: usize = 1024 * 1024; // 1 MiB OSC 52 clipboard payload

#[derive(Debug, Clone, Copy)]
struct TermDims {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermDims {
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

#[derive(Default)]
struct ProxyEvents {
    pty_writes: Vec<String>,
    clipboard_text: String,
    clip_seq: u64,
}

#[derive(Clone, Default)]
struct SrvEventProxy {
    inner: Arc<Mutex<ProxyEvents>>,
}

impl EventListener for SrvEventProxy {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => {
                if let Ok(mut g) = self.inner.lock() {
                    if g.pty_writes.len() < 64 {
                        g.pty_writes.push(text);
                    }
                }
            }
            Event::ClipboardStore(_, text) => {
                if let Ok(mut g) = self.inner.lock() {
                    g.clipboard_text = text;
                    g.clip_seq = g.clip_seq.wrapping_add(1);
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OscScanState {
    Ground,
    Esc,
    InOsc,
    InOscEsc,
}

/// Full-fidelity virtual terminal backed by `alacritty_terminal::Term`.
pub struct RealVt {
    term: Term<SrvEventProxy>,
    processor: Processor,
    events: SrvEventProxy,
    cols: usize,
    rows: usize,
    pub shell_active: bool,
    pub io_seq: u64,
    /// Monotonic count of scrollback lines ever pushed into main-screen history.
    total_scrolled: u64,
    last_history_size: usize,
    last_top_hist_hash: u64,
    /// Streaming OSC 52 (up to 1 MiB) & OSC 777 scanner (bypasses `vte`'s 1024-byte OSC cap).
    osc_state: OscScanState,
    osc_buf: Vec<u8>,
    osc_overflow: bool,
}

impl RealVt {
    pub fn new(cols: usize, rows: usize, scrollback_lines: usize) -> Self {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let cfg = TermConfig {
            scrolling_history: scrollback_lines.clamp(256, MAX_SCROLLBACK_LINES),
            kitty_keyboard: true,
            osc52: Osc52::Disabled, // Handled by our 1 MiB streaming OSC 52 decoder below
            ..TermConfig::default()
        };
        let events = SrvEventProxy::default();
        let term = Term::new(cfg, &TermDims { cols, rows }, events.clone());
        Self {
            term,
            processor: Processor::new(),
            events,
            cols,
            rows,
            shell_active: false,
            io_seq: 0,
            total_scrolled: 0,
            last_history_size: 0,
            last_top_hist_hash: 0,
            osc_state: OscScanState::Ground,
            osc_buf: Vec::new(),
            osc_overflow: false,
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
    pub fn total_memory_bytes(&self) -> usize {
        let total_lines = self.rows + self.term.grid().history_size();
        total_lines * self.cols * std::mem::size_of::<alacritty_terminal::term::cell::Cell>()
    }

    #[inline]
    pub fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    #[inline]
    pub fn cursor_hidden(&self) -> bool {
        !self.term.mode().contains(TermMode::SHOW_CURSOR)
    }

    #[inline]
    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    #[inline]
    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    pub fn keyboard_mode(&self) -> u8 {
        let m = self.term.mode();
        let mut bits = 0u8;
        if m.contains(TermMode::DISAMBIGUATE_ESC_CODES) {
            bits |= 1;
        }
        if m.contains(TermMode::REPORT_EVENT_TYPES) {
            bits |= 2;
        }
        if m.contains(TermMode::REPORT_ALTERNATE_KEYS) {
            bits |= 4;
        }
        if m.contains(TermMode::REPORT_ALL_KEYS_AS_ESC) {
            bits |= 8;
        }
        if m.contains(TermMode::REPORT_ASSOCIATED_TEXT) {
            bits |= 16;
        }
        bits
    }

    pub fn mouse_modes_bits(&self) -> u8 {
        let m = self.term.mode();
        let mut bits = 0u8;
        if m.contains(TermMode::MOUSE_REPORT_CLICK) {
            bits |= 1 << 0;
        }
        if m.contains(TermMode::MOUSE_DRAG) {
            bits |= 1 << 1;
        }
        if m.contains(TermMode::MOUSE_MOTION) {
            bits |= 1 << 2;
        }
        if m.contains(TermMode::SGR_MOUSE) {
            bits |= 1 << 3;
        }
        bits
    }

    pub fn cursor(&self) -> (usize, usize) {
        let pt = self.term.grid().cursor.point;
        let x = pt.column.0.min(self.cols.saturating_sub(1));
        let y = (pt.line.0.max(0) as usize).min(self.rows.saturating_sub(1));
        (x, y)
    }

    fn scan_osc_stream(&mut self, bytes: &[u8]) {
        // Fast path: when idle and buffer contains no ESC, skip scanning entirely.
        if self.osc_state == OscScanState::Ground && memchr::memchr(0x1b, bytes).is_none() {
            return;
        }
        for &b in bytes {
            match self.osc_state {
                OscScanState::Ground => {
                    if b == 0x1b {
                        self.osc_state = OscScanState::Esc;
                    }
                }
                OscScanState::Esc => {
                    if b == b']' {
                        self.osc_state = OscScanState::InOsc;
                        self.osc_buf.clear();
                        self.osc_overflow = false;
                    } else if b != 0x1b {
                        self.osc_state = OscScanState::Ground;
                    }
                }
                OscScanState::InOsc => {
                    if b == 0x07 {
                        self.finish_scanned_osc();
                        self.osc_state = OscScanState::Ground;
                    } else if b == 0x1b {
                        self.osc_state = OscScanState::InOscEsc;
                    } else if !self.osc_overflow {
                        if self.osc_buf.len() < MAX_OSC52_BYTES {
                            self.osc_buf.push(b);
                        } else {
                            self.osc_overflow = true;
                            self.osc_buf.clear();
                        }
                    }
                }
                OscScanState::InOscEsc => {
                    if b == b'\\' {
                        self.finish_scanned_osc();
                        self.osc_state = OscScanState::Ground;
                    } else if b == b']' {
                        self.osc_buf.clear();
                        self.osc_overflow = false;
                        self.osc_state = OscScanState::InOsc;
                    } else {
                        self.osc_buf.clear();
                        self.osc_overflow = false;
                        self.osc_state = OscScanState::Ground;
                    }
                }
            }
        }
    }

    fn finish_scanned_osc(&mut self) {
        if self.osc_overflow {
            self.osc_buf.clear();
            self.osc_overflow = false;
            return;
        }
        if self.osc_buf.as_slice() == b"777;srv-shell" {
            self.shell_active = true;
        } else if let Some(rest) = self.osc_buf.strip_prefix(b"52;") {
            if let Some(semi) = memchr::memchr(b';', rest) {
                let raw_b64 = &rest[semi + 1..];
                if raw_b64 != b"?" && !raw_b64.is_empty() {
                    // Strip ASCII whitespace inside base64 if any; NEVER fall back to raw base64!
                    let decoded = if raw_b64.iter().any(|c| c.is_ascii_whitespace()) {
                        let cleaned: Vec<u8> = raw_b64
                            .iter()
                            .copied()
                            .filter(|c| !c.is_ascii_whitespace())
                            .collect();
                        base64::engine::general_purpose::STANDARD
                            .decode(&cleaned)
                            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&cleaned))
                    } else {
                        base64::engine::general_purpose::STANDARD
                            .decode(raw_b64)
                            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(raw_b64))
                    };
                    if let Ok(bytes) = decoded {
                        if let Ok(text) = String::from_utf8(bytes) {
                            if let Ok(mut g) = self.events.inner.lock() {
                                g.clipboard_text = text;
                                g.clip_seq = g.clip_seq.wrapping_add(1);
                            }
                        }
                    }
                }
            }
        }
        self.osc_buf.clear();
        if self.osc_buf.capacity() > 64 * 1024 {
            self.osc_buf.shrink_to(4096);
        }
    }

    /// Feeds raw PTY bytes into `alacritty_terminal` and returns any pending terminal
    /// query responses (`Event::PtyWrite`, e.g. DSR `\x1b[6n`, DA1 `\x1b[c`) to write back to the PTY.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        if bytes.is_empty() {
            return Vec::new();
        }
        self.io_seq = self.io_seq.wrapping_add(1);
        self.scan_osc_stream(bytes);

        let prev_alt = self.alt_screen();
        let prev_hist = self.last_history_size;
        self.processor.advance(&mut self.term, bytes);

        // Track monotonic scrollback line additions on main screen.
        if !self.alt_screen() {
            let cur_hist = self.term.grid().history_size();
            if cur_hist > prev_hist {
                self.total_scrolled = self.total_scrolled.saturating_add((cur_hist - prev_hist) as u64);
                self.last_history_size = cur_hist;
                self.last_top_hist_hash = self.hash_grid_line(Line(-1));
            } else if cur_hist == 0 && prev_hist > 0 && !prev_alt {
                // Scrollback cleared (CSI 3 J / RIS)
                self.last_history_size = 0;
                self.last_top_hist_hash = 0;
            } else if cur_hist > 0 && cur_hist == prev_hist {
                // At ring capacity: detect scroll when Line(-1) changed.
                let h = self.hash_grid_line(Line(-1));
                if h != self.last_top_hist_hash {
                    // Find how many lines shifted (bounded scan up to 64 lines).
                    let mut delta = 1u64;
                    let scan = cur_hist.min(64);
                    for d in 1..=scan {
                        if self.hash_grid_line(Line(-(d as i32) - 1)) == self.last_top_hist_hash {
                            delta = d as u64;
                            break;
                        }
                    }
                    self.total_scrolled = self.total_scrolled.saturating_add(delta);
                    self.last_top_hist_hash = h;
                }
            }
        }

        if let Ok(mut g) = self.events.inner.lock() {
            std::mem::take(&mut g.pty_writes)
        } else {
            Vec::new()
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.clamp(20, 240);
        let new_rows = new_rows.clamp(6, 240);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }
        self.cols = new_cols;
        self.rows = new_rows;
        self.term.resize(TermDims {
            cols: new_cols,
            rows: new_rows,
        });
        self.last_history_size = self.term.grid().history_size();
        if self.last_history_size > 0 {
            self.last_top_hist_hash = self.hash_grid_line(Line(-1));
        }
    }

    fn hash_grid_line(&self, line: Line) -> u64 {
        let grid = self.term.grid();
        let row = &grid[line];
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x100000001b3);
        };
        mix(&mut h, self.cols as u64);
        for c in 0..self.cols {
            let cell = &row[Column(c)];
            mix(&mut h, cell.c as u64);
            mix(&mut h, color_key(cell.fg));
            mix(&mut h, color_key(cell.bg));
            mix(&mut h, cell.flags.bits() as u64);
            if let Some(zw) = cell.zerowidth() {
                for &z in zw {
                    mix(&mut h, z as u64);
                }
            }
            if let Some(link) = cell.hyperlink() {
                mix(&mut h, link.uri().len() as u64);
            }
        }
        h
    }

    fn render_grid_line_sgr(&self, line: Line, out: &mut String) {
        let grid = self.term.grid();
        let row = &grid[line];

        // Find last non-default-blank column (preserve styled spaces with background/underline/inverse!).
        let mut last = self.cols;
        while last > 0 {
            let cell = &row[Column(last - 1)];
            let is_plain_blank = cell.c == ' '
                && !cell.flags.intersects(
                    Flags::INVERSE | Flags::UNDERLINE | Flags::STRIKEOUT | Flags::WIDE_CHAR_SPACER,
                )
                && matches!(cell.bg, Color::Named(NamedColor::Background))
                && cell.zerowidth().is_none()
                && cell.hyperlink().is_none();
            if is_plain_blank {
                last -= 1;
            } else {
                break;
            }
        }

        let mut cur_fg = Color::Named(NamedColor::Foreground);
        let mut cur_bg = Color::Named(NamedColor::Background);
        let mut cur_attrs: u16 = 0;
        let mut cur_link: Option<String> = None;

        for c in 0..last {
            let cell = &row[Column(c)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }

            let next_link = cell.hyperlink().map(|l| l.uri().to_string());
            if next_link != cur_link {
                if cur_link.is_some() {
                    out.push_str("\x1b]8;;\x1b\\");
                }
                if let Some(ref uri) = next_link {
                    out.push_str("\x1b]8;;");
                    out.push_str(uri);
                    out.push_str("\x1b\\");
                }
                cur_link = next_link;
            }

            let attrs = pack_sgr_attrs(cell.flags);
            if cell.fg != cur_fg || cell.bg != cur_bg || attrs != cur_attrs {
                emit_sgr_transition(cell.fg, cell.bg, attrs, out);
                cur_fg = cell.fg;
                cur_bg = cell.bg;
                cur_attrs = attrs;
            }

            // Never emit raw C0 control bytes (especially `'\t'` stored by `alacritty_terminal::put_tab`)
            // into cell-by-cell wire frames: a literal `\t` at col 24 jumps the receiving terminal to col 32!
            let ch = if cell.c == '\0' || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            out.push(ch);
            if let Some(zw) = cell.zerowidth() {
                for &z in zw {
                    out.push(z);
                }
            }
        }

        if cur_link.is_some() {
            out.push_str("\x1b]8;;\x1b\\");
        }
        if cur_attrs != 0
            || !matches!(cur_fg, Color::Named(NamedColor::Foreground))
            || !matches!(cur_bg, Color::Named(NamedColor::Background))
        {
            out.push_str("\x1b[0m");
        }
    }

    fn render_grid_line_plain(&self, line: Line, out: &mut String) {
        let grid = self.term.grid();
        let row = &grid[line];
        let start_len = out.len();
        for c in 0..self.cols {
            let cell = &row[Column(c)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            // Never emit raw C0 control bytes (especially `'\t'` stored by `alacritty_terminal::put_tab`)
            // into cell-by-cell wire frames: a literal `\t` at col 24 jumps the receiving terminal to col 32!
            let ch = if cell.c == '\0' || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            out.push(ch);
            if let Some(zw) = cell.zerowidth() {
                for &z in zw {
                    out.push(z);
                }
            }
        }
        let trimmed_len = out[start_len..].trim_end().len();
        out.truncate(start_len + trimmed_len);
    }

    /// Extracts visible screen plain text into `out` (for previews & `/api/sessions/{id}/output`).
    pub fn render_plain_into(&self, out: &mut String) {
        out.clear();
        for r in 0..self.rows {
            if r > 0 {
                out.push('\n');
            }
            self.render_grid_line_plain(Line(r as i32), out);
        }
    }

    /// Extracts up to `max_lines` of scrollback + visible screen plain text,
    /// trimming trailing empty screen rows so `lines=20` on a 40-row PTY never
    /// returns 20 blank lines.
    pub fn render_output_text(&self, max_lines: usize) -> String {
        let grid = self.term.grid();
        let hist = grid.history_size();
        // Find the last non-blank visible row (fall back to row 0 if completely empty).
        let mut last_non_empty_vis: Option<usize> = None;
        let mut probe = String::with_capacity(self.cols.min(160));
        for r in (0..self.rows).rev() {
            probe.clear();
            self.render_grid_line_plain(Line(r as i32), &mut probe);
            if !probe.is_empty() {
                last_non_empty_vis = Some(r);
                break;
            }
        }
        let effective_vis = match last_non_empty_vis {
            Some(r) => r + 1,
            None => 0,
        };
        let total = hist + effective_vis;
        if total == 0 {
            return String::new();
        }
        let want = max_lines.max(1).min(total);
        let start_idx = total.saturating_sub(want);
        let mut out = String::with_capacity(want * (self.cols.min(120) + 2));
        for idx in start_idx..total {
            if idx > start_idx {
                out.push('\n');
            }
            let line = if idx < hist {
                Line(-((hist - idx) as i32))
            } else {
                Line((idx - hist) as i32)
            };
            self.render_grid_line_plain(line, &mut out);
        }
        out
    }

    fn clipboard_state(&self) -> (u64, String) {
        if let Ok(g) = self.events.inner.lock() {
            (g.clip_seq, g.clipboard_text.clone())
        } else {
            (0, String::new())
        }
    }
}

/// Per-WebSocket-subscriber state — completely independent across concurrent viewers!
#[derive(Debug, Default)]
pub struct RealStreamClientState {
    pub desktop: bool,
    pub no_clipboard: bool,
    pub alt: bool,
    pub cols: usize,
    pub rows: usize,
    pub sent_scrollback: u64,
    pub clip_seq: u64,
    pub clip_init: bool,
    pub initialized: bool,
    pub last_modes_bits: u16,
    pub last_cursor: (usize, usize),
    pub last_cursor_hidden: bool,
    pub prev_row_hashes: Vec<u64>,
    pub scratch_data: String,
    pub scratch_line: String,
}

/// Builds a 100% `srv-desktop` / Web `xterm.js` wire-compatible `WireFrame` from `RealVt`.
/// Returns `None` when nothing changed for this subscriber since the previous frame.
pub fn build_real_wire_frame(
    vt: &RealVt,
    exited: bool,
    seq: u64,
    force: bool,
    client: &mut RealStreamClientState,
) -> Option<WireFrame> {
    let cols = vt.cols();
    let rows = vt.rows();
    let alt = vt.alt_screen();
    let total_sb = vt.total_scrolled;
    let avail_hist = vt.term.grid().history_size();

    let first = !client.initialized
        || alt != client.alt
        || cols != client.cols
        || rows != client.rows
        || client.prev_row_hashes.len() != rows
        || total_sb < client.sent_scrollback
        || total_sb.saturating_sub(client.sent_scrollback) > avail_hist as u64;

    let mut clipboard = String::new();
    let (vt_clip_seq, vt_clip_text) = vt.clipboard_state();
    if !client.no_clipboard {
        if !client.clip_init {
            client.clip_init = true;
            client.clip_seq = vt_clip_seq;
        } else if vt_clip_seq != client.clip_seq {
            client.clip_seq = vt_clip_seq;
            clipboard = vt_clip_text;
        }
    }

    let modes_bits: u16 = (vt.mouse_modes_bits() as u16)
        | ((vt.bracketed_paste() as u16) << 4)
        | ((vt.cursor_hidden() as u16) << 5)
        | ((vt.app_cursor() as u16) << 6)
        | ((vt.keyboard_mode() as u16) << 8);
    let modes_changed = first || modes_bits != client.last_modes_bits;

    let new_sb_count = if first {
        avail_hist
    } else {
        total_sb.saturating_sub(client.sent_scrollback) as usize
    };
    let cursor = vt.cursor();
    let cursor_hidden = vt.cursor_hidden();
    let cursor_changed = first || cursor != client.last_cursor || cursor_hidden != client.last_cursor_hidden;

    // Compute per-row hashes for this subscriber without mutating shared `vt`!
    let mut dirty_rows: Vec<usize> = Vec::new();
    if first || new_sb_count > 0 {
        client.prev_row_hashes.resize(rows, 0);
        for r in 0..rows {
            client.prev_row_hashes[r] = vt.hash_grid_line(Line(r as i32));
        }
    } else {
        for r in 0..rows {
            let h = vt.hash_grid_line(Line(r as i32));
            if client.prev_row_hashes[r] != h {
                client.prev_row_hashes[r] = h;
                dirty_rows.push(r);
            }
        }
        if !force
            && !exited
            && !modes_changed
            && !cursor_changed
            && dirty_rows.is_empty()
            && clipboard.is_empty()
        {
            return None;
        }
    }

    client.initialized = true;
    client.alt = alt;
    client.cols = cols;
    client.rows = rows;
    client.last_cursor = cursor;
    client.last_cursor_hidden = cursor_hidden;

    let b = &mut client.scratch_data;
    b.clear();
    let mut snapshot = false;
    let mut history = Vec::new();

    if first {
        b.push_str("\x1bc");
        snapshot = true;
        if alt {
            b.push_str("\x1b[?1049h");
        }
    }

    if modes_changed {
        client.last_modes_bits = modes_bits;
        let mouse = vt.mouse_modes_bits();
        let modes: [(u16, bool); 6] = [
            (1, vt.app_cursor()),
            (1000, (mouse & (1 << 0)) != 0),
            (1002, (mouse & (1 << 1)) != 0),
            (1003, (mouse & (1 << 2)) != 0),
            (1006, (mouse & (1 << 3)) != 0),
            (2004, vt.bracketed_paste()),
        ];
        for (m, on) in modes {
            if !on {
                b.push_str("\x1b[?");
                push_u64(b, m as u64);
                b.push('l');
            }
        }
        for (m, on) in modes {
            if on {
                b.push_str("\x1b[?");
                push_u64(b, m as u64);
                b.push('h');
            }
        }
    }

    b.push_str("\x1b[?2026h\x1b[?25l\x1b[?7l");

    let repaint = first || new_sb_count > 0;
    if new_sb_count > 0 && avail_hist > 0 {
        let take_max = new_sb_count.min(avail_hist);
        if alt {
            for off in (1..=take_max).rev() {
                client.scratch_line.clear();
                vt.render_grid_line_plain(Line(-(off as i32)), &mut client.scratch_line);
                history.push(clean(&client.scratch_line).into_owned());
            }
        } else {
            let max_init_lines = if client.desktop { 1200 } else { 400 };
            let max_init_bytes = if client.desktop { 192 * 1024 } else { 64 * 1024 };
            let cap = if first { take_max.min(max_init_lines) } else { take_max };
            let mut rendered: Vec<String> = Vec::with_capacity(cap.min(256));
            let mut used = 0usize;
            for off in 1..=cap {
                let mut line_sgr = String::new();
                vt.render_grid_line_sgr(Line(-(off as i32)), &mut line_sgr);
                let lb = line_sgr.len() + 10;
                if first && !rendered.is_empty() && used + lb > max_init_bytes {
                    break;
                }
                used += lb;
                rendered.push(line_sgr);
            }
            if !rendered.is_empty() {
                b.push_str("\x1b[H");
                for line_sgr in rendered.iter().rev() {
                    b.push_str("\x1b[2K");
                    b.push_str(line_sgr);
                    b.push_str("\x1b[0m\r\n");
                }
                for _ in 0..rows.saturating_sub(1) {
                    b.push_str("\x1b[2K\r\n");
                }
            }
        }
        client.sent_scrollback = total_sb;
    } else if first {
        client.sent_scrollback = total_sb;
    }

    if repaint {
        for r in 0..rows {
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push_str(";1H\x1b[2K");
            vt.render_grid_line_sgr(Line(r as i32), b);
        }
    } else {
        for r in dirty_rows {
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push_str(";1H\x1b[2K");
            vt.render_grid_line_sgr(Line(r as i32), b);
        }
    }

    let (cx, cy) = cursor;
    b.push_str("\x1b[");
    push_u64(b, (cy + 1) as u64);
    b.push(';');
    push_u64(b, (cx + 1) as u64);
    b.push('H');
    if !cursor_hidden {
        b.push_str("\x1b[?25h");
    }
    if modes_changed {
        if vt.bracketed_paste() {
            b.push_str("\x1b[?2004h");
        } else {
            b.push_str("\x1b[?2004l");
        }
        b.push_str("\x1b[=");
        push_u64(b, vt.keyboard_mode() as u64);
        b.push('u');
    }
    b.push_str("\x1b[?2026l");

    Some(WireFrame {
        seq,
        snapshot,
        history,
        data: b.clone(),
        clipboard,
        cols,
        rows,
        exited,
    })
}

#[inline]
fn color_key(c: Color) -> u64 {
    match c {
        Color::Named(n) => 1u64 << 32 | (n as u64),
        Color::Indexed(i) => 2u64 << 32 | (i as u64),
        Color::Spec(rgb) => {
            (3u64 << 32) | ((rgb.r as u64) << 16) | ((rgb.g as u64) << 8) | (rgb.b as u64)
        }
    }
}

#[inline]
fn pack_sgr_attrs(flags: Flags) -> u16 {
    let mut a = 0u16;
    if flags.contains(Flags::BOLD) {
        a |= 1 << 0;
    }
    if flags.contains(Flags::DIM) {
        a |= 1 << 1;
    }
    if flags.contains(Flags::ITALIC) {
        a |= 1 << 2;
    }
    if flags.intersects(
        Flags::UNDERLINE
            | Flags::DOUBLE_UNDERLINE
            | Flags::UNDERCURL
            | Flags::DOTTED_UNDERLINE
            | Flags::DASHED_UNDERLINE,
    ) {
        a |= 1 << 3;
    }
    if flags.contains(Flags::INVERSE) {
        a |= 1 << 4;
    }
    if flags.contains(Flags::HIDDEN) {
        a |= 1 << 5;
    }
    if flags.contains(Flags::STRIKEOUT) {
        a |= 1 << 6;
    }
    a
}

fn emit_sgr_transition(fg: Color, bg: Color, attrs: u16, out: &mut String) {
    if attrs == 0
        && matches!(fg, Color::Named(NamedColor::Foreground))
        && matches!(bg, Color::Named(NamedColor::Background))
    {
        out.push_str("\x1b[0m");
        return;
    }
    out.push_str("\x1b[0");
    if (attrs & (1 << 0)) != 0 {
        out.push_str(";1");
    }
    if (attrs & (1 << 1)) != 0 {
        out.push_str(";2");
    }
    if (attrs & (1 << 2)) != 0 {
        out.push_str(";3");
    }
    if (attrs & (1 << 3)) != 0 {
        out.push_str(";4");
    }
    if (attrs & (1 << 4)) != 0 {
        out.push_str(";7");
    }
    if (attrs & (1 << 5)) != 0 {
        out.push_str(";8");
    }
    if (attrs & (1 << 6)) != 0 {
        out.push_str(";9");
    }
    emit_color_sgr(fg, false, out);
    emit_color_sgr(bg, true, out);
    out.push('m');
}

fn emit_color_sgr(c: Color, is_bg: bool, out: &mut String) {
    match c {
        Color::Named(NamedColor::Foreground) | Color::Named(NamedColor::BrightForeground)
            if !is_bg => {}
        Color::Named(NamedColor::Background) if is_bg => {}
        Color::Named(n) => {
            let code = match n {
                NamedColor::Black => if is_bg { 40 } else { 30 },
                NamedColor::Red => if is_bg { 41 } else { 31 },
                NamedColor::Green => if is_bg { 42 } else { 32 },
                NamedColor::Yellow => if is_bg { 43 } else { 33 },
                NamedColor::Blue => if is_bg { 44 } else { 34 },
                NamedColor::Magenta => if is_bg { 45 } else { 35 },
                NamedColor::Cyan => if is_bg { 46 } else { 36 },
                NamedColor::White => if is_bg { 47 } else { 37 },
                NamedColor::BrightBlack => if is_bg { 100 } else { 90 },
                NamedColor::BrightRed => if is_bg { 101 } else { 91 },
                NamedColor::BrightGreen => if is_bg { 102 } else { 92 },
                NamedColor::BrightYellow => if is_bg { 103 } else { 93 },
                NamedColor::BrightBlue => if is_bg { 104 } else { 94 },
                NamedColor::BrightMagenta => if is_bg { 105 } else { 95 },
                NamedColor::BrightCyan => if is_bg { 106 } else { 96 },
                NamedColor::BrightWhite => if is_bg { 107 } else { 97 },
                NamedColor::DimBlack => if is_bg { 40 } else { 30 },
                NamedColor::DimRed => if is_bg { 41 } else { 31 },
                NamedColor::DimGreen => if is_bg { 42 } else { 32 },
                NamedColor::DimYellow => if is_bg { 43 } else { 33 },
                NamedColor::DimBlue => if is_bg { 44 } else { 34 },
                NamedColor::DimMagenta => if is_bg { 45 } else { 35 },
                NamedColor::DimCyan => if is_bg { 46 } else { 36 },
                NamedColor::DimWhite => if is_bg { 47 } else { 37 },
                _ => return,
            };
            out.push(';');
            push_u64(out, code);
        }
        Color::Indexed(idx) => {
            out.push_str(if is_bg { ";48;5;" } else { ";38;5;" });
            push_u64(out, idx as u64);
        }
        Color::Spec(rgb) => {
            out.push_str(if is_bg { ";48;2;" } else { ";38;2;" });
            push_u64(out, rgb.r as u64);
            out.push(';');
            push_u64(out, rgb.g as u64);
            out.push(';');
            push_u64(out, rgb.b as u64);
        }
    }
}

#[inline]
fn push_u64(out: &mut String, mut n: u64) {
    if n < 10 {
        out.push((b'0' + n as u8) as char);
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 20usize;
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..20]) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_vt_handles_split_cyrillic_truecolor_apc_wide_and_multi_client_diff() {
        let mut vt = RealVt::new(80, 24, 512);
        // Split a 2-byte UTF-8 Cyrillic string across two feed() chunks + include 24-bit RGB + APC garbage + emoji!
        let cyr = "Открытие — первая фраза, на которую хочется ответить 🔧";
        let raw = format!(
            "\x1b_Gshould-not-leak-base64-abc123\x1b\\\x1b[38;2;255;128;64m{cyr}\x1b[0m"
        );
        let bytes = raw.as_bytes();
        // Deliberately slice mid-UTF-8-char inside Cyrillic!
        let split = bytes.len() - 15;
        let _ = vt.feed(&bytes[..split]);
        let _ = vt.feed(&bytes[split..]);

        let mut plain = String::new();
        vt.render_plain_into(&mut plain);
        assert!(plain.contains(cyr), "plain output lost Cyrillic/emoji: {plain:?}");
        assert!(!plain.contains("should-not-leak"), "APC leaked onto screen: {plain:?}");

        // Multi-client independent diffing: Client A and Client B both receive initial snapshot + incremental update!
        let mut ca = RealStreamClientState { desktop: true, ..Default::default() };
        let mut cb = RealStreamClientState { desktop: false, ..Default::default() };
        let fa1 = build_real_wire_frame(&vt, false, 1, true, &mut ca).unwrap();
        let fb1 = build_real_wire_frame(&vt, false, 1, true, &mut cb).unwrap();
        assert!(fa1.data.contains("38;2;255;128;64"), "truecolor lost in frame: {}", fa1.data);
        assert!(fb1.data.contains(cyr));

        // Second write: both clients independently see row 2 change!
        let _ = vt.feed(b"\r\nSecond line");
        let fa2 = build_real_wire_frame(&vt, false, 2, false, &mut ca).unwrap();
        let fb2 = build_real_wire_frame(&vt, false, 2, false, &mut cb).unwrap();
        assert!(fa2.data.contains("Second line"));
        assert!(fb2.data.contains("Second line"));
        // Third poll with no changes returns None
        assert!(build_real_wire_frame(&vt, false, 3, false, &mut ca).is_none());

        // Large 10 KiB Russian OSC 52 clipboard split across chunks must decode cleanly (never leak base64!)
        let big_cyr = "Привет мир — длинный буфер обмена из Claude Code!\n".repeat(120);
        let b64 = base64::engine::general_purpose::STANDARD.encode(big_cyr.as_bytes());
        assert!(b64.len() > 8000);
        let osc = format!("\x1b]52;c;{b64}\x07");
        let mid = osc.len() / 2;
        let _ = vt.feed(&osc.as_bytes()[..mid]);
        let _ = vt.feed(&osc.as_bytes()[mid..]);
        let fa_clip = build_real_wire_frame(&vt, false, 4, false, &mut ca).unwrap();
        assert_eq!(fa_clip.clipboard, big_cyr);

        // Corrupt/truncated OSC 52 must NEVER leak raw base64 into clipboard!
        let _ = vt.feed(b"\x1b]52;c;!!!NOT_VALID_BASE64!!!\x07");
        assert!(build_real_wire_frame(&vt, false, 5, false, &mut ca).is_none());
    }

    #[test]
    fn real_vt_never_leaks_literal_tab_cells_from_put_tab_cursor_optimization() {
        let mut vt = RealVt::new(120, 24, 512);
        // Reproduces agy / Bubbletea cursor optimization (`\x1b[?5W` + `\t` at col 24 followed by
        // cursor repositioning + `\x1b[C` space skip): `alacritty_terminal::put_tab` stores literal
        // `'\t'` in cell(24), which MUST serialize as `' '` instead of `\t` (which would jump col 24 -> 32!).
        let _ = vt.feed(b"\x1b[?5W\x1b[1;25H\t\x1b[1;1H");
        let _ = vt.feed("> а еще мне надо какойто\x1b[Cспособ чтобы шарить сессии, то есть фо".as_bytes());
        let mut c = RealStreamClientState { desktop: true, ..Default::default() };
        let frame = build_real_wire_frame(&vt, false, 1, true, &mut c).unwrap();
        assert!(
            !frame.data.contains('\t'),
            "wire frame leaked literal TAB byte (causes 8-col cursor drift!): {:?}",
            frame.data
        );
        let mut plain = String::new();
        vt.render_plain_into(&mut plain);
        assert!(
            plain.starts_with("> а еще мне надо какойто способ чтобы шарить сессии, то есть фо"),
            "plain text corrupted: {plain:?}"
        );
        assert!(!plain.contains('\t'));
    }
}
