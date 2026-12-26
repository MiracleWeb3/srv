//! Zero-Dependency Pure-Rust RFC 6455 WebSocket Server Framer & Incremental Screen Diff Encoder.
//!
//! Powers live `/api/events` (in `gateway.rs`) and `/api/sessions/{id}/stream` (in `pty_worker.rs`)
//! with **zero external WebSocket crates** (0 extra binary bloat, 0 extra RSS):
//! - Minimal 45-line RFC 3174 SHA-1 for `Sec-WebSocket-Accept` handshake.
//! - Fast 64-bit word-at-a-time RFC 6455 XOR unmasking for incoming client frames.
//! - Incremental `VtScreen` dirty-row JSON frame encoder (`encode_dirty_screen_frame`) sending
//!   only mutated rows (`{ "seq", "cols", "rows", "cursor", "diffs": [...] }`) instead of
//!   re-encoding all 40 rows on every keystroke.

use crate::vt_ring::{DirtyRowSpan, VtScreen};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bytes::Bytes;
use http::{header, Request, Response, StatusCode};
use http_body_util::Full;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const WS_GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Compact pure-Rust RFC 3174 SHA-1 (used strictly for RFC 6455 `Sec-WebSocket-Accept`).
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// Computes RFC 6455 `Sec-WebSocket-Accept` from `Sec-WebSocket-Key`.
pub fn websocket_accept_key(client_key: &str) -> String {
    let mut buf = Vec::with_capacity(client_key.len() + WS_GUID.len());
    buf.extend_from_slice(client_key.trim().as_bytes());
    buf.extend_from_slice(WS_GUID);
    STANDARD.encode(sha1_digest(&buf))
}

/// Builds an HTTP `101 Switching Protocols` response for a valid RFC 6455 upgrade request.
pub fn build_ws_upgrade_response<B>(req: &Request<B>) -> Option<Response<Full<Bytes>>> {
    let key = req
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())?;
    let accept = websocket_accept_key(key);
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header("sec-websocket-accept", accept)
        .body(Full::new(Bytes::new()))
        .ok()
}

/// Word-at-a-time 64-bit XOR unmasking for RFC 6455 masked client frames.
#[inline]
pub fn unmask_in_place(payload: &mut [u8], mask: [u8; 4]) {
    let m32 = u32::from_ne_bytes(mask);
    let m64 = ((m32 as u64) << 32) | (m32 as u64);
    let mut chunks = payload.chunks_exact_mut(8);
    for c in &mut chunks {
        let v = u64::from_ne_bytes(c.try_into().unwrap()) ^ m64;
        c.copy_from_slice(&v.to_ne_bytes());
    }
    for (idx, b) in chunks.into_remainder().iter_mut().enumerate() {
        *b ^= mask[idx & 3];
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

/// Writes an unmasked server-to-client RFC 6455 WebSocket frame.
pub async fn write_ws_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    opcode: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut hdr = [0u8; 10];
    hdr[0] = 0x80 | (opcode & 0x0f); // FIN=1
    let hdr_len = if payload.len() <= 125 {
        hdr[1] = payload.len() as u8;
        2
    } else if payload.len() <= 65535 {
        hdr[1] = 126;
        let len_b = (payload.len() as u16).to_be_bytes();
        hdr[2] = len_b[0];
        hdr[3] = len_b[1];
        4
    } else {
        hdr[1] = 127;
        let len_b = (payload.len() as u64).to_be_bytes();
        hdr[2..10].copy_from_slice(&len_b);
        10
    };
    writer.write_all(&hdr[..hdr_len]).await?;
    if !payload.is_empty() {
        writer.write_all(payload).await?;
    }
    writer.flush().await
}

pub async fn write_ws_text<W: AsyncWrite + Unpin>(writer: &mut W, text: &[u8]) -> std::io::Result<()> {
    write_ws_frame(writer, 0x01, text).await
}

pub async fn write_ws_pong<W: AsyncWrite + Unpin>(writer: &mut W, data: &[u8]) -> std::io::Result<()> {
    write_ws_frame(writer, 0x0a, data).await
}

pub async fn write_ws_close<W: AsyncWrite + Unpin>(writer: &mut W, code: u16, reason: &str) -> std::io::Result<()> {
    let mut payload = Vec::with_capacity(2 + reason.len());
    payload.extend_from_slice(&code.to_be_bytes());
    payload.extend_from_slice(reason.as_bytes());
    write_ws_frame(writer, 0x08, &payload).await
}

/// Reads a single RFC 6455 WebSocket frame (with bounded `max_payload` DoS protection).
pub async fn read_ws_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_payload: usize,
) -> std::io::Result<WsMessage> {
    let mut hdr = [0u8; 2];
    reader.read_exact(&mut hdr).await?;
    let opcode = hdr[0] & 0x0f;
    let masked = (hdr[1] & 0x80) != 0;
    let len7 = (hdr[1] & 0x7f) as u64;
    let payload_len = match len7 {
        0..=125 => len7 as usize,
        126 => {
            let mut b = [0u8; 2];
            reader.read_exact(&mut b).await?;
            u16::from_be_bytes(b) as usize
        }
        _ => {
            let mut b = [0u8; 8];
            reader.read_exact(&mut b).await?;
            let n = u64::from_be_bytes(b);
            if n > max_payload as u64 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "websocket frame exceeds max_payload",
                ));
            }
            n as usize
        }
    };
    if payload_len > max_payload {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "websocket frame exceeds max_payload",
        ));
    }
    let mut mask = [0u8; 4];
    if masked {
        reader.read_exact(&mut mask).await?;
    }
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).await?;
        if masked {
            unmask_in_place(&mut payload, mask);
        }
    }
    Ok(match opcode {
        0x01 => WsMessage::Text(String::from_utf8_lossy(&payload).into_owned()),
        0x02 => WsMessage::Binary(payload),
        0x08 => WsMessage::Close,
        0x09 => WsMessage::Ping(payload),
        0x0a => WsMessage::Pong(payload),
        _ => WsMessage::Binary(payload),
    })
}

