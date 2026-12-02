//! Zero-bloat POSIX TTY controller (raw/cbreak, SIGWINCH, Russian+Latin key decoder, diff ANSI flush, OS/OSC-9 push).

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
    prev_rows: Vec<String>,
    out_scratch: String,
    pub cols: usize,
    pub rows: usize,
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
        raw.c_lflag &= !(libc::ICANON | libc::ECHO);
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
            prev_rows: Vec::new(),
            out_scratch: String::with_capacity(65536),
            cols: cols.max(52),
            rows: rows.max(16),
        };
        tty.enter_alt();
        Some(tty)
    }

    pub fn enter_alt(&mut self) {
        if !self.in_alt {
            self.in_alt = true;
            self.prev_rows.clear();
            self.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
        }
    }

    pub fn leave_alt(&mut self) {
        if self.in_alt {
            self.in_alt = false;
            self.prev_rows.clear();
            self.write_all(b"\x1b[0m\x1b[?1049l\x1b[?25h");
        }
    }

    #[allow(dead_code)]
    pub fn invalidate(&mut self) {
        self.prev_rows.clear();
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
                self.prev_rows.clear();
                self.write_all(b"\x1b[2J\x1b[H");
                return true;
            }
        }
        false
    }

    /// Synchronized differential row flush (zero flicker, transmits only changed rows).
    pub fn flush_rows(&mut self, rows: &[String]) {
        use std::fmt::Write;
        self.out_scratch.clear();
        self.out_scratch.push_str("\x1b[?2026h");
        let prev_n = self.prev_rows.len();
        let cur_n = rows.len();
        let mut any_diff = false;
        for (idx, line) in rows.iter().enumerate() {
            if idx >= prev_n || self.prev_rows[idx] != *line {
                let _ = write!(self.out_scratch, "\x1b[{};1H{}\x1b[0m\x1b[K", idx + 1, line);
                any_diff = true;
            }
        }
        if cur_n < prev_n {
            for idx in cur_n..prev_n {
                let _ = write!(self.out_scratch, "\x1b[{};1H\x1b[0m\x1b[K", idx + 1);
            }
            any_diff = true;
        }
        if !any_diff {
            return;
        }
        self.out_scratch.push_str("\x1b[?2026l");
        let bytes = self.out_scratch.as_bytes().to_vec();
        self.write_all(&bytes);

        self.prev_rows.resize(cur_n, String::new());
        for (dst, src) in self.prev_rows.iter_mut().zip(rows.iter()) {
            dst.clear();
            dst.push_str(src);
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
        let mut sent = 0usize;
        while sent < data.len() {
            let n = unsafe {
                libc::write(
                    self.fd,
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
                        fd: self.fd,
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
        self.parse_keys()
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
                        if self.buf.len() - i < 16 {
                            break;
                        }
                        i += 1;
                        continue;
                    }
                    let seq = &self.buf[i..=end];
                    i = end + 1;
                    match seq {
                        b"\x1b[A" | b"\x1b[1A" => out.push(Key::Up),
                        b"\x1b[B" | b"\x1b[1B" => out.push(Key::Down),
                        b"\x1b[C" | b"\x1b[1C" => out.push(Key::Right),
                        b"\x1b[D" | b"\x1b[1D" => out.push(Key::Left),
                        b"\x1b[5~" => out.push(Key::PgUp),
                        b"\x1b[6~" => out.push(Key::PgDn),
                        b"\x1b[11~" => out.push(Key::Help),
                        b"\x1b[12~" => out.push(Key::Finish),
                        _ => {}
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
                    b'?' => out.push(Key::Help),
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
