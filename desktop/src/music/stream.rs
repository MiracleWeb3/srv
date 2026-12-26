//! Pure-Rust ultra-fast audio streaming, lock-free SPSC ring buffer, shared HTTP/2 pool,
//! and 512 MiB disk LRU cache.
//!
//! Architecture:
//! - Single shared `OnceLock<reqwest::Client>` (HTTP/2 pooling + `tcp_nodelay`, 0 ms TLS setup reuse)
//! - Lock-free SPSC power-of-two ring buffer (`256 KiB`) with cache-line-aligned `AtomicUsize`
//!   head/tail + bulk `copy_from_slice` (<=2 `memcpy`s across wrap-around, 0 Mutex on hot path)
//! - Immutable `64 KiB` seekable probe prefix so Symphonia probes infinite Icecast/HTTP streams
//!   cleanly while keeping total RAM flat (~320 KiB) forever.

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::cell::UnsafeCell;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use tokio::runtime::Runtime;

const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
pub const PROBE_PREFIX_BYTES: usize = 64 * 1024;
/// Power-of-two lock-free ring capacity (256 KiB).
pub const LIVE_RING_CAP: usize = 256 * 1024;
const LIVE_RING_MASK: usize = LIVE_RING_CAP - 1;

/// Single shared HTTP/2 pooled client reused across music downloads, Spotify oEmbed, and radio.
pub fn shared_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("SRV-Desktop-Music/1.0 (Rust)")
            .connect_timeout(Duration::from_secs(10))
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

pub fn music_cache_dir() -> PathBuf {
    crate::config::default_config_dir().join("music-cache")
}

pub fn covers_cache_dir() -> PathBuf {
    music_cache_dir().join("covers")
}

pub fn music_state_path() -> PathBuf {
    crate::config::default_config_dir().join("music.json")
}

/// Sniffs raster image format from magic header bytes (handles extension-less YouTube/Spotify CDN URLs).
pub fn sniff_image_format(bytes: &[u8]) -> Option<gpui::ImageFormat> {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Some(gpui::ImageFormat::Png);
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(gpui::ImageFormat::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(gpui::ImageFormat::Webp);
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some(gpui::ImageFormat::Gif);
    }
    None
}

fn cover_ext(fmt: gpui::ImageFormat) -> &'static str {
    match fmt {
        gpui::ImageFormat::Png => "png",
        gpui::ImageFormat::Jpeg => "jpg",
        gpui::ImageFormat::Webp => "webp",
        gpui::ImageFormat::Gif => "gif",
        _ => "bin",
    }
}

/// Fetches (or loads from 32 MiB LRU disk cache) album cover art bytes + sniffed format.
/// Supports local file paths as well as HTTPS cover URLs (`i.ytimg.com`, `i.scdn.co`, `i1.sndcdn.com`).
pub async fn fetch_cover_art_bytes(cover_url: &str) -> Result<(gpui::ImageFormat, Vec<u8>)> {
    const MAX_COVER_BYTES: usize = 2 * 1024 * 1024;
    const MAX_COVERS_CACHE_BYTES: u64 = 32 * 1024 * 1024;

    let trimmed = cover_url.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("empty cover url"));
    }

    // Direct local image file support (used for offline art & deterministic visual QA).
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        let bytes = fs::read(trimmed).context("read local cover art")?;
        if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
            return Err(anyhow!("local cover art size out of bounds"));
        }
        let fmt = sniff_image_format(&bytes).ok_or_else(|| anyhow!("unsupported cover format"))?;
        return Ok((fmt, bytes));
    }

    let dir = covers_cache_dir();
    let hash = cache_key_for_url(trimmed);
    for (ext, fmt) in [
        ("jpg", gpui::ImageFormat::Jpeg),
        ("png", gpui::ImageFormat::Png),
        ("webp", gpui::ImageFormat::Webp),
        ("gif", gpui::ImageFormat::Gif),
    ] {
        let p = dir.join(format!("{hash}.{ext}"));
        if let Ok(bytes) = fs::read(&p) {
            if !bytes.is_empty() && bytes.len() <= MAX_COVER_BYTES {
                return Ok((fmt, bytes));
            }
        }
    }

    let resp = shared_http_client()
        .get(trimmed)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("fetch cover art")?;
    if !resp.status().is_success() {
        return Err(anyhow!("cover art HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.context("read cover art bytes")?.to_vec();
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
        return Err(anyhow!("cover art payload too large or empty"));
    }
    let fmt = sniff_image_format(&bytes).ok_or_else(|| anyhow!("unsupported cover art format"))?;

    if fs::create_dir_all(&dir).is_ok() {
        let ext = cover_ext(fmt);
        let final_p = dir.join(format!("{hash}.{ext}"));
        let part_p = dir.join(format!("{hash}.{ext}.part"));
        if fs::write(&part_p, &bytes).is_ok() {
            let _ = fs::rename(&part_p, &final_p);
            evict_lru_cache(&dir, MAX_COVERS_CACHE_BYTES);
        }
    }
    Ok((fmt, bytes))
}

pub fn cache_key_for_url(url: &str) -> String {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    hex::encode(&h.finalize()[..12])
}

pub fn guess_audio_ext(url: &str, content_type: Option<&str>) -> &'static str {
    if let Some(ct) = content_type {
        let ct = ct.to_ascii_lowercase();
        if ct.contains("mpeg") || ct.contains("mp3") {
            return "mp3";
        }
        if ct.contains("mp4") || ct.contains("m4a") || ct.contains("aac") {
            return "m4a";
        }
        if ct.contains("flac") {
            return "flac";
        }
        if ct.contains("ogg") || ct.contains("vorbis") {
            return "ogg";
        }
        if ct.contains("wav") {
            return "wav";
        }
    }
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if lower.ends_with(".mp3") {
        "mp3"
    } else if lower.ends_with(".flac") {
        "flac"
    } else if lower.ends_with(".ogg") || lower.ends_with(".oga") {
        "ogg"
    } else if lower.ends_with(".wav") {
        "wav"
    } else if lower.ends_with(".aac") {
        "aac"
    } else {
        "m4a"
    }
}

