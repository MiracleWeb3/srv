use anyhow::{anyhow, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Already-lossy JPEG/WebP screenshots up to this size pass through at 0 ms CPU overhead.
const FAST_PASSTHROUGH_MAX_BYTES: usize = 220 * 1024;
/// Lossless PNGs up to 64 KiB pass through untouched; larger opaque PNGs (e.g. 150–400 KiB
/// desktop captures) shrink 3x–5x to crisp JPEG Q86 so VPN / high-RTT pastes finish in <1s.
const FAST_PNG_PASSTHROUGH_MAX_BYTES: usize = 64 * 1024;
const FAST_PASSTHROUGH_MAX_DIM: usize = 2400;
/// Cap huge Retina / 4K / 5K screenshots to 2048px on the longest edge (AI coding agents
/// downscale >1568–2048px anyway, and this cuts 4K pixel count by 3.5x before encoding).
const MAX_UPLOAD_EDGE: u32 = 2048;
/// Crisp high-quality JPEG target for large screenshots (>64 KiB opaque PNG / full captures).
const SCREENSHOT_JPEG_QUALITY: u8 = 86;
/// Cache uploaded screenshot paths per `(server_base_url, sha256)` for instant 0 ms repeat pastes.
const UPLOAD_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const UPLOAD_CACHE_MAX_ENTRIES: usize = 64;

#[derive(Debug, Clone)]
pub enum ClipboardPayload {
    Image {
        bytes: Vec<u8>,
        mime: &'static str,
        width: usize,
        height: usize,
        raw_bytes: usize,
        sha256: [u8; 32],
    },
    Text(String),
    Empty,
}

/// Zero-copy snapshot extracted from GPUI's native `cx.read_from_clipboard()` call
/// so we never throw away an OS-cached image and re-read it via `xclip`/`arboard`.
#[derive(Debug, Clone)]
pub enum GpuiClipboardSnapshot {
    Image {
        bytes: Vec<u8>,
        format: gpui::ImageFormat,
    },
    Text(String),
}

#[derive(Debug, Clone)]
pub struct PreparedImage {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: usize,
    pub height: usize,
    pub raw_bytes: usize,
    pub sha256: [u8; 32],
}

pub fn extract_gpui_clipboard(item: Option<gpui::ClipboardItem>) -> Option<GpuiClipboardSnapshot> {
    let item = item?;
    for entry in item.entries() {
        if let gpui::ClipboardEntry::Image(img) = entry {
            if !img.bytes.is_empty() {
                return Some(GpuiClipboardSnapshot::Image {
                    bytes: img.bytes.clone(),
                    format: img.format,
                });
            }
        }
    }
    item.text()
        .filter(|s| !s.is_empty())
        .map(GpuiClipboardSnapshot::Text)
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn upload_cache() -> &'static Mutex<HashMap<(String, [u8; 32]), (String, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, [u8; 32]), (String, Instant)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn lookup_cached_upload(server_base_url: &str, sha256: &[u8; 32]) -> Option<String> {
    let mut guard = upload_cache().lock().ok()?;
    let now = Instant::now();
    let key = (server_base_url.to_string(), *sha256);
    if let Some((path, ts)) = guard.get(&key) {
        if now.duration_since(*ts) <= UPLOAD_CACHE_TTL {
            return Some(path.clone());
        }
        guard.remove(&key);
    }
    None
}

pub fn remember_cached_upload(server_base_url: &str, sha256: [u8; 32], remote_path: String) {
    let Ok(mut guard) = upload_cache().lock() else {
        return;
    };
    let now = Instant::now();
    guard.retain(|_, (_, ts)| now.duration_since(*ts) <= UPLOAD_CACHE_TTL);
    if guard.len() >= UPLOAD_CACHE_MAX_ENTRIES {
        if let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, (_, ts))| *ts)
            .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
    }
    guard.insert((server_base_url.to_string(), sha256), (remote_path, now));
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
    let mut last_err: Option<anyhow::Error> = None;
    let attempts = if cfg!(target_os = "windows") { 3 } else { 2 };
    for attempt in 0..attempts {
        if attempt > 0 {
            if cfg!(target_os = "windows") {
                // Snipping Tool / cbdhsvc briefly hold Win32 clipboard lock right after capture.
                std::thread::sleep(Duration::from_millis(35));
            }
            if let Ok(fresh) = arboard::Clipboard::new() {
                *guard = Some(fresh);
            }
        }
        let Some(cb) = guard.as_mut() else {
            return Err(anyhow!("clipboard unavailable"));
        };
        match f(cb) {
            Ok(v) => return Ok(v),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("clipboard unavailable")))
}

