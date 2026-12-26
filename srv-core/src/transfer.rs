//! Streaming & Parallel Chunked File Transfer Engine (up to 16 GiB, Zero Full-File RAM Buffering).
//!
//! Direct Rust port of Go `internal/web/files.go` chunked upload/download pipeline:
//! - `GET/HEAD /api/files/download` with HTTP `Range: bytes=start-end` (`206 Partial Content`).
//! - `POST /api/files/upload-init` -> sparse `set_len(size)` temp file.
//! - `PUT /api/files/upload-chunk?id=...&offset=...` -> lock-free `FileExt::write_at` (`pwrite(2)`).
//! - `POST /api/files/upload-commit` -> streaming 64 KiB SHA-256 verification + `chmod` + atomic `rename`.
//! - `DELETE /api/files/upload-abort` -> instant temp file cleanup + stale upload GC.

use crate::dirs::resolve_target_path;
use crate::grants::random_hex;
use bytes::Bytes;
use http::{header, Response, StatusCode};
use http_body_util::Full;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::{FileExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::FileExt as WinFileExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const MAX_CHUNKED_UPLOAD_BYTES: u64 = 16 * 1024 * 1024 * 1024; // 16 GiB
pub const MAX_CHUNK_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
pub const DEFAULT_UPLOAD_CHUNK_SIZE: usize = 2 * 1024 * 1024; // 2 MiB
pub const MAX_SINGLE_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024; // 32 MiB per ranged response window

#[derive(Debug, Clone)]
pub struct ChunkedUpload {
    pub id: String,
    pub dst: PathBuf,
    pub tmp_path: PathBuf,
    pub size: u64,
    pub viewer_id: String,
    pub last_touch: Instant,
}

#[derive(Default)]
pub struct UploadManager {
    uploads: Mutex<HashMap<String, ChunkedUpload>>,
}

#[derive(Debug, Deserialize)]
pub struct UploadInitReq {
    pub dir: String,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Serialize)]
pub struct UploadInitResp {
    pub upload_id: String,
    pub chunk_size: usize,
}

#[derive(Debug, Deserialize)]
pub struct UploadCommitReq {
    pub id: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Serialize)]
pub struct UploadCommitResp {
    pub path: String,
    pub name: String,
    pub size: u64,
}

#[cfg(unix)]
fn parse_octal_mode(raw: &str, existing: &Path, fallback: u32) -> u32 {
    let s = raw.trim().trim_start_matches("0o").trim_start_matches("0O");
    if !s.is_empty() {
        if let Ok(v) = u32::from_str_radix(s, 8) {
            let p = v & 0o777;
            if p != 0 {
                return p;
            }
        }
    }
    if let Ok(meta) = fs::metadata(existing) {
        if !meta.is_dir() {
            return meta.permissions().mode() & 0o777;
        }
    }
    fallback
}

#[cfg(unix)]
fn write_all_positional(f: &File, data: &[u8], offset: u64) -> std::io::Result<()> {
    f.write_all_at(data, offset)
}

#[cfg(windows)]
fn write_all_positional(f: &File, data: &[u8], offset: u64) -> std::io::Result<()> {
    let mut written = 0usize;
    while written < data.len() {
        let n = f.seek_write(&data[written..], offset + written as u64)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "short seek_write",
            ));
        }
        written += n;
    }
    Ok(())
}

