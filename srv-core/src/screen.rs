//! 100% Wire-Compatible Terminal Stream Frame Encoder for `srv-desktop` & Web `xterm.js`.
//!
//! Direct Rust port of Go `internal/web/session.go` (`screenFrame` + `frame` JSON schema):
//! - Emits the exact `{seq, snapshot, history, data, clipboard, cols, rows, exited}` JSON frame
//!   consumed by `desktop/src/client.rs` and `internal/web/assets/app.js`.
//! - Uses `VtScreen::take_dirty_diff` (`[u64; 4]` bitmask + `[dirty_min, dirty_max)` + `memcmp`)
//!   instead of Go's full-screen `strings.Split(vt.Render(), "\n")` so incremental updates touch
//!   ONLY mutated rows inside `\x1b[?2026h ... \x1b[?2026l` synchronized updates.

use crate::ansi::clean;
use crate::vt_ring::{
    DirtyRowSpan, VtScreen, MOUSE_1000, MOUSE_1002, MOUSE_1003, MOUSE_1006,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireFrame {
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub seq: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snapshot: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<String>,
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clipboard: String,
    pub cols: usize,
    pub rows: usize,
    pub exited: bool,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// Per-WebSocket-subscriber state tracking previous dimensions, scrollback cursor, and clipboard seq.
#[derive(Debug, Default)]
pub struct StreamClientState {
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
    pub scratch_data: String,
    pub scratch_diffs: Vec<DirtyRowSpan>,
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

/// Builds a 100% `srv-desktop`/Web-compatible `WireFrame` directly from `VtScreen`.
pub fn build_wire_frame(
    vt: &mut VtScreen,
    exited: bool,
    seq: u64,
    client: &mut StreamClientState,
) -> WireFrame {
    let cols = vt.cols();
    let rows = vt.rows();
    let alt = vt.alt_screen;
    let total_sb = vt.scrollback.total_lines();

    let first = !client.initialized
        || alt != client.alt
        || cols != client.cols
        || rows != client.rows
        || total_sb.saturating_sub(client.sent_scrollback) > vt.scrollback.len() as u64;

    client.initialized = true;
    client.alt = alt;
    client.cols = cols;
    client.rows = rows;

    let mut clipboard = String::new();
    if !client.no_clipboard {
        if !client.clip_init {
            client.clip_init = true;
            client.clip_seq = vt.clip_seq;
        } else if vt.clip_seq != client.clip_seq {
            client.clip_seq = vt.clip_seq;
            clipboard = String::from_utf8_lossy(&vt.clipboard_text).into_owned();
        }
    }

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
        client.sent_scrollback = total_sb.saturating_sub(vt.scrollback.len() as u64);
    }

    // Emit DECSET/DECRST only on first snapshot or when terminal mode bits actually changed!
    let modes_bits: u16 = (vt.mouse_modes as u16)
        | ((vt.bracketed_paste as u16) << 4)
        | ((vt.cursor_hidden as u16) << 5)
        | ((vt.keyboard_mode as u16) << 8);
    let modes_changed = first || modes_bits != client.last_modes_bits;
    if modes_changed {
        client.last_modes_bits = modes_bits;
        let modes: [(u16, bool); 5] = [
            (1000, (vt.mouse_modes & MOUSE_1000) != 0),
            (1002, (vt.mouse_modes & MOUSE_1002) != 0),
            (1003, (vt.mouse_modes & MOUSE_1003) != 0),
            (1006, (vt.mouse_modes & MOUSE_1006) != 0),
            (2004, vt.bracketed_paste),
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

    let new_sb_count = total_sb.saturating_sub(client.sent_scrollback) as usize;
    let repaint = first || new_sb_count > 0;
    if new_sb_count > 0 {
        let avail = new_sb_count.min(vt.scrollback.len());
        if alt {
            for off in (0..avail).rev() {
                if let Some(raw) = vt.scrollback.get_from_tail(off) {
                    let s = String::from_utf8_lossy(raw);
                    history.push(clean(&s).into_owned());
                }
            }
        } else {
            let max_init_lines = if client.desktop { 1200 } else { 400 };
            let max_init_bytes = if client.desktop { 192 * 1024 } else { 64 * 1024 };
            let cap = if first { avail.min(max_init_lines) } else { avail };
            let mut take = 0usize;
            let mut used = 0usize;
            for off in 0..cap {
                if let Some(raw) = vt.scrollback.get_from_tail(off) {
                    let lb = raw.len() + 8;
                    if first && take > 0 && used + lb > max_init_bytes {
                        break;
                    }
                    used += lb;
                    take += 1;
                }
            }
            b.push_str("\x1b[H");
            for off in (0..take).rev() {
                if let Some(raw) = vt.scrollback.get_from_tail(off) {
                    b.push_str("\x1b[2K");
                    b.push_str(&String::from_utf8_lossy(raw));
                    b.push_str("\x1b[0m\r\n");
                }
            }
            for _ in 0..rows.saturating_sub(1) {
                b.push_str("\x1b[2K\r\n");
            }
        }
        client.sent_scrollback = total_sb;
    }

    // Drain dirty diff; if full repaint, emit all rows, otherwise ONLY mutated rows!
    vt.take_dirty_diff(&mut client.scratch_diffs);
    if repaint {
        for r in 0..rows {
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push_str(";1H\x1b[2K");
            vt.render_sgr_row_into(r, b);
        }
    } else {
        for span in &client.scratch_diffs {
            let r = span.row as usize;
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push_str(";1H\x1b[2K");
            vt.render_sgr_row_into(r, b);
        }
    }

    let (cx, cy) = vt.cursor();
    b.push_str("\x1b[");
    push_u64(b, (cy + 1) as u64);
    b.push(';');
    push_u64(b, (cx + 1) as u64);
    b.push('H');
    if !vt.cursor_hidden {
        b.push_str("\x1b[?25h");
    }
    if modes_changed {
        if vt.bracketed_paste {
            b.push_str("\x1b[?2004h");
        } else {
            b.push_str("\x1b[?2004l");
        }
        b.push_str("\x1b[=");
        push_u64(b, vt.keyboard_mode as u64);
        b.push('u');
    }
    b.push_str("\x1b[?2026l");

    WireFrame {
        seq,
        snapshot,
        history,
        data: b.clone(),
        clipboard,
        cols,
        rows,
        exited,
    }
}

/// Zero-allocation variant writing the exact `srv-desktop`/Web `WireFrame` payload into
/// `client.scratch_data` and returning a borrowed `&str` (eliminating per-frame String heap copies).
pub fn build_wire_frame_borrowed<'a>(
    vt: &mut VtScreen,
    client: &'a mut StreamClientState,
) -> &'a str {
    let cols = vt.cols();
    let rows = vt.rows();
    let alt = vt.alt_screen;
    let first = !client.initialized || alt != client.alt || cols != client.cols || rows != client.rows;
    client.initialized = true;
    client.alt = alt;
    client.cols = cols;
    client.rows = rows;

    let b = &mut client.scratch_data;
    b.clear();
    if first {
        b.push_str("\x1bc");
        if alt {
            b.push_str("\x1b[?1049h");
        }
    }
    b.push_str("\x1b[?2026h\x1b[?25l\x1b[?7l");
    vt.take_dirty_diff(&mut client.scratch_diffs);
    if first {
        for r in 0..rows {
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push_str(";1H\x1b[2K");
            vt.render_sgr_row_into(r, b);
        }
    } else {
        for span in &client.scratch_diffs {
            let r = span.row as usize;
            let lo = span.left as usize;
            let hi = span.right as usize;
            b.push_str("\x1b[");
            push_u64(b, (r + 1) as u64);
            b.push(';');
            push_u64(b, (lo + 1) as u64);
            b.push('H');
            vt.render_sgr_span_into(r, lo, hi, b);
        }
    }
    let (cx, cy) = vt.cursor();
    b.push_str("\x1b[");
    push_u64(b, (cy + 1) as u64);
    b.push(';');
    push_u64(b, (cx + 1) as u64);
    b.push('H');
    if !vt.cursor_hidden {
        b.push_str("\x1b[?25h");
    }
    b.push_str("\x1b[?2026l");
    b.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_frame_emits_snapshot_then_minimal_dirty_row_update_and_osc52() {
        let mut vt = VtScreen::new(80, 24, 256);
        let mut st = StreamClientState {
            desktop: true,
            ..Default::default()
        };
        vt.feed(b"\x1b[32mready\x1b[0m\r\nline 2\x1b[?1006h\x1b[?2004h");
        let f1 = build_wire_frame(&mut vt, false, 1, &mut st);
        assert!(f1.snapshot);
        assert_eq!(f1.seq, 1);
        assert!(f1.data.contains("\x1b[?1006h"));
        assert!(f1.data.contains("\x1b[?2004h"));
        assert!(f1.data.contains("ready"));

        // Incremental 1-row update + OSC 52 clipboard ("hello" = aGVsbG8=)
        vt.feed(b"\x1b[2;1Hupdated-row\x1b]52;c;aGVsbG8=\x07");
        let f2 = build_wire_frame(&mut vt, false, 2, &mut st);
        assert!(!f2.snapshot);
        assert_eq!(f2.clipboard, "hello");
        assert!(f2.data.contains("\x1b[2;1H\x1b[2Kupdated-row"));
        assert!(!f2.data.contains("\x1b[1;1H")); // row 0 untouched!
    }
}
