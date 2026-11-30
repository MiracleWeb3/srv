use anyhow::{anyhow, Context, Result};
use std::io::Cursor;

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

/// Reads the OS clipboard via `arboard`, preferring image data first (for instant
/// screenshot pasting into remote AI agents) and falling back to UTF-8 text.
pub fn read_clipboard() -> Result<ClipboardPayload> {
    let mut cb = arboard::Clipboard::new().context("failed to open system clipboard")?;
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
}

pub fn write_clipboard_text(text: &str) -> Result<()> {
    let mut cb = arboard::Clipboard::new().context("failed to open system clipboard")?;
    cb.set_text(text.to_string())
        .context("failed to set system clipboard text")?;
    Ok(())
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