#[inline]
fn push_u64_ascii(out: &mut String, mut n: u64) {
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
    // SAFETY: `buf[i..20]` contains strictly ASCII digits `'0'..='9'`.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..20]) });
}

/// Zero-allocation incremental WebSocket screen-diff JSON encoder.
/// Encodes ONLY the dirty rows reported by `VtScreen::take_dirty_diff` into a caller-reused buffer
/// without `core::fmt::Formatter` dispatch overhead.
pub fn encode_dirty_screen_frame(
    vt: &VtScreen,
    diffs: &[DirtyRowSpan],
    seq: u64,
    exited: bool,
    out: &mut String,
) {
    out.clear();
    let (cx, cy) = vt.cursor();
    out.push_str("{\"seq\":");
    push_u64_ascii(out, seq);
    out.push_str(",\"cols\":");
    push_u64_ascii(out, vt.cols() as u64);
    out.push_str(",\"rows\":");
    push_u64_ascii(out, vt.rows() as u64);
    out.push_str(",\"cx\":");
    push_u64_ascii(out, cx as u64);
    out.push_str(",\"cy\":");
    push_u64_ascii(out, cy as u64);
    out.push_str(if exited {
        ",\"exited\":true,\"patch\":["
    } else {
        ",\"exited\":false,\"patch\":["
    });
    for (idx, span) in diffs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"r\":");
        push_u64_ascii(out, span.row as u64);
        out.push_str(",\"l\":");
        push_u64_ascii(out, span.left as u64);
        out.push_str(",\"t\":\"");
        let row = vt.row_cells(span.row as usize);
        let lo = (span.left as usize).min(row.len());
        let hi = (span.right as usize).min(row.len());
        for c in &row[lo..hi] {
            match c.ch {
                0x22 => out.push_str("\\\""),
                0x5c => out.push_str("\\\\"),
                0x20..=0x7e => out.push(c.ch as u8 as char),
                cp => {
                    if let Some(ch) = char::from_u32(cp) {
                        if ch.is_control() {
                            out.push(' ');
                        } else {
                            out.push(ch);
                        }
                    }
                }
            }
        }
        out.push_str("\"}");
    }
    out.push_str("]}");
}

/// Naive full-screen JSON frame encoder (renders and JSON-serializes ALL rows every frame) for `perf_proof`.
pub fn encode_full_screen_frame_naive(vt: &VtScreen, seq: u64, exited: bool) -> String {
    let lines = vt.render_sgr_lines_alloc();
    let (cx, cy) = vt.cursor();
    serde_json::to_string(&serde_json::json!({
        "seq": seq,
        "cols": vt.cols(),
        "rows": vt.rows(),
        "cx": cx,
        "cy": cy,
        "exited": exited,
        "lines": lines,
    }))
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        // RFC 6455 Section 1.3 official test vector!
        let accept = websocket_accept_key("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[tokio::test]
    async fn ws_frame_roundtrip_mask_unmask_and_incremental_screen_encode() {
        let (mut client, mut server) = tokio::io::duplex(4096);
        // Send a masked client text frame
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        let mut body = b"hello pure-rust ws frame!".to_vec();
        unmask_in_place(&mut body, mask);
        let mut raw = vec![0x81, 0x80 | (body.len() as u8)];
        raw.extend_from_slice(&mask);
        raw.extend_from_slice(&body);
        client.write_all(&raw).await.unwrap();

        let msg = read_ws_frame(&mut server, 65536).await.unwrap();
        assert_eq!(msg, WsMessage::Text("hello pure-rust ws frame!".into()));

        // Server writes unmasked text back
        write_ws_text(&mut server, b"{\"type\":\"pong\"}").await.unwrap();
        let reply = read_ws_frame(&mut client, 65536).await.unwrap();
        assert_eq!(reply, WsMessage::Text("{\"type\":\"pong\"}".into()));

        // Incremental screen diff encode
        let mut vt = VtScreen::new(80, 24, 128);
        let mut diffs = Vec::new();
        vt.feed(b"\x1b[2;5Hrust-ws");
        vt.take_dirty_diff(&mut diffs);
        let mut json = String::new();
        encode_dirty_screen_frame(&vt, &diffs, 7, false, &mut json);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["seq"], 7);
        assert_eq!(parsed["patch"][0]["r"], 1);
        assert_eq!(parsed["patch"][0]["l"], 4);
        assert_eq!(parsed["patch"][0]["t"], "rust-ws");
    }
}