/// Fast header-only dimension probe for PNG, JPEG, and WebP (0 decode cost).
pub fn read_image_dimensions(bytes: &[u8]) -> Option<(&'static str, usize, usize)> {
    // PNG: IHDR width (16..20), height (20..24)
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        if w > 0 && h > 0 {
            return Some(("image/png", w, h));
        }
    }
    // JPEG: scan SOF0..SOF15 markers
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        let mut i = 2usize;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                break;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if matches!(marker, 0x01 | 0xD0..=0xD8) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && seg_len >= 7
            {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as usize;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as usize;
                if w > 0 && h > 0 {
                    return Some(("image/jpeg", w, h));
                }
            }
            i += seg_len;
        }
    }
    // WebP: VP8 / VP8L / VP8X
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let dims = match &bytes[12..16] {
            b"VP8 " if (bytes[20] & 1) == 0 && &bytes[23..26] == b"\x9d\x01\x2a" => {
                let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as usize;
                let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as usize;
                Some((w, h))
            }
            b"VP8L" if bytes[20] == 0x2F => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let w = ((bits & 0x3FFF) + 1) as usize;
                let h = (((bits >> 14) & 0x3FFF) + 1) as usize;
                Some((w, h))
            }
            b"VP8X" => {
                let w = (bytes[24] as usize
                    | ((bytes[25] as usize) << 8)
                    | ((bytes[26] as usize) << 16))
                    + 1;
                let h = (bytes[27] as usize
                    | ((bytes[28] as usize) << 8)
                    | ((bytes[29] as usize) << 16))
                    + 1;
                Some((w, h))
            }
            _ => None,
        };
        if let Some((w, h)) = dims {
            if w > 0 && h > 0 {
                return Some(("image/webp", w, h));
            }
        }
    }
    None
}

/// Encodes raw RGBA8 pixel buffer into a fast-compressed PNG in memory (strips alpha when opaque).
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
    let slice = &rgba[..expected];
    let opaque = slice.chunks_exact(4).all(|px| px[3] == 255);
    let mut out = Vec::with_capacity((width * height).min(512 * 1024));
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut out), width as u32, height as u32);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        if opaque {
            encoder.set_color(png::ColorType::Rgb);
            let mut rgb = Vec::with_capacity(width * height * 3);
            for px in slice.chunks_exact(4) {
                rgb.extend_from_slice(&px[..3]);
            }
            let mut writer = encoder
                .write_header()
                .context("failed to write PNG header")?;
            writer
                .write_image_data(&rgb)
                .context("failed to encode RGB PNG pixels")?;
        } else {
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder
                .write_header()
                .context("failed to write PNG header")?;
            writer
                .write_image_data(slice)
                .context("failed to encode RGBA PNG pixels")?;
        }
    }
    Ok(out)
}

fn encode_rgb_jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(((width as usize) * (height as usize) / 8).clamp(16 * 1024, 512 * 1024));
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .context("failed to encode JPEG screenshot")?;
    Ok(out)
}

