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
    "index.html" => ("../../web-assets/index.html", "text/html; charset=utf-8", false, true),
    "login.html" => ("../../web-assets/login.html", "text/html; charset=utf-8", false, true),
    "join.html" => ("../../web-assets/join.html", "text/html; charset=utf-8", false, true),
    "join.js" => ("../../web-assets/join.js", "text/javascript; charset=utf-8", true, true),
    "login.js" => ("../../web-assets/login.js", "text/javascript; charset=utf-8", true, true),
    "viewport.js" => ("../../web-assets/viewport.js", "text/javascript; charset=utf-8", true, true),
    "perf_core.js" => ("../../web-assets/perf_core.js", "text/javascript; charset=utf-8", true, true),
    "style.css" => ("../../web-assets/style.css", "text/css; charset=utf-8", true, true),
    "app.js" => ("../../web-assets/app.js", "text/javascript; charset=utf-8", true, true),
    "access.js" => ("../../web-assets/access.js", "text/javascript; charset=utf-8", true, true),
    "reader.js" => ("../../web-assets/reader.js", "text/javascript; charset=utf-8", true, true),
    "ui.js" => ("../../web-assets/ui.js", "text/javascript; charset=utf-8", true, true),
    "controls.js" => ("../../web-assets/controls.js", "text/javascript; charset=utf-8", true, true),
    "composer.js" => ("../../web-assets/composer.js", "text/javascript; charset=utf-8", true, true),
    "outbox.js" => ("../../web-assets/outbox.js", "text/javascript; charset=utf-8", true, true),
    "geometry.js" => ("../../web-assets/geometry.js", "text/javascript; charset=utf-8", true, true),
    "panel.js" => ("../../web-assets/panel.js", "text/javascript; charset=utf-8", true, true),
    "files.js" => ("../../web-assets/files.js", "text/javascript; charset=utf-8", true, true),
    "onboard.js" => ("../../web-assets/onboard.js", "text/javascript; charset=utf-8", true, true),
    "manifest.json" => ("../../web-assets/manifest.json", "application/manifest+json", true, true),
    "sw.js" => ("../../web-assets/sw.js", "text/javascript; charset=utf-8", true, true),
    "icon.svg" => ("../../web-assets/icon.svg", "image/svg+xml", true, true),
    "icon-192.png" => ("../../web-assets/icon-192.png", "image/png", true, false),
    "icon-512.png" => ("../../web-assets/icon-512.png", "image/png", true, false),
    "vendor/xterm.css" => ("../../web-assets/vendor/xterm.css", "text/css; charset=utf-8", true, true),
    "vendor/xterm.js" => ("../../web-assets/vendor/xterm.js", "text/javascript; charset=utf-8", true, true),
    "vendor/addon-web-links.js" => ("../../web-assets/vendor/addon-web-links.js", "text/javascript; charset=utf-8", true, true),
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

/// Deterministic 12-hex content hash across all embedded Web UI assets so browsers, PWAs,
/// and long-lived mobile tabs immediately bust stale CSS/JS caches after any server update.
pub fn assets_bundle_version() -> &'static str {
    static VER: OnceLock<String> = OnceLock::new();
    VER.get_or_init(|| {
        let mut hasher = Sha256::new();
        for name in [
            "index.html",
            "join.html",
            "join.js",
            "style.css",
            "perf_core.js",
            "app.js",
            "ui.js",
            "controls.js",
            "composer.js",
            "files.js",
            "access.js",
            "reader.js",
            "viewport.js",
            "outbox.js",
            "geometry.js",
            "panel.js",
            "onboard.js",
        ] {
            if let Some(a) = get_asset(name) {
                hasher.update(name.as_bytes());
                hasher.update(b":");
                hasher.update(a.raw);
            }
        }
        hex::encode(&hasher.finalize()[..6])
    })
}

fn versioned_index_html() -> (&'static [u8], Option<&'static Bytes>) {
    struct VersionedIndex {
        raw: Vec<u8>,
        gz: Option<Bytes>,
    }
    static IDX: OnceLock<VersionedIndex> = OnceLock::new();
    let v = IDX.get_or_init(|| {
        let ver = assets_bundle_version();
        let src = std::str::from_utf8(get_asset("index.html").map(|a| a.raw).unwrap_or(b""))
            .unwrap_or("");
        let mut out = src.replace(
            "href=\"style.css\"",
            &format!("href=\"style.css?v={ver}\""),
        );
        for js in [
            "viewport.js",
            "perf_core.js",
            "reader.js",
            "ui.js",
            "controls.js",
            "composer.js",
            "outbox.js",
            "geometry.js",
            "panel.js",
            "files.js",
            "onboard.js",
            "access.js",
            "app.js",
        ] {
            out = out.replace(
                &format!("src=\"{js}\""),
                &format!("src=\"{js}?v={ver}\""),
            );
        }
        out = out.replace(
            "</head>",
            &format!("<meta name=\"srv-assets\" content=\"{ver}\">\n</head>"),
        );
        let raw = out.into_bytes();
        let mut enc = GzEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::best());
        let gz = if enc.write_all(&raw).is_ok() {
            enc.finish()
                .ok()
                .filter(|done| done.len() < raw.len())
                .map(Bytes::from)
        } else {
            None
        };
        VersionedIndex { raw, gz }
    });
    (&v.raw, v.gz.as_ref())
}

