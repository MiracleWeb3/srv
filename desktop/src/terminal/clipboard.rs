use anyhow::{anyhow, Context, Result};
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub enum ClipboardPayload {
    Image {
        png_bytes: Vec<u8>,
        width: usize,
        height: usize,
    },
    Text(String),
    Empty,
}

/// Keeps a single process-wide `arboard::Clipboard` instance alive so X11 selection
/// ownership persists after `write_clipboard_text` returns (dropping `Clipboard` on
/// X11 immediately loses ownership unless a clipboard manager grabs it first).
fn shared_clipboard() -> &'static Mutex<Option<arboard::Clipboard>> {
    static INSTANCE: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(None))
}

fn with_clipboard<T>(mut f: impl FnMut(&mut arboard::Clipboard) -> Result<T>) -> Result<T> {
    let mut guard = shared_clipboard()
        .lock()
        .map_err(|_| anyhow!("clipboard lock poisoned"))?;
    if guard.is_none() {
        *guard = Some(arboard::Clipboard::new().context("failed to open system clipboard")?);
    }
    let cb = guard
        .as_mut()
        .ok_or_else(|| anyhow!("clipboard unavailable"))?;
    match f(cb) {
        Ok(v) => Ok(v),
        Err(first_err) => {
            // Re-open clipboard handle once in case the display connection reset.
            if let Ok(fresh) = arboard::Clipboard::new() {
                *guard = Some(fresh);
                if let Some(cb2) = guard.as_mut() {
                    return f(cb2);
                }
            }
            Err(first_err)
        }
    }
}

/// Encodes raw RGBA8 pixel buffer into a fast-compressed PNG in memory.
pub fn encode_rgba_to_png(rgba: &[u8], width: usize, height: usize) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        return Err(anyhow!("empty clipboard image"));
    }
    let expected = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| anyhow!("clipboard image dimensions overflow"))?;
    if rgba.len() < expected {
        return Err(anyhow!(
            "clipboard image buffer too short: got {}, expected {}",
            rgba.len(),
            expected
        ));
    }
    let mut out = Vec::with_capacity((width * height).min(512 * 1024));
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut out), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .context("failed to write PNG header")?;
        writer
            .write_image_data(&rgba[..expected])
            .context("failed to encode PNG pixels")?;
    }
    Ok(out)
}

