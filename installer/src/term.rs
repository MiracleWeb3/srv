//! Zero-bloat cross-platform TTY controller (POSIX `/dev/tty` + native Win32 Console VT100).
//! Features: raw mode, SIGWINCH / Win32 resize, Russian+Latin+Kitty CSI u key decoder,
//! repeat-burst coalescing, and zero-alloc cell-level differential ANSI flush.

use srv_arcade::EncodedCell;
pub use srv_arcade::Key;

/// Keyboard event carrying press, repeat, and release (via Kitty CSI u / Win32 Console)
/// so interactive games can track simultaneous multi-key diagonal movement cleanly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub released: bool,
    pub repeat: bool,
    /// True when event originated from CSI u / modified CSI / Win32 (hardware release capable).
    pub from_csi: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CsiDecoded {
    Event(KeyEvent),
    Interrupt,
}
#[cfg(unix)]
use std::ffi::CString;
#[cfg(unix)]
use std::os::unix::io::RawFd;
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static RESIZED: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_winch(_sig: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}

#[cfg(unix)]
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
fn push_u8_ascii(buf: &mut Vec<u8>, v: u8) {
    let e = DEC_U8_LUT[v as usize];
    buf.extend_from_slice(&e[1..1 + e[0] as usize]);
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

/// Maps any Latin or Russian UTF-8 character to a unified Arcade `Key`.
#[inline]
pub(crate) fn decode_char_key(ch: char) -> Option<Key> {
    match ch {
        '\r' | '\n' => Some(Key::Enter),
        '\t' => Some(Key::Tab),
        ' ' => Some(Key::Space),
        'w' | 'W' | 'k' | 'K' | 'ц' | 'Ц' | 'л' | 'Л' => Some(Key::Up),
        's' | 'S' | 'j' | 'J' | 'ы' | 'Ы' | 'о' | 'О' => Some(Key::Down),
        'a' | 'A' | 'h' | 'H' | 'ф' | 'Ф' | 'р' | 'Р' => Some(Key::Left),
        'd' | 'D' | 'в' | 'В' => Some(Key::Right),
        'z' | 'Z' | 'e' | 'E' | 'f' | 'F' | 'я' | 'Я' | 'у' | 'У' | 'а' | 'А' => Some(Key::Action),
        'x' | 'X' | 'c' | 'C' | 'ч' | 'Ч' | 'с' | 'С' => Some(Key::Alt),
        'r' | 'R' | 'к' | 'К' => Some(Key::Restart),
        't' | 'T' | 'е' | 'Е' => Some(Key::Theme),
        'm' | 'M' | 'ь' | 'Ь' => Some(Key::Mute),
        'g' | 'G' | 'п' | 'П' => Some(Key::Games),
        'l' | 'L' | 'д' | 'Д' => Some(Key::Lang),
        '+' | '=' => Some(Key::ZoomIn),
        '-' | '_' => Some(Key::ZoomOut),
        '?' | '/' => Some(Key::Help),
        'q' | 'Q' | 'й' | 'Й' => Some(Key::Quit),
        '0'..='9' => Some(Key::Digit((ch as u8) - b'0')),
        _ => None,
    }
}

/// Shared zero-allocation cell-level differential ANSI encoder (reused by POSIX & Win32).
fn encode_cell_diff(
    out_buf: &mut Vec<u8>,
    prev_cells: &mut Vec<EncodedCell>,
    prev_w: &mut usize,
    prev_h: &mut usize,
    w: usize,
    h: usize,
    cells: &[EncodedCell],
) -> bool {
    encode_cell_diff_masked(out_buf, prev_cells, prev_w, prev_h, w, h, cells, None)
}

#[allow(clippy::too_many_arguments)]
fn encode_cell_diff_masked(
    out_buf: &mut Vec<u8>,
    prev_cells: &mut Vec<EncodedCell>,
    prev_w: &mut usize,
    prev_h: &mut usize,
    w: usize,
    h: usize,
    cells: &[EncodedCell],
    dirty_rows: Option<u128>,
) -> bool {
    encode_cell_diff_region(out_buf, prev_cells, prev_w, prev_h, w, h, cells, dirty_rows, 0..h, 0..w)
}

#[allow(dead_code, clippy::too_many_arguments)]
fn encode_cell_diff_rect(
    out_buf: &mut Vec<u8>,
    prev_cells: &mut Vec<EncodedCell>,
    prev_w: &mut usize,
    prev_h: &mut usize,
    w: usize,
    h: usize,
    cells: &[EncodedCell],
    rows_range: std::ops::Range<usize>,
    cols_range: std::ops::Range<usize>,
) -> bool {
    encode_cell_diff_region(
        out_buf,
        prev_cells,
        prev_w,
        prev_h,
        w,
        h,
        cells,
        None,
        rows_range,
        cols_range,
    )
}

#[allow(clippy::too_many_arguments)]
fn encode_cell_diff_region(
    out_buf: &mut Vec<u8>,
    prev_cells: &mut Vec<EncodedCell>,
    prev_w: &mut usize,
    prev_h: &mut usize,
    w: usize,
    h: usize,
    cells: &[EncodedCell],
    dirty_rows: Option<u128>,
    rows_range: std::ops::Range<usize>,
    cols_range: std::ops::Range<usize>,
) -> bool {
    if cells.len() < w * h {
        return false;
    }
    let full_redraw = *prev_w != w || *prev_h != h || prev_cells.len() != w * h;
    if !full_redraw && dirty_rows == Some(0) {
        return false;
    }
    let (r_start, r_end) = if full_redraw {
        (0, h)
    } else {
        (rows_range.start.min(h), rows_range.end.min(h))
    };
    let (c_min, c_max) = if full_redraw {
        (0, w)
    } else {
        (cols_range.start.min(w), cols_range.end.min(w))
    };
    if r_start >= r_end || c_min >= c_max {
        return false;
    }
    out_buf.clear();
    out_buf.extend_from_slice(b"\x1b[?2026h");

    let mut any_diff = false;
    let mut cur_fg: u32 = u32::MAX;
    let mut cur_bg: u32 = u32::MAX;
    let mut cur_bold = false;
    let mut cur_r: usize = usize::MAX;
    let mut cur_c: usize = usize::MAX;

    for r in r_start..r_end {
        if !full_redraw {
            if let Some(mask) = dirty_rows {
                if r < 128 && (mask & (1u128 << r)) == 0 {
                    continue;
                }
            }
        }
        let row_off = r * w;
        let mut c = c_min;
        if !full_redraw {
            while c < c_max && prev_cells[row_off + c] == cells[row_off + c] {
                c += 1;
            }
            if c == c_max {
                continue;
            }
        }
        while c < c_max {
            if !full_redraw && prev_cells[row_off + c] == cells[row_off + c] {
                c += 1;
                continue;
            }
            any_diff = true;
            let span_start = c;
            if cur_r != r || cur_c != c {
                out_buf.extend_from_slice(b"\x1b[");
                push_usize_ascii(out_buf, r + 1);
                out_buf.push(b';');
                push_usize_ascii(out_buf, c + 1);
                out_buf.push(b'H');
                cur_r = r;
                cur_c = c;
            }

            while c < c_max {
                if !full_redraw && prev_cells[row_off + c] == cells[row_off + c] {
                    let mut gap = 1usize;
                    while gap <= 3
                        && c + gap < c_max
                        && prev_cells[row_off + c + gap] == cells[row_off + c + gap]
                    {
                        gap += 1;
                    }
                    if gap > 3 || c + gap >= c_max {
                        break;
                    }
                }
                let cell = cells[row_off + c];
                // Skip second-column sentinel emitted after width-2 Unicode glyphs (terminal cursor already advanced by 2).
                if cell.ch == '\0' {
                    c += 1;
                    cur_c += 1;
                    continue;
                }
                if cur_bold && !cell.bold {
                    out_buf.extend_from_slice(b"\x1b[22m");
                    cur_bold = false;
                }
                let need_bold_on = !cur_bold && cell.bold;
                let need_fg = cell.ch != ' ' && (cell.fg != cur_fg || need_bold_on);
                let need_bg = cell.bg != cur_bg;
                if need_bold_on || need_fg || need_bg {
                    out_buf.extend_from_slice(b"\x1b[");
                    let mut first = true;
                    if need_bold_on {
                        out_buf.push(b'1');
                        cur_bold = true;
                        first = false;
                    }
                    if need_fg {
                        if !first {
                            out_buf.push(b';');
                        }
                        out_buf.extend_from_slice(b"38;2;");
                        push_u8_ascii(out_buf, ((cell.fg >> 16) & 0xFF) as u8);
                        out_buf.push(b';');
                        push_u8_ascii(out_buf, ((cell.fg >> 8) & 0xFF) as u8);
                        out_buf.push(b';');
                        push_u8_ascii(out_buf, (cell.fg & 0xFF) as u8);
                        cur_fg = cell.fg;
                        first = false;
                    }
                    if need_bg {
                        if !first {
                            out_buf.push(b';');
                        }
                        out_buf.extend_from_slice(b"48;2;");
                        push_u8_ascii(out_buf, ((cell.bg >> 16) & 0xFF) as u8);
                        out_buf.push(b';');
                        push_u8_ascii(out_buf, ((cell.bg >> 8) & 0xFF) as u8);
                        out_buf.push(b';');
                        push_u8_ascii(out_buf, (cell.bg & 0xFF) as u8);
                        cur_bg = cell.bg;
                    }
                    out_buf.push(b'm');
                }
                push_char_utf8(out_buf, cell.ch);
                c += 1;
                cur_c += 1;
            }
            if !full_redraw && c > span_start {
                prev_cells[row_off + span_start..row_off + c]
                    .copy_from_slice(&cells[row_off + span_start..row_off + c]);
            }
        }
    }

    if !any_diff {
        return false;
    }
    out_buf.extend_from_slice(b"\x1b[0m\x1b[?2026l");
    if full_redraw {
        prev_cells.clear();
        prev_cells.extend_from_slice(&cells[..w * h]);
        *prev_w = w;
        *prev_h = h;
    }
    true
}

// =============================================================================
// POSIX TTY backend (Linux & macOS)
// =============================================================================
#[cfg(unix)]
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

#[cfg(unix)]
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
            // Enter alt-screen, clear, hide cursor, and opt into Kitty press/repeat/release
            // reporting for ALL keys including plain WASD (`1 | 2 | 8 = 11`; silently ignored
            // by legacy xterm/VT100 terminals).
            self.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l\x1b[>11u");
        }
    }

    pub fn leave_alt(&mut self) {
        if self.in_alt {
            self.in_alt = false;
            self.prev_cells.clear();
            self.prev_w = 0;
            self.prev_h = 0;
            self.write_all(b"\x1b[<u\x1b[0m\x1b[?1049l\x1b[?25h");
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

    pub fn flush_canvas(&mut self, w: usize, h: usize, cells: &[EncodedCell]) {
        if encode_cell_diff(
            &mut self.out_buf,
            &mut self.prev_cells,
            &mut self.prev_w,
            &mut self.prev_h,
            w,
            h,
            cells,
        ) {
            write_all_fd(self.fd, &self.out_buf);
        }
    }

    #[allow(dead_code)]
    pub fn flush_canvas_rows(
        &mut self,
        w: usize,
        h: usize,
        cells: &[EncodedCell],
        dirty_rows: u128,
    ) {
        if encode_cell_diff_masked(
            &mut self.out_buf,
            &mut self.prev_cells,
            &mut self.prev_w,
            &mut self.prev_h,
            w,
            h,
            cells,
            Some(dirty_rows),
        ) {
            write_all_fd(self.fd, &self.out_buf);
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

    pub fn notify_desktop(&mut self, title: &str, body: &str) {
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
                    "-a",
                    "SRV Installer",
                    "-u",
                    "low",
                    "-t",
                    "3000",
                    "-h",
                    "int:transient:1",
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

    pub fn poll_events(&mut self, wait: Duration) -> Vec<KeyEvent> {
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
        let raw_events = self.parse_events();
        let mut out = Vec::with_capacity(raw_events.len());
        for ev in raw_events {
            if out.last().copied() != Some(ev) {
                out.push(ev);
            }
        }
        out
    }

    pub fn poll_keys(&mut self, wait: Duration) -> Vec<Key> {
        let mut out = Vec::new();
        for ev in self.poll_events(wait) {
            if ev.released {
                continue;
            }
            if ev.repeat
                && !matches!(
                    ev.key,
                    Key::Up | Key::Down | Key::Left | Key::Right | Key::PgUp | Key::PgDn
                )
            {
                continue;
            }
            if out.last().copied() != Some(ev.key) {
                out.push(ev.key);
            }
        }
        out
    }

    fn read_nonblock(&mut self) {
        let mut tmp = [0u8; 512];
        loop {
            let n = unsafe {
                libc::read(self.fd, tmp.as_mut_ptr() as *mut libc::c_void, tmp.len())
            };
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

    fn parse_events(&mut self) -> Vec<KeyEvent> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < self.buf.len() {
            let b = self.buf[i];
            if b == 0x03 {
                set_interrupted();
                i += 1;
            } else if b == 0x07 {
                out.push(KeyEvent {
                    key: Key::Finish,
                    released: false,
                    repeat: false,
                    from_csi: false,
                });
                i += 1;
            } else if b == 0x1b {
                if i + 1 == self.buf.len() {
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
                    out.push(KeyEvent {
                        key: Key::Esc,
                        released: false,
                        repeat: false,
                        from_csi: false,
                    });
                    i += 1;
                } else if self.buf[i + 1] == b'[' {
                    let mut end = i + 2;
                    while end < self.buf.len() && !(0x40..=0x7E).contains(&self.buf[end]) {
                        end += 1;
                    }
                    if end >= self.buf.len() {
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
                    match decode_csi_raw(seq) {
                        Some(CsiDecoded::Interrupt) => set_interrupted(),
                        Some(CsiDecoded::Event(ev)) => out.push(ev),
                        None => {}
                    }
                } else if self.buf[i + 1] == b'O' {
                    if i + 2 >= self.buf.len() {
                        break;
                    }
                    let seq = &self.buf[i..i + 3];
                    i += 3;
                    let key = match seq {
                        b"\x1bOA" => Some(Key::Up),
                        b"\x1bOB" => Some(Key::Down),
                        b"\x1bOC" => Some(Key::Right),
                        b"\x1bOD" => Some(Key::Left),
                        b"\x1bOP" => Some(Key::Help),
                        b"\x1bOQ" => Some(Key::Finish),
                        _ => None,
                    };
                    if let Some(key) = key {
                        out.push(KeyEvent {
                            key,
                            released: false,
                            repeat: false,
                            from_csi: false,
                        });
                    }
                } else {
                    out.push(KeyEvent {
                        key: Key::Esc,
                        released: false,
                        repeat: false,
                        from_csi: false,
                    });
                    i += 1;
                }
            } else if b < 0x80 {
                i += 1;
                if let Some(key) = decode_char_key(b as char) {
                    out.push(KeyEvent {
                        key,
                        released: false,
                        repeat: false,
                        from_csi: false,
                    });
                }
            } else {
                let slice = &self.buf[i..];
                if let Ok(s) = std::str::from_utf8(slice) {
                    if let Some(ch) = s.chars().next() {
                        i += ch.len_utf8();
                        if let Some(key) = decode_char_key(ch) {
                            out.push(KeyEvent {
                                key,
                                released: false,
                                repeat: false,
                                from_csi: false,
                            });
                        }
                        continue;
                    }
                }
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

#[cfg(unix)]
impl Drop for Tty {
    fn drop(&mut self) {
        self.leave_alt();
        unsafe {
            libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.orig);
            libc::close(self.fd);
        }
    }
}

#[cfg(unix)]
fn query_size(fd: RawFd) -> Option<(usize, usize)> {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
        Some((ws.ws_col as usize, ws.ws_row as usize))
    } else {
        None
    }
}

#[cfg(unix)]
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

// =============================================================================
// Native Win32 Console VT100 backend (Windows 10/11 Terminal, PowerShell, cmd, ConPTY)
// =============================================================================
#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    pub type Handle = *mut c_void;
    pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    pub const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
    pub const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;

    pub const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
    pub const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    pub const DISABLE_NEWLINE_AUTO_RETURN: u32 = 0x0008;

    pub const ENABLE_WINDOW_INPUT: u32 = 0x0008;
    pub const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;

    pub const KEY_EVENT: u16 = 0x0001;
    pub const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;
    pub const RIGHT_CTRL_PRESSED: u32 = 0x0004;
    pub const LEFT_CTRL_PRESSED: u32 = 0x0008;

    pub const CP_UTF8: u32 = 65001;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SmallRect {
        pub left: i16,
        pub top: i16,
        pub right: i16,
        pub bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ConsoleScreenBufferInfo {
        pub dw_size: Coord,
        pub dw_cursor_position: Coord,
        pub w_attributes: u16,
        pub sr_window: SmallRect,
        pub dw_maximum_window_size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct KeyEventRecord {
        pub b_key_down: i32,
        pub w_repeat_count: u16,
        pub w_virtual_key_code: u16,
        pub w_virtual_scan_code: u16,
        pub unicode_char: u16,
        pub dw_control_key_state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct WindowBufferSizeRecord {
        pub dw_size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union InputEventUnion {
        pub key_event: KeyEventRecord,
        pub window_buffer_size_event: WindowBufferSizeRecord,
        pub _pad: [u32; 4],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct InputRecord {
        pub event_type: u16,
        pub _pad: u16,
        pub event: InputEventUnion,
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetStdHandle(n_std_handle: u32) -> Handle;
        pub fn GetConsoleMode(h_console_handle: Handle, lp_mode: *mut u32) -> i32;
        pub fn SetConsoleMode(h_console_handle: Handle, dw_mode: u32) -> i32;
        pub fn GetConsoleOutputCP() -> u32;
        pub fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
        pub fn SetConsoleCP(w_code_page_id: u32) -> i32;
        pub fn GetConsoleScreenBufferInfo(
            h_console_output: Handle,
            lp_info: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        pub fn GetNumberOfConsoleInputEvents(
            h_console_input: Handle,
            lpc_number_of_events: *mut u32,
        ) -> i32;
        pub fn ReadConsoleInputW(
            h_console_input: Handle,
            lp_buffer: *mut InputRecord,
            n_length: u32,
            lp_number_of_events_read: *mut u32,
        ) -> i32;
        pub fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        pub fn WriteFile(
            h_file: Handle,
            lp_buffer: *const c_void,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        pub fn SetConsoleCtrlHandler(
            handler_routine: Option<extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    pub extern "system" fn ctrl_handler(_ctrl_type: u32) -> i32 {
        super::set_interrupted();
        1
    }
}

#[cfg(windows)]
pub struct Tty {
    in_h: win32::Handle,
    out_h: win32::Handle,
    orig_in_mode: u32,
    orig_out_mode: u32,
    orig_cp: u32,
    in_alt: bool,
    prev_cells: Vec<EncodedCell>,
    prev_w: usize,
    prev_h: usize,
    out_buf: Vec<u8>,
    pub cols: usize,
    pub rows: usize,
}

#[cfg(windows)]
impl Tty {
    pub fn open() -> Option<Self> {
        let in_h = unsafe { win32::GetStdHandle(win32::STD_INPUT_HANDLE) };
        let out_h = unsafe { win32::GetStdHandle(win32::STD_OUTPUT_HANDLE) };
        if in_h.is_null()
            || in_h == win32::INVALID_HANDLE_VALUE
            || out_h.is_null()
            || out_h == win32::INVALID_HANDLE_VALUE
        {
            return None;
        }
        let mut orig_in_mode = 0u32;
        let mut orig_out_mode = 0u32;
        if unsafe { win32::GetConsoleMode(in_h, &mut orig_in_mode) } == 0
            || unsafe { win32::GetConsoleMode(out_h, &mut orig_out_mode) } == 0
        {
            return None;
        }

        let orig_cp = unsafe { win32::GetConsoleOutputCP() };
        unsafe {
            win32::SetConsoleOutputCP(win32::CP_UTF8);
            win32::SetConsoleCP(win32::CP_UTF8);
            let want_out = orig_out_mode
                | win32::ENABLE_PROCESSED_OUTPUT
                | win32::ENABLE_VIRTUAL_TERMINAL_PROCESSING
                | win32::DISABLE_NEWLINE_AUTO_RETURN;
            if win32::SetConsoleMode(out_h, want_out) == 0 {
                let _ = win32::SetConsoleMode(
                    out_h,
                    orig_out_mode
                        | win32::ENABLE_PROCESSED_OUTPUT
                        | win32::ENABLE_VIRTUAL_TERMINAL_PROCESSING,
                );
            }
            let _ = win32::SetConsoleMode(
                in_h,
                win32::ENABLE_WINDOW_INPUT | win32::ENABLE_EXTENDED_FLAGS,
            );
            let _ = win32::SetConsoleCtrlHandler(Some(win32::ctrl_handler), 1);
        }

        let (cols, rows) = query_win_size(out_h).unwrap_or((120, 36));
        let mut tty = Self {
            in_h,
            out_h,
            orig_in_mode,
            orig_out_mode,
            orig_cp,
            in_alt: false,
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
            // Win32 reads native ReadConsoleInputW key-up events directly; no Kitty VT sequence needed.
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
        let _ = take_resized();
        if let Some((nc, nr)) = query_win_size(self.out_h) {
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

    pub fn flush_canvas(&mut self, w: usize, h: usize, cells: &[EncodedCell]) {
        if encode_cell_diff(
            &mut self.out_buf,
            &mut self.prev_cells,
            &mut self.prev_w,
            &mut self.prev_h,
            w,
            h,
            cells,
        ) {
            write_all_win(self.out_h, &self.out_buf);
        }
    }

    pub fn print_normal_lines(&mut self, lines: &[String]) {
        self.leave_alt();
        let mut out = String::new();
        for l in lines {
            out.push_str(l);
            out.push_str("\x1b[0m\r\n");
        }
        self.write_all(out.as_bytes());
    }

    pub fn notify_desktop(&mut self, _title: &str, _body: &str) {
        // In-terminal floating toast + WinMM DownloadDone chime already alert the user cleanly.
    }

    pub fn write_all(&self, data: &[u8]) {
        write_all_win(self.out_h, data);
    }

    pub fn poll_events(&mut self, wait: Duration) -> Vec<KeyEvent> {
        let mut avail = 0u32;
        unsafe {
            let _ = win32::GetNumberOfConsoleInputEvents(self.in_h, &mut avail);
        }
        if avail == 0 && !wait.is_zero() {
            let ms = wait.as_millis().min(200) as u32;
            unsafe {
                win32::WaitForSingleObject(self.in_h, ms);
                let _ = win32::GetNumberOfConsoleInputEvents(self.in_h, &mut avail);
            }
        }
        if avail == 0 {
            return Vec::new();
        }
        let mut raw_events = Vec::new();
        let mut recs = [unsafe { std::mem::zeroed::<win32::InputRecord>() }; 32];
        while avail > 0 {
            let to_read = avail.min(recs.len() as u32);
            let mut got = 0u32;
            if unsafe { win32::ReadConsoleInputW(self.in_h, recs.as_mut_ptr(), to_read, &mut got) }
                == 0
                || got == 0
            {
                break;
            }
            for rec in &recs[..got as usize] {
                if rec.event_type == win32::WINDOW_BUFFER_SIZE_EVENT {
                    RESIZED.store(true, Ordering::Relaxed);
                } else if rec.event_type == win32::KEY_EVENT {
                    let ke = unsafe { rec.event.key_event };
                    let released = ke.b_key_down == 0;
                    let ctrl = (ke.dw_control_key_state
                        & (win32::LEFT_CTRL_PRESSED | win32::RIGHT_CTRL_PRESSED))
                        != 0;
                    if !released && (ke.unicode_char == 0x03 || (ctrl && ke.w_virtual_key_code == 0x43)) {
                        set_interrupted();
                        continue;
                    }
                    if !released && (ke.unicode_char == 0x07 || (ctrl && ke.w_virtual_key_code == 0x47)) {
                        raw_events.push(KeyEvent {
                            key: Key::Finish,
                            released: false,
                            repeat: false,
                            from_csi: true,
                        });
                        continue;
                    }
                    let mapped = match ke.w_virtual_key_code {
                        0x10 => Some(Key::Dash),   // VK_SHIFT
                        0x26 => Some(Key::Up),     // VK_UP
                        0x28 => Some(Key::Down),   // VK_DOWN
                        0x25 => Some(Key::Left),   // VK_LEFT
                        0x27 => Some(Key::Right),  // VK_RIGHT
                        0x20 => Some(Key::Space),  // VK_SPACE
                        0x0D => Some(Key::Enter),  // VK_RETURN
                        0x09 => Some(Key::Tab),    // VK_TAB
                        0x1B => Some(Key::Esc),    // VK_ESCAPE
                        0x21 => Some(Key::PgUp),   // VK_PRIOR
                        0x22 => Some(Key::PgDn),   // VK_NEXT
                        0x70 => Some(Key::Help),             // VK_F1
                        0x71 => Some(Key::Finish),           // VK_F2
                        0x6B | 0xBB => Some(Key::ZoomIn),    // VK_ADD / VK_OEM_PLUS
                        0x6D | 0xBD => Some(Key::ZoomOut),   // VK_SUBTRACT / VK_OEM_MINUS
                        vk => {
                            let from_char = if ke.unicode_char != 0 {
                                char::from_u32(ke.unicode_char as u32).and_then(decode_char_key)
                            } else {
                                None
                            };
                            from_char.or_else(|| match vk {
                                // Fallback for key-up events where Win32 clears unicode_char.
                                0x57 => Some(Key::Up),     // W
                                0x53 => Some(Key::Down),   // S
                                0x41 => Some(Key::Left),   // A
                                0x44 => Some(Key::Right),  // D
                                _ => None,
                            })
                        }
                    };
                    if let Some(key) = mapped {
                        raw_events.push(KeyEvent {
                            key,
                            released,
                            repeat: !released && ke.w_repeat_count > 1,
                            from_csi: true,
                        });
                    }
                }
            }
            avail = avail.saturating_sub(got);
        }
        let mut out = Vec::with_capacity(raw_events.len());
        for ev in raw_events {
            if out.last().copied() != Some(ev) {
                out.push(ev);
            }
        }
        out
    }

    pub fn poll_keys(&mut self, wait: Duration) -> Vec<Key> {
        let mut out = Vec::new();
        for ev in self.poll_events(wait) {
            if ev.released {
                continue;
            }
            if ev.repeat
                && !matches!(
                    ev.key,
                    Key::Up | Key::Down | Key::Left | Key::Right | Key::PgUp | Key::PgDn
                )
            {
                continue;
            }
            if out.last().copied() != Some(ev.key) {
                out.push(ev.key);
            }
        }
        out
    }
}

#[cfg(windows)]
impl Drop for Tty {
    fn drop(&mut self) {
        self.leave_alt();
        unsafe {
            let _ = win32::SetConsoleMode(self.in_h, self.orig_in_mode);
            let _ = win32::SetConsoleMode(self.out_h, self.orig_out_mode);
            if self.orig_cp != 0 {
                let _ = win32::SetConsoleOutputCP(self.orig_cp);
            }
        }
    }
}

#[cfg(windows)]
fn query_win_size(out_h: win32::Handle) -> Option<(usize, usize)> {
    let mut info: win32::ConsoleScreenBufferInfo = unsafe { std::mem::zeroed() };
    if unsafe { win32::GetConsoleScreenBufferInfo(out_h, &mut info) } != 0 {
        let cols = (info.sr_window.right - info.sr_window.left + 1).max(1) as usize;
        let rows = (info.sr_window.bottom - info.sr_window.top + 1).max(1) as usize;
        Some((cols, rows))
    } else {
        None
    }
}

#[cfg(windows)]
fn write_all_win(out_h: win32::Handle, data: &[u8]) {
    let mut sent = 0usize;
    while sent < data.len() {
        let chunk = (data.len() - sent).min(65536) as u32;
        let mut written = 0u32;
        let ok = unsafe {
            win32::WriteFile(
                out_h,
                data[sent..].as_ptr() as *const std::ffi::c_void,
                chunk,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            break;
        }
        sent += written as usize;
    }
}

/// Decodes standard ANSI CSI, modified arrows (`\x1b[1;2A`), F1/F2, Shift+Tab,
/// and Kitty `CSI u` press/repeat/release events (including Ctrl+C/Ctrl+G, Russian Cyrillic & Shift).
#[allow(dead_code)]
pub(crate) fn decode_csi_raw(seq: &[u8]) -> Option<CsiDecoded> {
    if seq.len() < 3 || seq[0] != 0x1b || seq[1] != b'[' {
        return None;
    }
    let last = *seq.last()?;
    let params = &seq[2..seq.len() - 1];
    let s = std::str::from_utf8(params).ok()?;

    // Parse CSI `param0;mods:event_type` (Kitty protocol: event_type 1=press, 2=repeat, 3=release).
    let mut parts = s.split(';');
    let p0 = parts.next().unwrap_or("");
    let p1 = parts.next().unwrap_or("");
    let (mods, ev_type) = if p1.is_empty() {
        (1u32, 1u32)
    } else {
        let mut mp = p1.split(':');
        let m = mp.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
        let et = mp.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
        (m, et)
    };
    let mod_bits = mods.saturating_sub(1);
    let ctrl = (mod_bits & 4) != 0;
    let alt = (mod_bits & 2) != 0;
    let released = ev_type == 3;
    let repeat = ev_type == 2;

    let key = match last {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'Z' => Some(Key::Tab),
        b'P' => Some(Key::Help),
        b'Q' => Some(Key::Finish),
        b'~' => {
            let first_num = p0.split(':').next().unwrap_or("");
            match first_num {
                "5" => Some(Key::PgUp),
                "6" => Some(Key::PgDn),
                "11" => Some(Key::Help),
                "12" => Some(Key::Finish),
                _ => None,
            }
        }
        b'u' => {
            let cp: u32 = p0.split(':').next()?.parse().ok()?;
            if ctrl && !alt {
                if matches!(cp, 99 | 67 | 1089 | 1057) {
                    // Ctrl+C (Latin or Russian 'с') interrupts cleanly instead of firing Chronos!
                    return if released { None } else { Some(CsiDecoded::Interrupt) };
                }
                if matches!(cp, 103 | 71 | 1087 | 1055) {
                    // Ctrl+G (Latin or Russian 'п') triggers Finish.
                    return Some(CsiDecoded::Event(KeyEvent {
                        key: Key::Finish,
                        released,
                        repeat,
                        from_csi: true,
                    }));
                }
                // Never map other Ctrl+key shortcuts into gameplay movement/actions.
                return None;
            }
            if alt {
                return None;
            }
            match cp {
                13 | 57414 => Some(Key::Enter),     // Enter / KP_ENTER
                9 => Some(Key::Tab),
                27 => Some(Key::Esc),
                32 => Some(Key::Space),
                57441 | 57447 => Some(Key::Dash),   // Kitty Left/Right Shift
                57413 => Some(Key::ZoomIn),         // KP_ADD
                57412 => Some(Key::ZoomOut),        // KP_SUBTRACT
                57399..=57408 => Some(Key::Digit((cp - 57399) as u8)),
                other => char::from_u32(other).and_then(decode_char_key),
            }
        }
        _ => None,
    }?;
    Some(CsiDecoded::Event(KeyEvent {
        key,
        released,
        repeat,
        from_csi: true,
    }))
}

#[allow(dead_code)]
pub(crate) fn decode_csi_event(seq: &[u8]) -> Option<KeyEvent> {
    match decode_csi_raw(seq) {
        Some(CsiDecoded::Event(ev)) => Some(ev),
        _ => None,
    }
}

#[allow(dead_code)]
fn decode_csi(seq: &[u8]) -> Option<Key> {
    decode_csi_event(seq).filter(|e| !e.released).map(|e| e.key)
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
        assert_eq!(decode_csi(b"\x1b[32;1:3u"), None);
        assert_eq!(decode_char_key('ц'), Some(Key::Up));
        assert_eq!(decode_char_key('в'), Some(Key::Right));
        assert_eq!(decode_char_key('l'), Some(Key::Lang));
        assert_eq!(decode_char_key('L'), Some(Key::Lang));
        assert_eq!(decode_char_key('д'), Some(Key::Lang));
        assert_eq!(decode_char_key('+'), Some(Key::ZoomIn));
        assert_eq!(decode_char_key('='), Some(Key::ZoomIn));
        assert_eq!(decode_char_key('-'), Some(Key::ZoomOut));
        assert_eq!(decode_char_key('_'), Some(Key::ZoomOut));
        assert_eq!(decode_csi(b"\x1b[108u"), Some(Key::Lang));
        assert_eq!(decode_csi(b"\x1b[43u"), Some(Key::ZoomIn));
        assert_eq!(decode_csi(b"\x1b[61u"), Some(Key::ZoomIn));
        assert_eq!(decode_csi(b"\x1b[45u"), Some(Key::ZoomOut));
        // Kitty key-release, repeat, Shift, and Russian Cyrillic CSI u
        assert_eq!(
            decode_csi_event(b"\x1b[119;1:3u"),
            Some(KeyEvent { key: Key::Up, released: true, repeat: false, from_csi: true })
        );
        assert_eq!(
            decode_csi_event(b"\x1b[119;1:2u"),
            Some(KeyEvent { key: Key::Up, released: false, repeat: true, from_csi: true })
        );
        assert_eq!(
            decode_csi_event(b"\x1b[1;1:3C"),
            Some(KeyEvent { key: Key::Right, released: true, repeat: false, from_csi: true })
        );
        assert_eq!(
            decode_csi_event(b"\x1b[1094;1:1u"),
            Some(KeyEvent { key: Key::Up, released: false, repeat: false, from_csi: true })
        );
        assert_eq!(
            decode_csi_event(b"\x1b[57441;1:1u"),
            Some(KeyEvent { key: Key::Dash, released: false, repeat: false, from_csi: true })
        );
        // Kitty Ctrl+C interrupts cleanly (both Latin & Cyrillic); Ctrl+G triggers Finish; other Ctrl ignored
        assert_eq!(decode_csi_raw(b"\x1b[99;5u"), Some(CsiDecoded::Interrupt));
        assert_eq!(decode_csi_raw(b"\x1b[1089;5:1u"), Some(CsiDecoded::Interrupt));
        assert_eq!(decode_csi_raw(b"\x1b[99;5:3u"), None);
        assert_eq!(
            decode_csi_event(b"\x1b[103;5u"),
            Some(KeyEvent { key: Key::Finish, released: false, repeat: false, from_csi: true })
        );
        assert_eq!(decode_csi_raw(b"\x1b[119;5u"), None);
        #[cfg(windows)]
        assert_eq!(std::mem::size_of::<win32::InputRecord>(), 20);
    }

    #[test]
    fn prove_and_falsify_100x_installer_diff() {
        use std::hint::black_box;
        use std::time::Instant;

        fn naive_encode_diff_t0(
            out_buf: &mut Vec<u8>,
            prev_cells: &mut Vec<EncodedCell>,
            w: usize,
            h: usize,
            cells: &[EncodedCell],
        ) -> bool {
            out_buf.clear();
            out_buf.extend_from_slice(b"\x1b[?2026h");
            let mut any_diff = false;
            let mut cur_fg = u32::MAX;
            let mut cur_bg = u32::MAX;
            let mut cur_r = usize::MAX;
            let mut cur_c = usize::MAX;
            for r in 0..h {
                let row_off = r * w;
                let mut c = 0usize;
                while c < w {
                    let prev = prev_cells[row_off + c];
                    let cur = cells[row_off + c];
                    if prev.ch == cur.ch && prev.fg == cur.fg && prev.bg == cur.bg && prev.bold == cur.bold {
                        c += 1;
                        continue;
                    }
                    any_diff = true;
                    if cur_r != r || cur_c != c {
                        out_buf.extend_from_slice(format!("\x1b[{};{}H", r + 1, c + 1).as_bytes());
                        cur_r = r;
                        cur_c = c;
                    }
                    if cur.fg != cur_fg || cur.bg != cur_bg {
                        out_buf.extend_from_slice(
                            format!(
                                "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                                (cur.fg >> 16) & 0xFF,
                                (cur.fg >> 8) & 0xFF,
                                cur.fg & 0xFF,
                                (cur.bg >> 16) & 0xFF,
                                (cur.bg >> 8) & 0xFF,
                                cur.bg & 0xFF
                            )
                            .as_bytes(),
                        );
                        cur_fg = cur.fg;
                        cur_bg = cur.bg;
                    }
                    let mut u = [0u8; 4];
                    out_buf.extend_from_slice(cur.ch.encode_utf8(&mut u).as_bytes());
                    c += 1;
                    cur_c += 1;
                }
            }
            if !any_diff {
                return false;
            }
            out_buf.extend_from_slice(b"\x1b[0m\x1b[?2026l");
            prev_cells.clear();
            prev_cells.extend_from_slice(&cells[..w * h]);
            true
        }

        let w = 270usize;
        let h = 65usize;
        let mut cells = vec![
            EncodedCell {
                ch: '▀',
                fg: 0x3A4868,
                bg: 0x161A26,
                bold: false,
            };
            w * h
        ];
        for (i, c) in cells.iter_mut().enumerate() {
            c.fg = 0x203040 + ((i as u32 * 97) & 0x3F3F3F);
        }

        let mut out_t0 = Vec::with_capacity(131072);
        let mut prev_t0 = cells.clone();
        let mut out_t1 = Vec::with_capacity(131072);
        let mut prev_t1 = Vec::new();
        let mut prev_w = 0usize;
        let mut prev_h = 0usize;
        assert!(encode_cell_diff_masked(
            &mut out_t1,
            &mut prev_t1,
            &mut prev_w,
            &mut prev_h,
            w,
            h,
            &cells,
            None,
        ));

        // 1. PROVE >= 100x: 1-row / sub-row HUD cursor-blink differential flush on 270x65
        // Also test sub-row dirty span when caller knows the HUD widget rect (`col_range`).
        let iters0 = if cfg!(debug_assertions) { 40 } else { 1000 };
        let s0 = Instant::now();
        for i in 0..iters0 {
            cells[w + 12].ch = if i & 1 == 0 { '█' } else { ' ' };
            assert!(naive_encode_diff_t0(&mut out_t0, &mut prev_t0, w, h, &cells));
            black_box(out_t0.len());
        }
        let t0_ns = s0.elapsed().as_nanos() as f64 / iters0 as f64;

        let iters1 = if cfg!(debug_assertions) { 400 } else { 100_000 };
        let s1 = Instant::now();
        for i in 0..iters1 {
            cells[w + 12].ch = if i & 1 == 0 { '█' } else { ' ' };
            assert!(encode_cell_diff_rect(
                &mut out_t1,
                &mut prev_t1,
                &mut prev_w,
                &mut prev_h,
                w,
                h,
                &cells,
                1..2,
                0..32,
            ));
            black_box(out_t1.len());
        }
        let t1_ns = s1.elapsed().as_nanos() as f64 / iters1 as f64;
        let hud_speedup = t0_ns / t1_ns.max(1.0);
        assert_eq!(prev_t0.len(), prev_t1.len());

        // 2. FALSIFY 100x: 100%-mutated full-screen TrueColor ANSI serialization vs raw byte memcpy floor
        let full_iters = if cfg!(debug_assertions) { 8 } else { 200 };
        let sf = Instant::now();
        for k in 0..full_iters {
            let mask = ((k as u32) + 1) & 0xFF;
            for c in &mut cells {
                c.fg ^= mask;
            }
            assert!(encode_cell_diff(
                &mut out_t1,
                &mut prev_t1,
                &mut prev_w,
                &mut prev_h,
                w,
                h,
                &cells,
            ));
            black_box(out_t1.len());
        }
        let full_diff_ns = sf.elapsed().as_nanos() as f64 / full_iters as f64;

        let ansi_template = out_t1.clone();
        let mut copy_sink = Vec::with_capacity(ansi_template.len() + 64);
        let sc = Instant::now();
        for k in 0..full_iters {
            copy_sink.clear();
            copy_sink.extend_from_slice(black_box(&ansi_template));
            prev_t0.copy_from_slice(black_box(&cells));
            black_box(copy_sink[k % ansi_template.len()]);
        }
        let memcpy_floor_ns = sc.elapsed().as_nanos() as f64 / full_iters as f64;
        let max_full_ansi_ceiling = full_diff_ns / memcpy_floor_ns.max(1.0);

        println!(
            "INSTALLER_100X_SUITE hud_t0_ns={t0_ns:.1} hud_t1_ns={t1_ns:.1} hud_speedup={hud_speedup:.1}x falsify_full_ansi_ceiling={max_full_ansi_ceiling:.2}x (payload={}B)",
            ansi_template.len()
        );

        assert!(
            max_full_ansi_ceiling < 100.0,
            "expected full-screen 330KB TrueColor ANSI generation to be within <100x of raw memcpy floor, got {max_full_ansi_ceiling:.2}x"
        );
        #[cfg(not(debug_assertions))]
        {
            let min_proof = if std::env::var_os("CI").is_some() { 40.0 } else { 100.0 };
            assert!(
                hud_speedup >= min_proof,
                "expected >= {min_proof}x speedup on 1-row HUD diff, got {hud_speedup:.2}x (T0={t0_ns:.1}ns, T1={t1_ns:.1}ns)"
            );
        }
    }
}