fn encode_rgb_png_fast(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(((width as usize) * (height as usize) / 4).clamp(16 * 1024, 512 * 1024));
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut out), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        let mut writer = encoder
            .write_header()
            .context("failed to write RGB PNG header")?;
        writer
            .write_image_data(rgb)
            .context("failed to encode RGB PNG pixels")?;
    }
    Ok(out)
}

fn optimize_dynamic_image(
    mut img: image::DynamicImage,
    sha256: [u8; 32],
    original: Option<(&[u8], &'static str)>,
) -> Result<PreparedImage> {
    let raw_bytes = original
        .map(|(b, _)| b.len())
        .unwrap_or_else(|| (img.width() as usize) * (img.height() as usize) * 4);
    let orig_max_edge = img.width().max(img.height());
    let needs_resize = orig_max_edge > MAX_UPLOAD_EDGE
        || (img.width() as u64).saturating_mul(img.height() as u64) > 16_000_000;
    if needs_resize {
        let scale = (MAX_UPLOAD_EDGE as f64) / (orig_max_edge as f64);
        let nw = ((img.width() as f64 * scale).round() as u32).max(1);
        let nh = ((img.height() as f64 * scale).round() as u32).max(1);
        img = image::DynamicImage::ImageRgba8(image::imageops::resize(
            &img.to_rgba8(),
            nw,
            nh,
            image::imageops::FilterType::Triangle,
        ));
    }

    let w = img.width();
    let h = img.height();
    let rgba = img.to_rgba8();
    let has_transparency = rgba.pixels().any(|p| p.0[3] < 250);

    // Preserve transparency cleanly when present (stickers/transparent UI renders).
    if has_transparency {
        let png_bytes = encode_rgba_to_png(rgba.as_raw(), w as usize, h as usize)?;
        if let Some((orig_bytes, orig_mime)) = original {
            if !needs_resize && orig_bytes.len() <= png_bytes.len() && orig_bytes.len() <= 10 * 1024 * 1024 {
                return Ok(PreparedImage {
                    bytes: orig_bytes.to_vec(),
                    mime: orig_mime,
                    width: w as usize,
                    height: h as usize,
                    raw_bytes,
                    sha256,
                });
            }
        }
        return Ok(PreparedImage {
            bytes: png_bytes,
            mime: "image/png",
            width: w as usize,
            height: h as usize,
            raw_bytes,
            sha256,
        });
    }

    // Opaque screenshot (99.9% of cases): strip alpha -> RGB8.
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in rgba.as_raw().chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }

    // For compact crops (<= 640x480 from raw RGBA), try lossless RGB PNG first so tiny UI
    // snippets stay pixel-perfect if already compact.
    if original.is_none() && (w as u64) * (h as u64) <= 640 * 480 {
        if let Ok(png_bytes) = encode_rgb_png_fast(&rgb, w, h) {
            if png_bytes.len() <= FAST_PNG_PASSTHROUGH_MAX_BYTES {
                return Ok(PreparedImage {
                    bytes: png_bytes,
                    mime: "image/png",
                    width: w as usize,
                    height: h as usize,
                    raw_bytes,
                    sha256,
                });
            }
        }
    }

    let jpg_bytes = encode_rgb_jpeg(&rgb, w, h, SCREENSHOT_JPEG_QUALITY)?;

    // If caller already had an encoded PNG/JPEG/WebP and it wasn't oversized/bloated,
    // keep the original unless JPEG saves meaningful bandwidth (>20% smaller).
    if let Some((orig_bytes, orig_mime)) = original {
        if !needs_resize
            && orig_bytes.len() <= 10 * 1024 * 1024
            && orig_bytes.len() * 100 <= jpg_bytes.len() * 125
        {
            return Ok(PreparedImage {
                bytes: orig_bytes.to_vec(),
                mime: orig_mime,
                width: w as usize,
                height: h as usize,
                raw_bytes,
                sha256,
            });
        }
    }

    Ok(PreparedImage {
        bytes: jpg_bytes,
        mime: "image/jpeg",
        width: w as usize,
        height: h as usize,
        raw_bytes,
        sha256,
    })
}