#[cfg(target_os = "linux")]
fn read_png_dimensions(bytes: &[u8]) -> Option<(usize, usize)> {
    // PNG IHDR width (bytes 16..20) and height (bytes 20..24), big-endian u32.
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn read_linux_cli_png() -> Option<(Vec<u8>, usize, usize)> {
    use std::process::{Command, Stdio};

    // Wayland first when WAYLAND_DISPLAY is active.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Ok(out) = Command::new("wl-paste")
            .args(["--no-newline", "--type", "image/png"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                if let Some((w, h)) = read_png_dimensions(&out.stdout) {
                    return Some((out.stdout, w, h));
                }
            }
        }
    }

    // X11 fast path: grab raw image/png directly without RGBA decode/re-encode.
    if std::env::var_os("DISPLAY").is_some() {
        if let Ok(targets) = Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "TARGETS", "-o"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if targets.status.success() {
                let list = String::from_utf8_lossy(&targets.stdout);
                if list.lines().any(|l| l.trim() == "image/png") {
                    if let Ok(out) = Command::new("xclip")
                        .args(["-selection", "clipboard", "-t", "image/png", "-o"])
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output()
                    {
                        if out.status.success() {
                            if let Some((w, h)) = read_png_dimensions(&out.stdout) {
                                return Some((out.stdout, w, h));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Reads the OS clipboard, preferring image data first (for instant screenshot
/// pasting into remote AI agents) and falling back to UTF-8 text.
pub fn read_clipboard() -> Result<ClipboardPayload> {
    // On Linux, try direct zero-reencode PNG fetch first (handles xclip/Flameshot/Chrome).
    #[cfg(target_os = "linux")]
    if let Some((png_bytes, width, height)) = read_linux_cli_png() {
        return Ok(ClipboardPayload::Image {
            png_bytes,
            width,
            height,
        });
    }

    let res = with_clipboard(|cb| {
        if let Ok(img) = cb.get_image() {
            if img.width > 0 && img.height > 0 && !img.bytes.is_empty() {
                let png_bytes = encode_rgba_to_png(&img.bytes, img.width, img.height)?;
                return Ok(ClipboardPayload::Image {
                    png_bytes,
                    width: img.width,
                    height: img.height,
                });
            }
        }
        if let Ok(text) = cb.get_text() {
            if !text.is_empty() {
                return Ok(ClipboardPayload::Text(text));
            }
        }
        Ok(ClipboardPayload::Empty)
    });

    if let Ok(ref payload) = res {
        if !matches!(payload, ClipboardPayload::Empty) {
            return res;
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(text) = read_linux_cli_text(false) {
            return Ok(ClipboardPayload::Text(text));
        }
    }

    res
}

/// Reads clipboard text with a Linux PRIMARY fallback (for Shift+Insert).
pub fn read_clipboard_or_primary() -> Result<ClipboardPayload> {
    match read_clipboard() {
        Ok(ClipboardPayload::Empty) | Err(_) => {
            #[cfg(target_os = "linux")]
            if let Some(text) = read_linux_cli_text(true) {
                return Ok(ClipboardPayload::Text(text));
            }
            read_clipboard()
        }
        other => other,
    }
}

#[cfg(target_os = "linux")]
fn read_linux_cli_text(primary: bool) -> Option<String> {
    use std::process::{Command, Stdio};

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut cmd = Command::new("wl-paste");
        cmd.arg("--no-newline");
        if primary {
            cmd.arg("--primary");
        }
        if let Ok(out) = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        let sel = if primary { "primary" } else { "clipboard" };
        if let Ok(out) = Command::new("xclip")
            .args(["-selection", sel, "-o"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        let xsel_flag = if primary { "-op" } else { "-ob" };
        if let Ok(out) = Command::new("xsel")
            .arg(xsel_flag)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn pipe_to_cmd(bin: &str, args: &[&str], bytes: &[u8]) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let Ok(mut child) = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(bytes);
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn write_linux_cli_clipboard(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut ok = false;
    // Write both Wayland (wl-copy) and X11 (xclip/xsel) CLIPBOARD + PRIMARY so pasting via
    // Ctrl+V OR Shift+Insert into Chrome/Firefox/Electron/XWayland always works reliably.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if pipe_to_cmd("wl-copy", &[], bytes) {
            ok = true;
            let _ = pipe_to_cmd("wl-copy", &["--primary"], bytes);
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        if pipe_to_cmd("xclip", &["-selection", "clipboard", "-i"], bytes) {
            ok = true;
            let _ = pipe_to_cmd("xclip", &["-selection", "primary", "-i"], bytes);
        } else if pipe_to_cmd("xsel", &["--clipboard", "--input"], bytes) {
            ok = true;
            let _ = pipe_to_cmd("xsel", &["--primary", "--input"], bytes);
        }
    }
    ok
}

pub fn write_clipboard_text(text: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    let cli_ok = write_linux_cli_clipboard(text);

    let arboard_res = with_clipboard(|cb| {
        cb.set_text(text.to_string())
            .context("failed to set system clipboard text")
    });

    #[cfg(target_os = "linux")]
    if cli_ok {
        return Ok(());
    }
    arboard_res
}

/// Writes text to BOTH GPUI clipboard/primary AND the native OS clipboard (asynchronously on Linux
/// via wl-copy / xclip / xsel + arboard) so pasting into external browsers works with Ctrl+V & Shift+Insert.
pub fn copy_text_to_system(text: String, cx: &mut gpui::App) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    cx.write_to_primary(gpui::ClipboardItem::new_string(text.clone()));
    std::thread::spawn(move || {
        let _ = write_clipboard_text(&text);
    });
}

/// Formats pasted text for a VT terminal, using bracketed paste (`\x1b[200~...\x1b[201~`)
/// when active and stripping embedded end-bracket escape sequences.
pub fn format_paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if !bracketed {
        return normalized.into_bytes();
    }
    let safe = normalized.replace("\x1b[201~", "");
    let mut out = Vec::with_capacity(safe.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    out.extend_from_slice(safe.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_rgba_to_valid_png() {
        let rgba = vec![0x11, 0x22, 0x33, 0xFF, 0xAA, 0xBB, 0xCC, 0xFF];
        let png = encode_rgba_to_png(&rgba, 2, 1).expect("encode");
        assert_eq!(detect_image_mime(&png), Some("image/png"));
    }

    #[test]
    fn bracketed_paste_sanitizes_end_sequence() {
        let bytes = format_paste_bytes("hello\x1b[201~world\nline2", true);
        assert_eq!(bytes, b"\x1b[200~helloworld\rline2\x1b[201~");
    }
}
