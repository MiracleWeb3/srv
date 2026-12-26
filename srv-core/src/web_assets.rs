//! Zero-Disk-IO Embedded Web UI Asset Server with Lazy Gzip & ETag 304 Cache.
//!
//! Compile-time embeds every asset from `../internal/web/assets/`:
//! - Zero runtime filesystem reads.
//! - Per-asset lazy `OnceLock` gzip + SHA-256 ETag cache: unused assets occupy **0 heap bytes**.
//! - Zero-copy `Bytes::from_static` / `Bytes::clone` (O(1) refcount bump) and `If-None-Match` 304.

use bytes::Bytes;
use flate2::write::GzEncoder;
use flate2::Compression;
use http::{header, Response, StatusCode};
use http_body_util::Full;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::OnceLock;

pub struct CachedAsset {
    pub raw: &'static [u8],
    pub gz: Option<Bytes>,
    pub etag: String,
    pub content_type: &'static str,
    pub cacheable: bool,
}

macro_rules! embedded_assets {
    ($($name:literal => ($path:literal, $ct:literal, $cacheable:expr, $compress:expr)),* $(,)?) => {
        pub fn get_asset(name: &str) -> Option<&'static CachedAsset> {
            match name {
                $(
                    $name => {
                        static CELL: OnceLock<CachedAsset> = OnceLock::new();
                        Some(CELL.get_or_init(|| {
                            let raw: &'static [u8] = include_bytes!($path);
                            build_cached_asset(raw, $ct, $cacheable, $compress)
                        }))
                    }
                )*
                _ => None,
            }
        }
    };
}