impl UploadManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn gc_locked(map: &mut HashMap<String, ChunkedUpload>) {
        let now = Instant::now();
        let expired: Vec<String> = map
            .iter()
            .filter(|(_, u)| now.duration_since(u.last_touch) > Duration::from_secs(3600))
            .map(|(k, _)| k.clone())
            .collect();
        for k in expired {
            if let Some(u) = map.remove(&k) {
                let _ = fs::remove_file(&u.tmp_path);
            }
        }
    }

    pub fn init_upload(
        &self,
        home: &Path,
        req: &UploadInitReq,
        viewer_id: &str,
        allowed_dirs: Option<&[String]>,
    ) -> Result<UploadInitResp, (u16, String)> {
        if req.size > MAX_CHUNKED_UPLOAD_BYTES {
            return Err((413, "file exceeds 16 GiB chunked upload ceiling".into()));
        }
        let name = req.name.trim();
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\\')
            || name.len() > 255
            || name.bytes().any(|b| b < 0x20)
        {
            return Err((400, "invalid file name".into()));
        }
        let dir_abs = resolve_target_path(home, &req.dir, allowed_dirs)?;
        if !dir_abs.is_dir() {
            return Err((404, "destination directory not found".into()));
        }
        let dst = dir_abs.join(name);
        if let Some(dirs) = allowed_dirs {
            resolve_target_path(home, &dst.to_string_lossy(), Some(dirs))?;
        }
        let id = random_hex(16);
        let tmp_path = dir_abs.join(format!(".srv-chunk-{}.tmp", &id[..12]));
        let f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|e| (500, e.to_string()))?;
        if req.size > 0 {
            if let Err(e) = f.set_len(req.size) {
                drop(f);
                let _ = fs::remove_file(&tmp_path);
                return Err((500, format!("failed to allocate file space: {e}")));
            }
        }
        drop(f);

        let mut map = self.uploads.lock().unwrap();
        Self::gc_locked(&mut map);
        map.insert(
            id.clone(),
            ChunkedUpload {
                id: id.clone(),
                dst,
                tmp_path,
                size: req.size,
                viewer_id: viewer_id.to_string(),
                last_touch: Instant::now(),
            },
        );
        Ok(UploadInitResp {
            upload_id: id,
            chunk_size: DEFAULT_UPLOAD_CHUNK_SIZE,
        })
    }

    pub fn write_chunk(
        &self,
        upload_id: &str,
        viewer_id: &str,
        offset: u64,
        data: &[u8],
    ) -> Result<(), (u16, String)> {
        if data.len() > MAX_CHUNK_BYTES {
            return Err((413, "chunk exceeds 16 MiB limit".into()));
        }
        let (tmp_path, total_size) = {
            let mut map = self.uploads.lock().unwrap();
            let Some(u) = map.get_mut(upload_id) else {
                return Err((404, "upload session not found".into()));
            };
            if u.viewer_id != viewer_id {
                return Err((404, "upload session not found".into()));
            }
            u.last_touch = Instant::now();
            (u.tmp_path.clone(), u.size)
        };
        if offset.saturating_add(data.len() as u64) > total_size {
            return Err((400, "chunk range out of bounds".into()));
        }
        let f = OpenOptions::new()
            .write(true)
            .open(&tmp_path)
            .map_err(|e| (500, e.to_string()))?;
        // Single atomic positional write (`pwrite(2)` / Windows `seek_write`), safe for parallel concurrent chunks!
        write_all_positional(&f, data, offset)
            .map_err(|e| (500, e.to_string()))?;
        Ok(())
    }

    pub fn commit_upload(
        &self,
        req: &UploadCommitReq,
        viewer_id: &str,
    ) -> Result<UploadCommitResp, (u16, String)> {
        let u = {
            let mut map = self.uploads.lock().unwrap();
            match map.get(&req.id) {
                Some(u) if u.viewer_id == viewer_id => map.remove(&req.id).unwrap(),
                _ => return Err((404, "upload session not found".into())),
            }
        };

        if !req.sha256.trim().is_empty() {
            let mut f = File::open(&u.tmp_path).map_err(|e| {
                let _ = fs::remove_file(&u.tmp_path);
                (500, e.to_string())
            })?;
            let mut hasher = Sha256::new();
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = f.read(&mut buf).map_err(|e| {
                    let _ = fs::remove_file(&u.tmp_path);
                    (500, e.to_string())
                })?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            let got = hex::encode(hasher.finalize());
            if !got.eq_ignore_ascii_case(req.sha256.trim()) {
                let _ = fs::remove_file(&u.tmp_path);
                return Err((409, "SHA-256 checksum mismatch".into()));
            }
        }

        #[cfg(unix)]
        {
            let perm = parse_octal_mode(&req.mode, &u.dst, 0o644);
            let _ = fs::set_permissions(&u.tmp_path, fs::Permissions::from_mode(perm));
        }
        fs::rename(&u.tmp_path, &u.dst).map_err(|e| {
            let _ = fs::remove_file(&u.tmp_path);
            (500, e.to_string())
        })?;
        Ok(UploadCommitResp {
            name: u
                .dst
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: u.dst.to_string_lossy().into_owned(),
            size: u.size,
        })
    }

    pub fn abort_upload(&self, upload_id: &str, viewer_id: &str) {
        let mut map = self.uploads.lock().unwrap();
        if let Some(u) = map.get(upload_id) {
            if u.viewer_id == viewer_id {
                let u = map.remove(upload_id).unwrap();
                let _ = fs::remove_file(&u.tmp_path);
            }
        }
    }
}