/// Checks if a remote track already lives in the disk LRU cache.
pub fn find_cached_track(origin_key: &str) -> Option<PathBuf> {
    let dir = music_cache_dir();
    let hash = cache_key_for_url(origin_key);
    for ext in ["m4a", "mp3", "ogg", "flac", "wav", "aac"] {
        let p = dir.join(format!("{hash}.{ext}"));
        if p.metadata().is_ok_and(|m| m.is_file() && m.len() > 2048) {
            return Some(p);
        }
    }
    None
}

/// Downloads a finite remote audio URL into the LRU disk cache atomically via HTTP/2 streaming.
/// Supports instant cancellation when the user skips to another track mid-download.
pub async fn download_track_to_cache(
    origin_key: &str,
    stream_url: &str,
    cancel: Arc<AtomicBool>,
) -> Result<PathBuf> {
    if let Some(existing) = find_cached_track(origin_key) {
        return Ok(existing);
    }
    let dir = music_cache_dir();
    fs::create_dir_all(&dir).context("create music cache dir")?;

    let resp = shared_http_client()
        .get(stream_url)
        .send()
        .await
        .context("request audio stream")?;
    if !resp.status().is_success() {
        return Err(anyhow!("audio stream HTTP {}", resp.status()));
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let ext = guess_audio_ext(stream_url, ct.as_deref());
    let hash = cache_key_for_url(origin_key);
    let final_path = dir.join(format!("{hash}.{ext}"));
    let part_path = dir.join(format!("{hash}.{ext}.part"));

    let mut file = io::BufWriter::with_capacity(64 * 1024, fs::File::create(&part_path).context("create cache part file")?);
    let mut body = resp.bytes_stream();
    let mut written: u64 = 0;
    const MAX_TRACK_BYTES: u64 = 80 * 1024 * 1024;

    while let Some(chunk) = body.next().await {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(anyhow!("cancelled"));
        }
        let bytes = chunk.context("read audio chunk")?;
        written += bytes.len() as u64;
        if written > MAX_TRACK_BYTES {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(anyhow!("track exceeds 80 MiB cache limit"));
        }
        file.write_all(&bytes).context("write cache chunk")?;
    }
    file.flush()?;
    drop(file);

    if written < 1024 {
        let _ = fs::remove_file(&part_path);
        return Err(anyhow!("audio stream returned empty payload"));
    }
    fs::rename(&part_path, &final_path).context("commit cached audio")?;
    evict_lru_cache(&dir, MAX_CACHE_BYTES);
    Ok(final_path)
}

/// Evicts oldest cached audio files whenever total cache exceeds `max_bytes`.
pub fn evict_lru_cache(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("part") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((path, len, mtime));
            }
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, t)| *t);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Cache-line padded atomic cursor preventing false sharing between producer & audio consumer.
#[repr(align(64))]
struct AlignedAtomicUsize(AtomicUsize);