fn build_cached_asset(
    raw: &'static [u8],
    content_type: &'static str,
    cacheable: bool,
    compress: bool,
) -> CachedAsset {
    let sum = Sha256::digest(raw);
    let etag = format!("\"{}\"", hex::encode(&sum[..8]));
    let gz = if compress && raw.len() >= 512 {
        let mut enc = GzEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::best());
        if enc.write_all(raw).is_ok() {
            if let Ok(done) = enc.finish() {
                if done.len() < raw.len() {
                    Some(Bytes::from(done))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    CachedAsset {
        raw,
        gz,
        etag,
        content_type,
        cacheable,
    }
}

embedded_assets! {
    "index.html" => ("../../internal/web/assets/index.html", "text/html; charset=utf-8", false, true),
    "login.html" => ("../../internal/web/assets/login.html", "text/html; charset=utf-8", false, true),
    "join.html" => ("../../internal/web/assets/join.html", "text/html; charset=utf-8", false, true),
    "join.js" => ("../../internal/web/assets/join.js", "text/javascript; charset=utf-8", true, true),
    "login.js" => ("../../internal/web/assets/login.js", "text/javascript; charset=utf-8", true, true),
    "viewport.js" => ("../../internal/web/assets/viewport.js", "text/javascript; charset=utf-8", true, true),
    "style.css" => ("../../internal/web/assets/style.css", "text/css; charset=utf-8", true, true),
    "app.js" => ("../../internal/web/assets/app.js", "text/javascript; charset=utf-8", true, true),
    "access.js" => ("../../internal/web/assets/access.js", "text/javascript; charset=utf-8", true, true),
    "reader.js" => ("../../internal/web/assets/reader.js", "text/javascript; charset=utf-8", true, true),
    "ui.js" => ("../../internal/web/assets/ui.js", "text/javascript; charset=utf-8", true, true),
    "controls.js" => ("../../internal/web/assets/controls.js", "text/javascript; charset=utf-8", true, true),
    "composer.js" => ("../../internal/web/assets/composer.js", "text/javascript; charset=utf-8", true, true),
    "outbox.js" => ("../../internal/web/assets/outbox.js", "text/javascript; charset=utf-8", true, true),
    "geometry.js" => ("../../internal/web/assets/geometry.js", "text/javascript; charset=utf-8", true, true),
    "panel.js" => ("../../internal/web/assets/panel.js", "text/javascript; charset=utf-8", true, true),
    "files.js" => ("../../internal/web/assets/files.js", "text/javascript; charset=utf-8", true, true),
    "onboard.js" => ("../../internal/web/assets/onboard.js", "text/javascript; charset=utf-8", true, true),
    "manifest.json" => ("../../internal/web/assets/manifest.json", "application/manifest+json", true, true),
    "sw.js" => ("../../internal/web/assets/sw.js", "text/javascript; charset=utf-8", true, true),
    "icon.svg" => ("../../internal/web/assets/icon.svg", "image/svg+xml", true, true),
    "icon-192.png" => ("../../internal/web/assets/icon-192.png", "image/png", true, false),
    "icon-512.png" => ("../../internal/web/assets/icon-512.png", "image/png", true, false),
    "vendor/xterm.css" => ("../../internal/web/assets/vendor/xterm.css", "text/css; charset=utf-8", true, true),
    "vendor/xterm.js" => ("../../internal/web/assets/vendor/xterm.js", "text/javascript; charset=utf-8", true, true),
    "vendor/addon-web-links.js" => ("../../internal/web/assets/vendor/addon-web-links.js", "text/javascript; charset=utf-8", true, true),
}

#[inline]
pub fn etag_matches(header_val: &str, etag: &str) -> bool {
    if header_val.is_empty() {
        return false;
    }
    for part in header_val.split(',') {
        let p = part.trim().trim_start_matches("W/");
        if p == "*" || p == etag {
            return true;
        }
    }
    false
}

/// Serves an embedded asset with gzip pre-compression, `Vary: Accept-Encoding`, and `304 Not Modified`.
pub fn serve_asset(
    name: &str,
    accept_encoding: &str,
    if_none_match: &str,
) -> Option<Response<Full<Bytes>>> {
    let entry = get_asset(name)?;
    if entry.cacheable && etag_matches(if_none_match, &entry.etag) {
        return Some(
            Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::CONTENT_TYPE, entry.content_type)
                .header(header::VARY, "Accept-Encoding")
                .header(header::CACHE_CONTROL, "private, no-cache")
                .header(header::ETAG, entry.etag.as_str())
                .body(Full::new(Bytes::new()))
                .unwrap(),
        );
    }

    let mut b = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, entry.content_type)
        .header(header::VARY, "Accept-Encoding");
    if entry.cacheable {
        b = b
            .header(header::CACHE_CONTROL, "private, no-cache")
            .header(header::ETAG, entry.etag.as_str());
    } else {
        b = b.header(header::CACHE_CONTROL, "no-store");
    }

    let body = if accept_encoding.contains("gzip") {
        if let Some(gz) = &entry.gz {
            b = b.header(header::CONTENT_ENCODING, "gzip");
            gz.clone()
        } else {
            Bytes::from_static(entry.raw)
        }
    } else {
        Bytes::from_static(entry.raw)
    };
    Some(b.body(Full::new(body)).unwrap())
}

/// Naive uncached asset compression (re-compressing raw bytes per request) used by `perf_proof`.
pub fn compress_asset_naive(raw: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::default());
    let _ = enc.write_all(raw);
    enc.finish().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_serve_gzip_and_etag_304() {
        let resp = serve_asset("join.html", "gzip, br", "").unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get(header::CONTENT_ENCODING).unwrap(), "gzip");

        let xterm = serve_asset("vendor/xterm.js", "gzip", "").unwrap();
        assert_eq!(xterm.status(), StatusCode::OK);
        let etag = xterm.headers().get(header::ETAG).unwrap().to_str().unwrap();

        let not_mod = serve_asset("vendor/xterm.js", "gzip", etag).unwrap();
        assert_eq!(not_mod.status(), StatusCode::NOT_MODIFIED);
    }
}
