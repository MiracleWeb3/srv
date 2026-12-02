//! Zero-bloat POSIX TTY controller (raw/cbreak, SIGWINCH, Russian+Latin key decoder, diff ANSI flush, OS/OSC-9 push).

use crate::engine::canvas::EncodedCell;
use std::ffi::CString;
use std::os::unix::io::RawFd;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static RESIZED: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_winch(_sig: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}

extern "C" fn handle_int(_sig: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

pub fn is_interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

pub fn set_interrupted() {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

pub fn take_resized() -> bool {
    RESIZED.swap(false, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Space,
    Enter,
    Tab,
    Esc,
    PgUp,
    PgDn,
    Action,  // z/e/f
    Alt,     // x/c
    Restart, // r
    Theme,   // t
    Mute,    // m
    Games,   // g
    Help,    // ? / F1
    Finish,  // F2 / Ctrl+G
    Quit,    // q
    Digit(u8),
}

pub struct Tty {
    fd: RawFd,
    orig: libc::termios,
    in_alt: bool,
    buf: Vec<u8>,
    prev_cells: Vec<EncodedCell>,
    prev_w: usize,
    prev_h: usize,
    out_buf: Vec<u8>,
    pub cols: usize,
    pub rows: usize,
}

#[inline]
fn push_u8_ascii(buf: &mut Vec<u8>, v: u8) {
    if v >= 100 {
        buf.push(b'0' + (v / 100));
        buf.push(b'0' + ((v / 10) % 10));
        buf.push(b'0' + (v % 10));
    } else if v >= 10 {
        buf.push(b'0' + (v / 10));
        buf.push(b'0' + (v % 10));
    } else {
        buf.push(b'0' + v);
    }
}

#[inline]
fn push_usize_ascii(buf: &mut Vec<u8>, mut v: usize) {
    let mut tmp = [0u8; 10];
    let mut len = 0usize;
    loop {
        tmp[len] = b'0' + (v % 10) as u8;
        len += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        buf.push(tmp[len]);
    }
}

#[inline]
fn push_char_utf8(buf: &mut Vec<u8>, ch: char) {
    let mut enc = [0u8; 4];
    buf.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
}

impl Tty {
    pub fn open() -> Option<Self> {
        let path = CString::new("/dev/tty").ok()?;
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK) };
        if fd < 0 {
            return None;
        }
        if unsafe { libc::isatty(fd) } == 0 {
            unsafe { libc::close(fd) };
            return None;
        }

        let mut orig: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut orig) } != 0 {
            unsafe { libc::close(fd) };
            return None;
        }

        let mut raw = orig;
        raw.c_iflag &= !(libc::IXON | libc::IXOFF);
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        unsafe {
            libc::tcsetattr(fd, libc::TCSAFLUSH, &raw);
            libc::signal(libc::SIGWINCH, handle_winch as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, handle_int as *const () as libc::sighandler_t);
            libc::signal(libc::SIGTERM, handle_int as *const () as libc::sighandler_t);
        }

        let (cols, rows) = query_size(fd).unwrap_or((120, 36));
        let mut tty = Self {
            fd,
            orig,
            in_alt: false,
            buf: Vec::with_capacity(512),
            prev_cells: Vec::new(),
            prev_w: 0,
            prev_h: 0,
            out_buf: Vec::with_capacity(65536),
            cols: cols.max(52),
            rows: rows.max(16),
        };
        tty.enter_alt();
        Some(tty)
    }

    pub fn enter_alt(&mut self) {
        if !self.in_alt {
            self.in_alt = true;
            self.prev_cells.clear();
            self.prev_w = 0;
            self.prev_h = 0;
            self.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
        }
    }

    pub fn leave_alt(&mut self) {
        if self.in_alt {
            self.in_alt = false;
            self.prev_cells.clear();
            self.prev_w = 0;
            self.prev_h = 0;
            self.write_all(b"\x1b[0m\x1b[?1049l\x1b[?25h");
        }
    }

    #[allow(dead_code)]
    pub fn invalidate(&mut self) {
        self.prev_cells.clear();
        self.prev_w = 0;
        self.prev_h = 0;
    }

    pub fn refresh_size(&mut self) -> bool {
        if !take_resized() {
            return false;
        }
        if let Some((nc, nr)) = query_size(self.fd) {
            let nc = nc.max(52);
            let nr = nr.max(16);
            if nc != self.cols || nr != self.rows {
                self.cols = nc;
                self.rows = nr;
                self.prev_cells.clear();
                self.prev_w = 0;
                self.prev_h = 0;
                self.write_all(b"\x1b[2J\x1b[H");
                return true;
            }
        }
        false
    }

    /// Synchronized cell-level differential flush (zero heap copies, transmits ONLY changed spans!).
    pub fn flush_canvas(&mut self, w: usize, h: usize, cells: &[EncodedCell]) {
        if cells.len() < w * h {
            return;
        }
        let full_redraw = self.prev_w != w || self.prev_h != h || self.prev_cells.len() != w * h;
        self.out_buf.clear();
        self.out_buf.extend_from_slice(b"\x1b[?2026h");

        let mut any_diff = false;
        let mut cur_fg: u32 = u32::MAX;
        let mut cur_bg: u32 = u32::MAX;
        let mut cur_bold = false;
        let mut cur_r: usize = usize::MAX;
        let mut cur_c: usize = usize::MAX;

        for r in 0..h {
            let row_off = r * w;
            let mut c = 0usize;
            while c < w {
                if !full_redraw && self.prev_cells[row_off + c] == cells[row_off + c] {
                    c += 1;
                    continue;
                }
                any_diff = true;
                // Emit cursor position unless cursor is already at (r, c), or bridge tiny <=3-cell gaps.
                if cur_r != r || cur_c != c {
                    self.out_buf.extend_from_slice(b"\x1b[");
                    push_usize_ascii(&mut self.out_buf, r + 1);
                    self.out_buf.push(b';');
                    push_usize_ascii(&mut self.out_buf, c + 1);
                    self.out_buf.push(b'H');
                    cur_r = r;
                    cur_c = c;
                }

                // Emit contiguous run of dirty cells (bridging tiny <=3 unchanged cells to save CUP bytes).
                while c < w {
                    if !full_redraw && self.prev_cells[row_off + c] == cells[row_off + c] {
                        let mut gap = 1usize;
                        while gap <= 3 && c + gap < w && self.prev_cells[row_off + c + gap] == cells[row_off + c + gap] {
                            gap += 1;
                        }
                        if gap > 3 || c + gap >= w {
                            break;
                        }
                    }
                    let cell = cells[row_off + c];
                    if cur_bold && !cell.bold {
                        self.out_buf.extend_from_slice(b"\x1b[22m");
                        cur_bold = false;
                    }
                    let need_bold_on = !cur_bold && cell.bold;
                    let need_fg = cell.ch != ' ' && (cell.fg != cur_fg || need_bold_on);
                    let need_bg = cell.bg != cur_bg;
                    if need_bold_on || need_fg || need_bg {
                        self.out_buf.extend_from_slice(b"\x1b[");
                        let mut first = true;
                        if need_bold_on {
                            self.out_buf.push(b'1');
                            cur_bold = true;
                            first = false;
                        }
                        if need_fg {
                            if !first {
                                self.out_buf.push(b';');
                            }
                            self.out_buf.extend_from_slice(b"38;2;");
                            push_u8_ascii(&mut self.out_buf, ((cell.fg >> 16) & 0xFF) as u8);
                            self.out_buf.push(b';');
                            push_u8_ascii(&mut self.out_buf, ((cell.fg >> 8) & 0xFF) as u8);
                            self.out_buf.push(b';');
                            push_u8_ascii(&mut self.out_buf, (cell.fg & 0xFF) as u8);
                            cur_fg = cell.fg;
                            first = false;
                        }
                        if need_bg {
                            if !first {
                                self.out_buf.push(b';');
                            }
                            self.out_buf.extend_from_slice(b"48;2;");
                            push_u8_ascii(&mut self.out_buf, ((cell.bg >> 16) & 0xFF) as u8);
                            self.out_buf.push(b';');
                            push_u8_ascii(&mut self.out_buf, ((cell.bg >> 8) & 0xFF) as u8);
                            self.out_buf.push(b';');
                            push_u8_ascii(&mut self.out_buf, (cell.bg & 0xFF) as u8);
                            cur_bg = cell.bg;
                        }
                        self.out_buf.push(b'm');
                    }
                    push_char_utf8(&mut self.out_buf, cell.ch);
                    c += 1;
                    cur_c += 1;
                }
            }
        }

        if !any_diff {
            return;
        }
        self.out_buf.extend_from_slice(b"\x1b[0m\x1b[?2026l");
        write_all_fd(self.fd, &self.out_buf);

        if full_redraw {
            self.prev_cells.clear();
            self.prev_cells.extend_from_slice(&cells[..w * h]);
            self.prev_w = w;
            self.prev_h = h;
        } else {
            self.prev_cells.copy_from_slice(&cells[..w * h]);
        }
    }

    pub fn print_normal_lines(&mut self, lines: &[String]) {
        self.leave_alt();
        let mut out = String::new();
        for l in lines {
            out.push_str(l);
            out.push_str("\x1b[0m\n");
        }
        self.write_all(out.as_bytes());
    }

    /// Sends a lightweight, auto-expiring (3s transient) OS desktop notification without sticky OSC 9 popups.
    pub fn notify_desktop(&mut self, title: &str, body: &str) {
        // NOTE: Do NOT emit OSC 9 (`\x1b]9;...`) because terminals like Warp turn it into a giant sticky overlay!
        // The installer already renders its own crisp in-terminal floating toast + audio chime.
        #[cfg(target_os = "macos")]
        {
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                body.replace('"', "'"),
                title.replace('"', "'")
            );
            let _ = Command::new("osascript")
                .args(["-e", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = Command::new("notify-send")
                .args([
                    "-a", "SRV Installer",
                    "-u", "low",
                    "-t", "3000",
                    "-h", "int:transient:1",
                    title,
                    body,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }

    pub fn write_all(&self, data: &[u8]) {
        write_all_fd(self.fd, data);
    }

    pub fn poll_keys(&mut self, wait: Duration) -> Vec<Key> {
        if self.buf.is_empty() && !wait.is_zero() {
            let ms = wait.as_millis().min(200) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
            if rc <= 0 {
                return Vec::new();
            }
        }
        self.read_nonblock();
        let raw_keys = self.parse_keys();
        // Coalesce consecutive duplicate OS key-repeat bursts arriving in the same frame batch
        // while preserving distinct key chords (e.g. Left + Space) in exact order!
        let mut out = Vec::with_capacity(raw_keys.len());
        for k in raw_keys {
            if out.last().copied() != Some(k) {
                out.push(k);
            }
        }
        out
    }

    fn read_nonblock(&mut self) {
        let mut tmp = [0u8; 512];
        loop {
            let n = unsafe { libc::read(self.fd, tmp.as_mut_ptr() as *mut libc::c_void, tmp.len()) };
            if n > 0 {
                self.buf.extend_from_slice(&tmp[..n as usize]);
                if (n as usize) < tmp.len() {
                    break;
                }
            } else {
                break;
            }
        }
    }

    fn parse_keys(&mut self) -> Vec<Key> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < self.buf.len() {
            let b = self.buf[i];
            if b == 0x03 {
                set_interrupted();
                i += 1;
            } else if b == 0x07 {
                out.push(Key::Finish);
                i += 1;
            } else if b == 0x1b {
                if i + 1 == self.buf.len() {
                    // 10ms peek so split CSI/SS3 sequences never fire bare Esc
                    let mut pfd = libc::pollfd {
                        fd: self.fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    if unsafe { libc::poll(&mut pfd, 1, 10) } > 0 {
                        self.read_nonblock();
                        if i + 1 < self.buf.len() {
                            continue;
                        }
                    }
                    out.push(Key::Esc);
                    i += 1;
                } else if self.buf[i + 1] == b'[' {
                    let mut end = i + 2;
                    while end < self.buf.len() && !(0x40..=0x7E).contains(&self.buf[end]) {
                        end += 1;
                    }
                    if end >= self.buf.len() {
                        // Brief 2ms peek for split CSI sequence over SSH/PTY
                        let mut pfd = libc::pollfd {
                            fd: self.fd,
                            events: libc::POLLIN,
                            revents: 0,
                        };
                        if unsafe { libc::poll(&mut pfd, 1, 2) } > 0 {
                            self.read_nonblock();
                            while end < self.buf.len() && !(0x40..=0x7E).contains(&self.buf[end]) {
                                end += 1;
                            }
                        }
                    }
                    if end >= self.buf.len() {
                        if self.buf.len() - i < 16 {
                            break;
                        }
                        i += 1;
                        continue;
                    }
                    let seq = &self.buf[i..=end];
                    i = end + 1;
                    if let Some(k) = decode_csi(seq) {
                        out.push(k);
                    }
                } else if self.buf[i + 1] == b'O' {
                    if i + 2 >= self.buf.len() {
                        break;
                    }
                    let seq = &self.buf[i..i + 3];
                    i += 3;
                    match seq {
                        b"\x1bOA" => out.push(Key::Up),
                        b"\x1bOB" => out.push(Key::Down),
                        b"\x1bOC" => out.push(Key::Right),
                        b"\x1bOD" => out.push(Key::Left),
                        b"\x1bOP" => out.push(Key::Help),
                        b"\x1bOQ" => out.push(Key::Finish),
                        _ => {}
                    }
                } else {
                    out.push(Key::Esc);
                    i += 1;
                }
            } else if b < 0x80 {
                i += 1;
                match b {
                    b'\r' | b'\n' => out.push(Key::Enter),
                    b'\t' => out.push(Key::Tab),
                    b' ' => out.push(Key::Space),
                    b'w' | b'W' | b'k' | b'K' => out.push(Key::Up),
                    b's' | b'S' | b'j' | b'J' => out.push(Key::Down),
                    b'a' | b'A' | b'h' | b'H' => out.push(Key::Left),
                    b'd' | b'D' | b'l' | b'L' => out.push(Key::Right),
                    b'z' | b'Z' | b'e' | b'E' | b'f' | b'F' => out.push(Key::Action),
                    b'x' | b'X' | b'c' | b'C' => out.push(Key::Alt),
                    b'r' | b'R' => out.push(Key::Restart),
                    b't' | b'T' => out.push(Key::Theme),
                    b'm' | b'M' => out.push(Key::Mute),
                    b'g' | b'G' => out.push(Key::Games),
                    b'?' | b'/' => out.push(Key::Help),
                    b'q' | b'Q' => out.push(Key::Quit),
                    b'0'..=b'9' => out.push(Key::Digit(b - b'0')),
                    _ => {}
                }
            } else {
                // Decode UTF-8 so Russian keyboard layout works seamlessly!
                let slice = &self.buf[i..];
                if let Ok(s) = std::str::from_utf8(slice) {
                    if let Some(ch) = s.chars().next() {
                        i += ch.len_utf8();
                        match ch {
                            'ц' | 'Ц' | 'л' | 'Л' => out.push(Key::Up),
                            'ы' | 'Ы' | 'о' | 'О' => out.push(Key::Down),
                            'ф' | 'Ф' | 'р' | 'Р' => out.push(Key::Left),
                            'в' | 'В' | 'д' | 'Д' => out.push(Key::Right),
                            'я' | 'Я' | 'у' | 'У' | 'а' | 'А' => out.push(Key::Action),
                            'ч' | 'Ч' | 'с' | 'С' => out.push(Key::Alt),
                            'к' | 'К' => out.push(Key::Restart),
                            'е' | 'Е' => out.push(Key::Theme),
                            'ь' | 'Ь' => out.push(Key::Mute),
                            'п' | 'П' => out.push(Key::Games),
                            'й' | 'Й' => out.push(Key::Quit),
                            _ => {}
                        }
                        continue;
                    }
                }
                // Wait if incomplete multi-byte UTF-8 at tail
                if self.buf.len() - i < 4 {
                    break;
                }
                i += 1;
            }
        }
        if i > 0 {
            self.buf.drain(0..i);
        }
        out
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        self.leave_alt();
        unsafe {
            libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.orig);
            libc::close(self.fd);
        }
    }
}

fn query_size(fd: RawFd) -> Option<(usize, usize)> {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
        Some((ws.ws_col as usize, ws.ws_row as usize))
    } else {
        None
    }
}

fn write_all_fd(fd: RawFd, data: &[u8]) {
    let mut sent = 0usize;
    while sent < data.len() {
        let n = unsafe {
            libc::write(
                fd,
                data[sent..].as_ptr() as *const libc::c_void,
                data.len() - sent,
            )
        };
        if n > 0 {
            sent += n as usize;
        } else if n < 0 {
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EAGAIN || err == libc::EWOULDBLOCK || err == libc::EINTR {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                unsafe { libc::poll(&mut pfd, 1, 30) };
            } else {
                break;
            }
        } else {
            break;
        }
    }
}

/// Decodes standard ANSI CSI, modified arrows (`\x1b[1;2A`), F1/F2, Shift+Tab, and Kitty `CSI u`.
fn decode_csi(seq: &[u8]) -> Option<Key> {
    if seq.len() < 3 || seq[0] != 0x1b || seq[1] != b'[' {
        return None;
    }
    let last = *seq.last()?;
    let params = &seq[2..seq.len() - 1];
    match last {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'Z' => Some(Key::Tab),
        b'P' => Some(Key::Help),
        b'Q' => Some(Key::Finish),
        b'~' => match params {
            b"5" => Some(Key::PgUp),
            b"6" => Some(Key::PgDn),
            b"11" => Some(Key::Help),
            b"12" => Some(Key::Finish),
            _ => None,
        },
        b'u' => {
            // Kitty Keyboard Protocol: CSI <codepoint>[;modifiers[:event_type]] u
            let s = std::str::from_utf8(params).ok()?;
            // Ignore key-release events (event_type == 3 in `mod:3`)
            if s.contains(":3") {
                return None;
            }
            let cp: u32 = s.split([';', ':']).next()?.parse().ok()?;
            match cp {
                13 => Some(Key::Enter),
                9 => Some(Key::Tab),
                27 => Some(Key::Esc),
                32 => Some(Key::Space),
                b if b < 128 => match b as u8 {
                    b'w' | b'W' | b'k' | b'K' => Some(Key::Up),
                    b's' | b'S' | b'j' | b'J' => Some(Key::Down),
                    b'a' | b'A' | b'h' | b'H' => Some(Key::Left),
                    b'd' | b'D' | b'l' | b'L' => Some(Key::Right),
                    b'z' | b'Z' | b'e' | b'E' | b'f' | b'F' => Some(Key::Action),
                    b'x' | b'X' | b'c' | b'C' => Some(Key::Alt),
                    b'r' | b'R' => Some(Key::Restart),
                    b't' | b'T' => Some(Key::Theme),
                    b'm' | b'M' => Some(Key::Mute),
                    b'g' | b'G' => Some(Key::Games),
                    b'?' | b'/' => Some(Key::Help),
                    b'q' | b'Q' => Some(Key::Quit),
                    d @ b'0'..=b'9' => Some(Key::Digit(d - b'0')),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_standard_modified_and_kitty_csi_sequences() {
        assert_eq!(decode_csi(b"\x1b[A"), Some(Key::Up));
        assert_eq!(decode_csi(b"\x1b[1;2C"), Some(Key::Right));
        assert_eq!(decode_csi(b"\x1b[1;5D"), Some(Key::Left));
        assert_eq!(decode_csi(b"\x1b[Z"), Some(Key::Tab));
        assert_eq!(decode_csi(b"\x1b[1;1Q"), Some(Key::Finish));
        assert_eq!(decode_csi(b"\x1b[32u"), Some(Key::Space));
        assert_eq!(decode_csi(b"\x1b[119;1u"), Some(Key::Up));
        assert_eq!(decode_csi(b"\x1b[32;1:3u"), None); // ignore key release
    }
}