/// Lock-free Single-Producer Single-Consumer (SPSC) power-of-two byte ring buffer.
/// Hot-path writes & reads perform zero mutex locks and at most 2 bulk `memcpy` calls.
pub struct SpscByteRing {
    buf: UnsafeCell<Box<[u8; LIVE_RING_CAP]>>,
    head: AlignedAtomicUsize,
    tail: AlignedAtomicUsize,
}

// SAFETY: Strict single-producer (network writer) and single-consumer (audio decoder) invariant
// enforced by Acquire/Release synchronization on disjoint slice ranges in `buf`.
unsafe impl Sync for SpscByteRing {}
unsafe impl Send for SpscByteRing {}

impl SpscByteRing {
    pub fn new() -> Self {
        Self {
            buf: UnsafeCell::new(Box::new([0u8; LIVE_RING_CAP])),
            head: AlignedAtomicUsize(AtomicUsize::new(0)),
            tail: AlignedAtomicUsize(AtomicUsize::new(0)),
        }
    }

    #[cfg(test)]
    #[inline]
    pub fn available_read(&self) -> usize {
        let tail = self.tail.0.load(Ordering::Acquire);
        let head = self.head.0.load(Ordering::Relaxed);
        tail.wrapping_sub(head)
    }

    #[cfg(test)]
    #[inline]
    pub fn available_write(&self) -> usize {
        let head = self.head.0.load(Ordering::Acquire);
        let tail = self.tail.0.load(Ordering::Relaxed);
        LIVE_RING_CAP - tail.wrapping_sub(head)
    }

    /// Producer-only bulk write. Returns number of bytes copied (0 if ring is full).
    #[inline(always)]
    pub fn push_slice(&self, src: &[u8]) -> usize {
        let head = self.head.0.load(Ordering::Acquire);
        let tail = self.tail.0.load(Ordering::Relaxed);
        let free = LIVE_RING_CAP - tail.wrapping_sub(head);
        let n = free.min(src.len());
        if n == 0 {
            return 0;
        }
        let start = tail & LIVE_RING_MASK;
        let first = n.min(LIVE_RING_CAP - start);
        // SAFETY: `start < LIVE_RING_CAP`, `first <= LIVE_RING_CAP - start`, `n <= src.len()`,
        // and `[tail..tail+n)` is disjoint from consumer `[head..tail)`.
        unsafe {
            let base = (*self.buf.get()).as_mut_ptr();
            std::ptr::copy_nonoverlapping(src.as_ptr(), base.add(start), first);
            if n > first {
                std::ptr::copy_nonoverlapping(src.as_ptr().add(first), base, n - first);
            }
        }
        self.tail.0.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// Consumer-only bulk read. Returns number of bytes copied (0 if ring is empty).
    #[inline(always)]
    pub fn pop_slice(&self, dst: &mut [u8]) -> usize {
        let tail = self.tail.0.load(Ordering::Acquire);
        let head = self.head.0.load(Ordering::Relaxed);
        let avail = tail.wrapping_sub(head);
        let n = avail.min(dst.len());
        if n == 0 {
            return 0;
        }
        let start = head & LIVE_RING_MASK;
        let first = n.min(LIVE_RING_CAP - start);
        // SAFETY: `start < LIVE_RING_CAP`, `first <= LIVE_RING_CAP - start`, `n <= dst.len()`,
        // and `[head..head+n)` was published by producer Release store.
        unsafe {
            let base = (*self.buf.get()).as_ptr();
            std::ptr::copy_nonoverlapping(base.add(start), dst.as_mut_ptr(), first);
            if n > first {
                std::ptr::copy_nonoverlapping(base, dst.as_mut_ptr().add(first), n - first);
            }
        }
        self.head.0.store(head.wrapping_add(n), Ordering::Release);
        n
    }

    /// Zero-copy consumer view of up to `max_bytes` currently readable in the ring.
    /// Returns two contiguous slices `(first, second)` covering the wrap-around boundary.
    /// Caller must call `advance_read(consumed)` after inspecting the slices.
    #[allow(dead_code)]
    #[inline(always)]
    pub fn peek_readable(&self, max_bytes: usize) -> (&[u8], &[u8]) {
        let tail = self.tail.0.load(Ordering::Acquire);
        let head = self.head.0.load(Ordering::Relaxed);
        let avail = tail.wrapping_sub(head).min(max_bytes);
        if avail == 0 {
            return (&[], &[]);
        }
        let start = head & LIVE_RING_MASK;
        let first = avail.min(LIVE_RING_CAP - start);
        // SAFETY: `[head..head+avail)` was published by producer Release store and is immutable until `advance_read`.
        unsafe {
            let base = (*self.buf.get()).as_ptr();
            let s1 = std::slice::from_raw_parts(base.add(start), first);
            let s2 = if avail > first {
                std::slice::from_raw_parts(base, avail - first)
            } else {
                &[]
            };
            (s1, s2)
        }
    }

    /// Commits consumption of `n` bytes previously obtained via `peek_readable`.
    #[allow(dead_code)]
    #[inline(always)]
    pub fn advance_read(&self, n: usize) {
        let head = self.head.0.load(Ordering::Relaxed);
        self.head.0.store(head.wrapping_add(n), Ordering::Release);
    }
}

struct LiveStreamShared {
    /// Immutable first 64 KiB probe prefix (written once while `prefix_len < PROBE_PREFIX_BYTES`).
    prefix: UnsafeCell<Box<[u8; PROBE_PREFIX_BYTES]>>,
    prefix_len: AtomicUsize,
    ring: SpscByteRing,
    eof: AtomicBool,
    error: Mutex<Option<String>>,
    /// Cold-path wakeup primitive used ONLY when ring is empty.
    wait_mu: Mutex<()>,
    wait_cv: Condvar,
}

unsafe impl Sync for LiveStreamShared {}
unsafe impl Send for LiveStreamShared {}

impl LiveStreamShared {
    fn new() -> Self {
        Self {
            prefix: UnsafeCell::new(Box::new([0u8; PROBE_PREFIX_BYTES])),
            prefix_len: AtomicUsize::new(0),
            ring: SpscByteRing::new(),
            eof: AtomicBool::new(false),
            error: Mutex::new(None),
            wait_mu: Mutex::new(()),
            wait_cv: Condvar::new(),
        }
    }