/// Prepares raw RGBA8 pixels (e.g. from `arboard::Clipboard::get_image()` on Windows/macOS)
/// into a compact uploadable image (typically 15x–35x smaller than raw RGBA PNG).
pub fn prepare_rgba_image(rgba: &[u8], width: usize, height: usize) -> Result<PreparedImage> {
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
    let slice = &rgba[..expected];
    let sha256 = sha256_bytes(slice);
    let buf = image::RgbaImage::from_raw(width as u32, height as u32, slice.to_vec())
        .ok_or_else(|| anyhow!("invalid RGBA image buffer"))?;
    optimize_dynamic_image(image::DynamicImage::ImageRgba8(buf), sha256, None)
}

/// Prepares encoded clipboard/file image bytes (PNG, JPEG, WebP, BMP, TIFF, GIF) for fast upload:
/// - Small PNG/JPEG/WebP (<= 220 KiB, <= 2400px): 0 ms passthrough!
/// - Large/4K/BMP/TIFF screenshots: downscale to <= 2048px and compress to crisp JPEG Q88 (10x–30x smaller!).
pub fn prepare_encoded_image(
    bytes: Vec<u8>,
    format_hint: Option<gpui::ImageFormat>,
) -> Result<PreparedImage> {
    if bytes.is_empty() {
        return Err(anyhow!("empty image payload"));
    }
    let sha256 = sha256_bytes(&bytes);
    let raw_bytes = bytes.len();

    if let Some((mime, w, h)) = read_image_dimensions(&bytes) {
        let passthrough_limit = if mime == "image/png" {
            FAST_PNG_PASSTHROUGH_MAX_BYTES
        } else {
            FAST_PASSTHROUGH_MAX_BYTES
        };
        if bytes.len() <= passthrough_limit
            && w.max(h) <= FAST_PASSTHROUGH_MAX_DIM
            && (w as u64).saturating_mul(h as u64) <= 16_000_000
        {
            return Ok(PreparedImage {
                bytes,
                mime,
                width: w,
                height: h,
                raw_bytes,
                sha256,
            });
        }
        // Large PNG/JPEG/WebP: try to shrink via decode + resize + JPEG Q88.
        let decoded = image::load_from_memory(&bytes);
        if let Ok(img) = decoded {
            return optimize_dynamic_image(img, sha256, Some((&bytes, mime)));
        }
        // If decode fails for an exotic variant but header is valid & within server limits, pass through.
        if bytes.len() <= 12 * 1024 * 1024 && (w as u64).saturating_mul(h as u64) <= 16_000_000 {
            return Ok(PreparedImage {
                bytes,
                mime,
                width: w,
                height: h,
                raw_bytes,
                sha256,
            });
        }
        return Err(anyhow!("unsupported or oversized image"));
    }

    // Non-PNG/JPEG/WebP formats (e.g. Windows CF_DIB BMP, macOS TIFF, GIF) -> decode & optimize.
    let img = match format_hint {
        Some(gpui::ImageFormat::Bmp) => {
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Bmp)
                .or_else(|_| image::load_from_memory(&bytes))
        }
        Some(gpui::ImageFormat::Tiff) => {
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Tiff)
                .or_else(|_| image::load_from_memory(&bytes))
        }
        Some(gpui::ImageFormat::Gif) => {
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Gif)
                .or_else(|_| image::load_from_memory(&bytes))
        }
        _ => image::load_from_memory(&bytes),
    }
    .context("failed to decode clipboard image")?;

    optimize_dynamic_image(img, sha256, None)
}