/// Serves `GET` / `HEAD /api/files/download?path=...` with RFC 7233 `Range: bytes=start-end` support.
pub fn serve_file_download(
    home: &Path,
    raw_path: &str,
    range_hdr: Option<&str>,
    head_only: bool,
    allowed_dirs: Option<&[String]>,
) -> Result<Response<Full<Bytes>>, (u16, String)> {
    let abs = resolve_target_path(home, raw_path, allowed_dirs)?;
    let meta = fs::metadata(&abs).map_err(|_| (404, "file not found".into()))?;
    if meta.is_dir() {
        return Err((400, "cannot download a directory".into()));
    }
    let total = meta.len();
    let filename = abs
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".into());

    let (start, end, is_partial) = if let Some(rh) = range_hdr {
        if let Some(spec) = rh.trim().strip_prefix("bytes=") {
            let (a, b) = spec.split_once('-').unwrap_or((spec, ""));
            let s: u64 = a.trim().parse().unwrap_or(0).min(total);
            let e: u64 = if b.trim().is_empty() {
                total.saturating_sub(1)
            } else {
                b.trim()
                    .parse::<u64>()
                    .unwrap_or(total.saturating_sub(1))
                    .min(total.saturating_sub(1))
            };
            if s > e || s >= total {
                return Err((416, "range not satisfiable".into()));
            }
            (s, e, true)
        } else {
            (0, total.saturating_sub(1), false)
        }
    } else {
        (0, total.saturating_sub(1), false)
    };

    let len = if total == 0 { 0 } else { (end - start + 1) as usize };
    if len > MAX_SINGLE_DOWNLOAD_BYTES && !head_only {
        return Err((413, "use Range requests for files larger than 32 MiB".into()));
    }

    let body = if head_only || len == 0 {
        Bytes::new()
    } else {
        let mut f = File::open(&abs).map_err(|e| (500, e.to_string()))?;
        if start > 0 {
            f.seek(SeekFrom::Start(start))
                .map_err(|e| (500, e.to_string()))?;
        }
        let mut buf = vec![0u8; len];
        f.read_exact(&mut buf).map_err(|e| (500, e.to_string()))?;
        Bytes::from(buf)
    };

    let mut resp = Response::builder()
        .status(if is_partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len.to_string())
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", filename.replace('"', "_")),
        );
    if is_partial {
        resp = resp.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
    }
    Ok(resp.body(Full::new(body)).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_chunked_upload_sha256_verify_and_ranged_download() {
        let tmp = std::env::temp_dir().join(format!("srv-core-xfer-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let mgr = UploadManager::new();
        let full_payload: Vec<u8> = (0..(128 * 1024)).map(|i| (i % 251) as u8).collect();
        let expected_sha = hex::encode(Sha256::digest(&full_payload));

        let init = mgr
            .init_upload(
                &tmp,
                &UploadInitReq {
                    dir: ".".into(),
                    name: "artifact.bin".into(),
                    size: full_payload.len() as u64,
                },
                "owner",
                None,
            )
            .unwrap();

        // Write two out-of-order chunks via positional pwrite!
        mgr.write_chunk(&init.upload_id, "owner", 64 * 1024, &full_payload[64 * 1024..])
            .unwrap();
        mgr.write_chunk(&init.upload_id, "owner", 0, &full_payload[..64 * 1024])
            .unwrap();

        let committed = mgr
            .commit_upload(
                &UploadCommitReq {
                    id: init.upload_id,
                    sha256: expected_sha,
                    mode: "0755".into(),
                },
                "owner",
            )
            .unwrap();
        assert_eq!(committed.name, "artifact.bin");
        assert_eq!(committed.size, full_payload.len() as u64);

        // Ranged 206 Partial Content download
        let resp = serve_file_download(&tmp, "artifact.bin", Some("bytes=100-199"), false, None)
            .unwrap();
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resp.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes 100-199/131072"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