    #[inline]
    fn notify_reader(&self) {
        self.wait_cv.notify_all();
    }

    /// Producer pushes incoming HTTP chunk lock-free; returns slice remainder if ring is temporarily full.
    #[inline]
    fn push_chunk<'a>(&self, mut data: &'a [u8]) -> &'a [u8] {
        let p_len = self.prefix_len.load(Ordering::Relaxed);
        if p_len < PROBE_PREFIX_BYTES {
            let take = (PROBE_PREFIX_BYTES - p_len).min(data.len());
            if take > 0 {
                // SAFETY: Single producer writes strictly to `[p_len..p_len+take)` before publishing via Release.
                unsafe {
                    let pbuf = &mut *self.prefix.get();
                    pbuf[p_len..p_len + take].copy_from_slice(&data[..take]);
                }
                self.prefix_len.store(p_len + take, Ordering::Release);
                data = &data[take..];
            }
        }
        if !data.is_empty() {
            let written = self.ring.push_slice(data);
            data = &data[written..];
        }
        self.notify_reader();
        data
    }
}

/// Bounded lock-free streaming `Read + Seek` adapter for infinite Icecast / HTTP live radio streams.
/// Peak memory is fixed at ~320 KiB regardless of listening duration.
pub struct LiveStreamReader {
    shared: Arc<LiveStreamShared>,
    cancel: Arc<AtomicBool>,
    pos: u64,
    ring_base: u64,
}

impl LiveStreamReader {
    pub fn spawn(rt: &Arc<Runtime>, url: String, cancel: Arc<AtomicBool>) -> Self {
        let shared = Arc::new(LiveStreamShared::new());
        let shared_bg = shared.clone();
        let cancel_bg = cancel.clone();

        rt.spawn(async move {
            let res = async {
                let resp = shared_http_client().get(&url).send().await?;
                if !resp.status().is_success() {
                    return Err(anyhow!("radio HTTP {}", resp.status()));
                }
                let mut stream = resp.bytes_stream();
                while let Some(chunk) = stream.next().await {
                    if cancel_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let bytes = chunk?;
                    let mut rem = &bytes[..];
                    while !rem.is_empty() && !cancel_bg.load(Ordering::Relaxed) {
                        rem = shared_bg.push_chunk(rem);
                        if !rem.is_empty() {
                            // No mutex held across await — fully Send-safe backpressure!
                            tokio::time::sleep(Duration::from_millis(6)).await;
                        }
                    }
                }
                Ok::<(), anyhow::Error>(())
            }
            .await;

            if let Err(e) = res {
                if let Ok(mut g) = shared_bg.error.lock() {
                    *g = Some(e.to_string());
                }
            }
            shared_bg.eof.store(true, Ordering::Release);
            shared_bg.notify_reader();
        });

        Self {
            shared,
            cancel,
            pos: 0,
            ring_base: PROBE_PREFIX_BYTES as u64,
        }
    }
}