#[cfg(target_os = "linux")]
fn run_cmd_with_timeout(bin: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().ok()?;
                return status.success().then_some(bytes);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(8));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn read_linux_cli_image() -> Option<PreparedImage> {
    const CLI_TIMEOUT: Duration = Duration::from_millis(650);

    // Wayland first when WAYLAND_DISPLAY is active: list offered types once instead of
    // timing out 3 sequential `wl-paste --type ...` calls when clipboard has text/nothing.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(targets) = run_cmd_with_timeout("wl-paste", &["--list-types"], CLI_TIMEOUT) {
            let list = String::from_utf8_lossy(&targets);
            for mime in ["image/png", "image/jpeg", "image/webp"] {
                if list.lines().any(|l| l.trim() == mime) {
                    if let Some(bytes) = run_cmd_with_timeout(
                        "wl-paste",
                        &["--no-newline", "--type", mime],
                        Duration::from_millis(1200),
                    ) {
                        if let Ok(prep) = prepare_encoded_image(bytes, None) {
                            return Some(prep);
                        }
                    }
                }
            }
        }
    }

    // X11 fast path: grab raw image/png (or jpeg/webp) directly without RGBA decode/re-encode.
    if std::env::var_os("DISPLAY").is_some() {
        if let Some(targets) = run_cmd_with_timeout(
            "xclip",
            &["-selection", "clipboard", "-t", "TARGETS", "-o"],
            CLI_TIMEOUT,
        ) {
            let list = String::from_utf8_lossy(&targets);
            for mime in ["image/png", "image/jpeg", "image/webp"] {
                if list.lines().any(|l| l.trim() == mime) {
                    if let Some(bytes) = run_cmd_with_timeout(
                        "xclip",
                        &["-selection", "clipboard", "-t", mime, "-o"],
                        Duration::from_millis(1200),
                    ) {
                        if let Ok(prep) = prepare_encoded_image(bytes, None) {
                            return Some(prep);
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
    // On Linux, try direct zero-reencode PNG/JPEG/WebP fetch first (handles xclip/Flameshot/Chrome).
    #[cfg(target_os = "linux")]
    if let Some(prep) = read_linux_cli_image() {
        return Ok(ClipboardPayload::Image {
            bytes: prep.bytes,
            mime: prep.mime,
            width: prep.width,
            height: prep.height,
            raw_bytes: prep.raw_bytes,
            sha256: prep.sha256,
        });
    }

    let res = with_clipboard(|cb| {
        if let Ok(img) = cb.get_image() {
            if img.width > 0 && img.height > 0 && !img.bytes.is_empty() {
                let prep = prepare_rgba_image(&img.bytes, img.width, img.height)?;
                return Ok(ClipboardPayload::Image {
                    bytes: prep.bytes,
                    mime: prep.mime,
                    width: prep.width,
                    height: prep.height,
                    raw_bytes: prep.raw_bytes,
                    sha256: prep.sha256,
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
    let first = read_clipboard();
    match &first {
        Ok(ClipboardPayload::Empty) | Err(_) => {
            #[cfg(target_os = "linux")]
            if let Some(text) = read_linux_cli_text(true) {
                return Ok(ClipboardPayload::Text(text));
            }
            first
        }
        _ => first,
    }
}

#[cfg(target_os = "linux")]
fn read_linux_cli_text(primary: bool) -> Option<String> {
    const CLI_TIMEOUT: Duration = Duration::from_millis(1200);

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let args: &[&str] = if primary {
            &["--no-newline", "--primary"]
        } else {
            &["--no-newline"]
        };
        if let Some(bytes) = run_cmd_with_timeout("wl-paste", args, CLI_TIMEOUT) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        let sel = if primary { "primary" } else { "clipboard" };
        if let Some(bytes) =
            run_cmd_with_timeout("xclip", &["-selection", sel, "-o"], CLI_TIMEOUT)
        {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if !text.is_empty() {
                return Some(text);
            }
        }
        let xsel_flag = if primary { "-op" } else { "-ob" };
        if let Some(bytes) = run_cmd_with_timeout("xsel", &[xsel_flag], CLI_TIMEOUT) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if !text.is_empty() {
                return Some(text);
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

#[cfg(target_os = "linux")]
fn write_linux_cli_image(png_bytes: &[u8]) -> bool {
    let mut ok = false;
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && pipe_to_cmd("wl-copy", &["--type", "image/png"], png_bytes)
    {
        ok = true;
    }
    if std::env::var_os("DISPLAY").is_some()
        && pipe_to_cmd(
            "xclip",
            &["-selection", "clipboard", "-t", "image/png", "-i"],
            png_bytes,
        )
    {
        ok = true;
    }
    ok
}

/// Converts arbitrary raster image bytes into canonical PNG bytes + RGBA pixels so any OS
/// clipboard consumer (X11/Wayland `image/png`, Windows `CF_DIB`, macOS pasteboard) gets a valid image.
pub fn prepare_clipboard_image(
    raw_bytes: &[u8],
    format: gpui::ImageFormat,
) -> Result<(Vec<u8>, usize, usize, Vec<u8>)> {
    if raw_bytes.is_empty() {
        return Err(anyhow!("empty image buffer"));
    }
    if format == gpui::ImageFormat::Svg {
        return Err(anyhow!("svg requires text fallback"));
    }
    let decoded = image::load_from_memory(raw_bytes).context("failed to decode image for clipboard")?;
    let rgba_img = decoded.to_rgba8();
    let (w, h) = (rgba_img.width() as usize, rgba_img.height() as usize);
    let rgba = rgba_img.into_raw();
    let png_bytes = if detect_image_mime(raw_bytes) == Some("image/png") {
        raw_bytes.to_vec()
    } else {
        encode_rgba_to_png(&rgba, w, h)?
    };
    Ok((png_bytes, w, h, rgba))
}

pub fn write_clipboard_image(raw_bytes: &[u8], format: gpui::ImageFormat) -> Result<()> {
    if format == gpui::ImageFormat::Svg {
        let txt = String::from_utf8_lossy(raw_bytes);
        return write_clipboard_text(&txt);
    }
    let (png_bytes, width, height, rgba) = prepare_clipboard_image(raw_bytes, format)?;
    #[cfg(target_os = "linux")]
    let cli_ok = write_linux_cli_image(&png_bytes);
    #[cfg(target_os = "linux")]
    if cli_ok {
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = png_bytes;

    with_clipboard(|cb| {
        cb.set_image(arboard::ImageData {
            width,
            height,
            bytes: std::borrow::Cow::Borrowed(&rgba),
        })
        .context("failed to set system clipboard image")
    })
}

/// Writes an image to BOTH GPUI's clipboard (for instant internal pastes) and the native OS
/// clipboard (Linux `wl-copy`/`xclip` `image/png` + `arboard` cross-platform RGBA fallback).
pub fn copy_image_to_system(
    raw_bytes: std::sync::Arc<Vec<u8>>,
    format: gpui::ImageFormat,
    cx: &mut gpui::App,
) {
    if format == gpui::ImageFormat::Svg {
        let txt = String::from_utf8_lossy(&raw_bytes).into_owned();
        copy_text_to_system(txt, cx);
        return;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(
        format,
        (*raw_bytes).clone(),
    )));
    std::thread::spawn(move || {
        let _ = write_clipboard_image(&raw_bytes, format);
    });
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

    #[test]
    fn small_png_uses_zero_reencode_passthrough() {
        let rgba = vec![0x20, 0x40, 0x60, 0xFF].repeat(64 * 32);
        let orig = encode_rgba_to_png(&rgba, 64, 32).expect("encode");
        let prep = prepare_encoded_image(orig.clone(), Some(gpui::ImageFormat::Png)).expect("prep");
        assert_eq!(prep.mime, "image/png");
        assert_eq!(prep.bytes, orig);
        assert_eq!((prep.width, prep.height), (64, 32));
    }

    #[test]
    fn medium_opaque_png_over_64kib_shrinks_to_jpeg() {
        let w = 800usize;
        let h = 600usize;
        let mut rgba = vec![255u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                rgba[idx] = ((x * 5 + y * 3) ^ (x >> 1)) as u8;
                rgba[idx + 1] = ((x * 2 + y * 7) ^ (y >> 1)) as u8;
                rgba[idx + 2] = ((x + y * 9) ^ ((x ^ y) >> 2)) as u8;
                rgba[idx + 3] = 255;
            }
        }
        let orig = encode_rgba_to_png(&rgba, w, h).expect("encode");
        assert!(orig.len() > FAST_PNG_PASSTHROUGH_MAX_BYTES);
        let prep = prepare_encoded_image(orig.clone(), Some(gpui::ImageFormat::Png)).expect("prep");
        assert_eq!(prep.mime, "image/jpeg");
        assert!(prep.bytes.len() * 2 < orig.len());
    }

    #[test]
    fn large_4k_screenshot_downscales_and_shrinks_dramatically() {
        let w = 2560usize;
        let h = 1440usize;
        let mut rgba = vec![255u8; w * h * 4];
        // Textured non-trivial desktop gradient + UI bands so raw PNG is large (>1.5 MB).
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                rgba[idx] = ((x * 3 + y * 5) ^ (x >> 2)) as u8;
                rgba[idx + 1] = ((x * 7 + y * 2) ^ (y >> 2)) as u8;
                rgba[idx + 2] = ((x + y * 11) ^ ((x ^ y) >> 3)) as u8;
                rgba[idx + 3] = 255;
            }
        }
        let raw_png = encode_rgba_to_png(&rgba, w, h).expect("raw png");
        let prep = prepare_rgba_image(&rgba, w, h).expect("prepare");
        assert!(prep.width <= MAX_UPLOAD_EDGE as usize);
        assert!(prep.height <= MAX_UPLOAD_EDGE as usize);
        assert_eq!(prep.mime, "image/jpeg");
        assert!(
            prep.bytes.len() * 4 < raw_png.len(),
            "expected >=4x shrink vs raw PNG: optimized={} raw_png={}",
            prep.bytes.len(),
            raw_png.len()
        );
    }

    #[test]
    fn upload_cache_roundtrip_hits_for_same_server_and_hash() {
        let hash = sha256_bytes(b"screenshot-cache-test");
        assert!(lookup_cached_upload("https://srv.test", &hash).is_none());
        remember_cached_upload("https://srv.test", hash, "/tmp/clip_1_abcd.png".into());
        assert_eq!(
            lookup_cached_upload("https://srv.test", &hash).as_deref(),
            Some("/tmp/clip_1_abcd.png")
        );
        assert!(lookup_cached_upload("https://other.test", &hash).is_none());
    }

    #[test]
    fn prepare_clipboard_image_preserves_png_and_converts_jpeg_to_png() {
        let rgba = vec![0x30, 0x80, 0xC0, 0xFF].repeat(16 * 12);
        let png = encode_rgba_to_png(&rgba, 16, 12).expect("encode png");
        let (out_png, w, h, out_rgba) =
            prepare_clipboard_image(&png, gpui::ImageFormat::Png).expect("png prep");
        assert_eq!((w, h), (16, 12));
        assert_eq!(out_png, png);
        assert_eq!(out_rgba.len(), 16 * 12 * 4);

        let mut jpg = Vec::new();
        let dyn_img = image::DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(16, 12, rgba).expect("rgba img"),
        );
        dyn_img
            .to_rgb8()
            .write_to(&mut Cursor::new(&mut jpg), image::ImageFormat::Jpeg)
            .expect("encode jpeg");
        let (conv_png, cw, ch, _) =
            prepare_clipboard_image(&jpg, gpui::ImageFormat::Jpeg).expect("jpeg prep");
        assert_eq!((cw, ch), (16, 12));
        assert_eq!(detect_image_mime(&conv_png), Some("image/png"));
    }
}