fn versioned_join_html() -> (&'static [u8], Option<&'static Bytes>) {
    struct VersionedJoin {
        raw: Vec<u8>,
        gz: Option<Bytes>,
    }
    static JOIN: OnceLock<VersionedJoin> = OnceLock::new();
    let v = JOIN.get_or_init(|| {
        let ver = assets_bundle_version();
        let src = std::str::from_utf8(get_asset("join.html").map(|a| a.raw).unwrap_or(b""))
            .unwrap_or("");
        let out = src
            .replace(
                "href=\"/join/style.css\"",
                &format!("href=\"/join/style.css?v={ver}\""),
            )
            .replace(
                "src=\"/join/viewport.js\"",
                &format!("src=\"/join/viewport.js?v={ver}\""),
            )
            .replace(
                "src=\"/join/join.js\"",
                &format!("src=\"/join/join.js?v={ver}\""),
            );
        let raw = out.into_bytes();
        let mut enc = GzEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::best());
        let gz = if enc.write_all(&raw).is_ok() {
            enc.finish()
                .ok()
                .filter(|done| done.len() < raw.len())
                .map(Bytes::from)
        } else {
            None
        };
        VersionedJoin { raw, gz }
    });
    (&v.raw, v.gz.as_ref())
}

/// Serves an embedded asset with gzip pre-compression, `Vary: Accept-Encoding`, `X-Srv-Assets`,
/// and `304 Not Modified`.
pub fn serve_asset(
    name: &str,
    accept_encoding: &str,
    if_none_match: &str,
) -> Option<Response<Full<Bytes>>> {
    let entry = get_asset(name)?;
    let bundle_ver = assets_bundle_version();
    if entry.cacheable && etag_matches(if_none_match, &entry.etag) {
        return Some(
            Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::CONTENT_TYPE, entry.content_type)
                .header(header::VARY, "Accept-Encoding")
                .header(header::CACHE_CONTROL, "private, no-cache")
                .header(header::ETAG, entry.etag.as_str())
                .header("x-srv-assets", bundle_ver)
                .body(Full::new(Bytes::new()))
                .unwrap(),
        );
    }

    let mut b = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, entry.content_type)
        .header(header::VARY, "Accept-Encoding")
        .header("x-srv-assets", bundle_ver);
    if entry.cacheable {
        b = b
            .header(header::CACHE_CONTROL, "private, no-cache")
            .header(header::ETAG, entry.etag.as_str());
    } else {
        b = b.header(header::CACHE_CONTROL, "no-store");
    }

    let body = if name == "index.html" {
        let (raw, gz) = versioned_index_html();
        if accept_encoding.contains("gzip") {
            if let Some(gz_bytes) = gz {
                b = b.header(header::CONTENT_ENCODING, "gzip");
                gz_bytes.clone()
            } else {
                Bytes::from_static(raw)
            }
        } else {
            Bytes::from_static(raw)
        }
    } else if name == "join.html" {
        let (raw, gz) = versioned_join_html();
        if accept_encoding.contains("gzip") {
            if let Some(gz_bytes) = gz {
                b = b.header(header::CONTENT_ENCODING, "gzip");
                gz_bytes.clone()
            } else {
                Bytes::from_static(raw)
            }
        } else {
            Bytes::from_static(raw)
        }
    } else if accept_encoding.contains("gzip") {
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
        assert_eq!(
            not_mod.headers().get("x-srv-assets").unwrap().to_str().unwrap(),
            assets_bundle_version()
        );

        let idx = serve_asset("index.html", "", "").unwrap();
        assert_eq!(idx.status(), StatusCode::OK);
        let ver = assets_bundle_version();
        let html = std::str::from_utf8(versioned_index_html().0).unwrap_or("");
        let perf = serve_asset("perf_core.js", "gzip", "").unwrap();
        assert_eq!(perf.status(), StatusCode::OK);
        assert!(html.contains(&format!("href=\"style.css?v={ver}\"")));
        assert!(html.contains(&format!("src=\"perf_core.js?v={ver}\"")));
        assert!(html.contains(&format!("src=\"app.js?v={ver}\"")));
        assert!(html.contains(&format!("<meta name=\"srv-assets\" content=\"{ver}\">")));
    }
}