impl Drop for LiveStreamReader {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.shared.notify_reader();
    }
}

impl Read for LiveStreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Ok(0);
            }
            let p_len = self.shared.prefix_len.load(Ordering::Acquire) as u64;
            if self.pos < p_len {
                let start = self.pos as usize;
                let n = ((p_len - self.pos) as usize).min(out.len());
                // SAFETY: Bytes `[0..p_len)` are immutable once published by producer Release store.
                unsafe {
                    let pbuf = &*self.shared.prefix.get();
                    out[..n].copy_from_slice(&pbuf[start..start + n]);
                }
                self.pos += n as u64;
                return Ok(n);
            }
            if p_len >= PROBE_PREFIX_BYTES as u64 {
                let n = self.shared.ring.pop_slice(out);
                if n > 0 {
                    self.ring_base += n as u64;
                    self.pos = self.ring_base;
                    return Ok(n);
                }
            }
            if self.shared.eof.load(Ordering::Acquire) {
                if let Ok(g) = self.shared.error.lock() {
                    if let Some(err) = g.as_ref() {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, err.clone()));
                    }
                }
                return Ok(0);
            }
            // Cold path: ring empty — sleep cleanly on Condvar until producer delivers data.
            let g = self
                .shared
                .wait_mu
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let _ = self
                .shared
                .wait_cv
                .wait_timeout(g, Duration::from_millis(25));
        }
    }
}

impl Seek for LiveStreamReader {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let p_len = self.shared.prefix_len.load(Ordering::Acquire) as u64;
        let new_pos = match style {
            SeekFrom::Start(p) => p,
            SeekFrom::Current(delta) => {
                if delta >= 0 {
                    self.pos.saturating_add(delta as u64)
                } else {
                    self.pos.saturating_sub(delta.unsigned_abs())
                }
            }
            SeekFrom::End(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "live radio stream has no end",
                ));
            }
        };
        if new_pos <= p_len || new_pos == self.pos {
            self.pos = new_pos;
            Ok(self.pos)
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "cannot seek inside live radio stream",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spsc_ring_roundtrips_wraparound_chunks_losslessly() {
        let ring = SpscByteRing::new();
        let pattern: Vec<u8> = (0..40_000usize).map(|i| (i.wrapping_mul(31) & 0xFF) as u8).collect();
        let mut out = vec![0u8; pattern.len()];
        for round in 0..20 {
            let mut w_off = 0usize;
            let mut r_off = 0usize;
            while r_off < pattern.len() {
                if w_off < pattern.len() {
                    let step = ((round * 137 + 4093) % 8192).max(512);
                    let end = (w_off + step).min(pattern.len());
                    w_off += ring.push_slice(&pattern[w_off..end]);
                }
                if r_off < w_off {
                    let step = ((round * 97 + 2053) % 6000).max(512);
                    let end = (r_off + step).min(out.len());
                    r_off += ring.pop_slice(&mut out[r_off..end]);
                }
            }
            assert_eq!(out, pattern, "mismatch on wraparound round {round}");
        }
        assert_eq!(ring.available_read(), 0);
        assert_eq!(ring.available_write(), LIVE_RING_CAP);
    }

    #[test]
    fn guess_audio_ext_handles_content_types_and_urls() {
        assert_eq!(guess_audio_ext("https://example.com/a", Some("audio/mpeg")), "mp3");
        assert_eq!(guess_audio_ext("https://example.com/a", Some("audio/mp4")), "m4a");
        assert_eq!(guess_audio_ext("https://example.com/song.flac?token=1", None), "flac");
        assert_eq!(guess_audio_ext("https://example.com/clip.ogg", None), "ogg");
    }

    #[test]
    fn lru_cache_evicts_oldest_files_only() {
        let tmp = std::env::temp_dir().join(format!("srv-music-lru-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let f1 = tmp.join("a.m4a");
        let f2 = tmp.join("b.m4a");
        fs::write(&f1, vec![1u8; 4096]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&f2, vec![2u8; 4096]).unwrap();
        evict_lru_cache(&tmp, 5000);
        assert!(!f1.exists(), "oldest file should be evicted");
        assert!(f2.exists(), "newest file should remain");
        let _ = fs::remove_dir_all(&tmp);
    }
}
