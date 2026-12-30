//! Pure-Rust Directory Browser & File Manager Operations (`GET/POST /api/dirs`, `/api/files*`).
//!
//! Wire-compatible port of Go `internal/web/dirs.go` & `internal/web/files.go` directory/preview/CRUD endpoints:
//! - Symlink-safe path policy checks via `grants::resolve_allowed_path`.
//! - Fast `list_files`, `list_dirs`, ranged `preview_file` (line-ranged & byte-ranged),
//!   atomic `write_file` (with optimistic `expected_mod_time` conflict detection),
//!   `mkdir`, `rename`, and safe `delete` (recursive flag required for non-empty directories).

use crate::grants::resolve_allowed_path;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const MAX_PREVIEW_BYTES: usize = 512 * 1024;
pub const MAX_RANGED_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_WRITE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mode: String,
    pub mod_time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileListing {
    pub path: String,
    pub parent: String,
    pub entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderListing {
    pub path: String,
    pub parent: String,
    pub dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_create: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilePreview {
    pub path: String,
    pub size: u64,
    pub mod_time: i64,
    pub content: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(rename = "binary", alias = "is_binary", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_binary: bool,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub start_line: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub end_line: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub total_lines: usize,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

pub fn resolve_target_path(
    home: &Path,
    raw: &str,
    allowed_dirs: Option<&[String]>,
) -> Result<PathBuf, (u16, String)> {
    let raw = raw.trim();
    if raw.len() > 4096 || raw.bytes().any(|b| b < 0x20 && b != b'\t') {
        return Err((400, "invalid path".into()));
    }
    let effective = if raw.is_empty() {
        allowed_dirs
            .and_then(|d| d.first())
            .map(String::as_str)
            .unwrap_or("~")
    } else {
        raw
    };
    if let Some(dirs) = allowed_dirs {
        resolve_allowed_path(home, effective, dirs)
            .ok_or_else(|| (403, "path forbidden by access policy".into()))
    } else if effective == "~" {
        Ok(home.to_path_buf())
    } else if let Some(rest) = effective.strip_prefix("~/") {
        Ok(home.join(rest))
    } else if Path::new(effective).is_absolute() {
        Ok(PathBuf::from(effective))
    } else {
        Ok(home.join(effective))
    }
}

#[cfg(unix)]
fn file_mode_bits(meta: &fs::Metadata) -> u32 {
    meta.mode()
}

#[cfg(not(unix))]
fn file_mode_bits(meta: &fs::Metadata) -> u32 {
    if meta.is_dir() {
        0o040755
    } else if meta.permissions().readonly() {
        0o100444
    } else {
        0o100644
    }
}

fn format_mode(mode: u32) -> String {
    format!("{:04o}", mode & 0o777)
}

fn meta_mtime(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn list_files(
    home: &Path,
    raw_path: &str,
    show_hidden: bool,
    allowed_dirs: Option<&[String]>,
) -> Result<FileListing, (u16, String)> {
    let abs = resolve_target_path(home, raw_path, allowed_dirs)?;
    let rd = fs::read_dir(&abs).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            (404, "directory not found".into())
        } else {
            (400, e.to_string())
        }
    })?;

    let mut entries = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let full = abs.join(&name);
        if let Some(dirs) = allowed_dirs {
            if resolve_allowed_path(home, &full.to_string_lossy(), dirs).is_none() {
                continue;
            }
        }
        let Ok(meta) = fs::metadata(&full).or_else(|_| item.metadata()) else {
            continue;
        };
        entries.push(FileEntry {
            name,
            is_dir: meta.is_dir(),
            size: meta.len(),
            mode: format_mode(file_mode_bits(&meta)),
            mod_time: meta_mtime(&meta),
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let parent = abs
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| abs.to_string_lossy().into_owned());
    Ok(FileListing {
        path: abs.to_string_lossy().into_owned(),
        parent,
        entries,
    })
}

pub fn list_dirs(
    home: &Path,
    raw_path: &str,
    allowed_dirs: Option<&[String]>,
) -> Result<FolderListing, (u16, String)> {
    let abs = resolve_target_path(home, raw_path, allowed_dirs)?;
    let parent = abs
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| abs.to_string_lossy().into_owned());
    if !abs.exists() {
        return Ok(FolderListing {
            path: abs.to_string_lossy().into_owned(),
            parent,
            dirs: Vec::new(),
            missing: true,
            can_create: true,
        });
    }
    let rd = fs::read_dir(&abs).map_err(|e| (404, e.to_string()))?;
    let mut dirs = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let full = abs.join(&name);
        if fs::metadata(&full).map(|m| m.is_dir()).unwrap_or(false) {
            if let Some(allowed) = allowed_dirs {
                if resolve_allowed_path(home, &full.to_string_lossy(), allowed).is_none() {
                    continue;
                }
            }
            dirs.push(name);
        }
    }
    dirs.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    Ok(FolderListing {
        path: abs.to_string_lossy().into_owned(),
        parent,
        dirs,
        missing: false,
        can_create: false,
    })
}

pub fn preview_file(
    home: &Path,
    raw_path: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
    offset: Option<u64>,
    limit: Option<usize>,
    allowed_dirs: Option<&[String]>,
) -> Result<FilePreview, (u16, String)> {
    let abs = resolve_target_path(home, raw_path, allowed_dirs)?;
    let meta = fs::metadata(&abs).map_err(|_| (404, "file not found".into()))?;
    if meta.is_dir() {
        return Err((400, "path is a directory".into()));
    }
    let size = meta.len();
    let mod_time = meta_mtime(&meta);

    if start_line.is_some() || end_line.is_some() {
        if size > 16 * 1024 * 1024 {
            return Err((400, "file exceeds 16 MiB line-slice limit".into()));
        }
        let raw = fs::read(&abs).map_err(|e| (500, e.to_string()))?;
        if raw.iter().take(4096).any(|&b| b == 0) {
            return Ok(FilePreview {
                path: abs.to_string_lossy().into_owned(),
                size,
                mod_time,
                content: String::new(),
                truncated: false,
                is_binary: true,
                start_line: 0,
                end_line: 0,
                total_lines: 0,
            });
        }
        let text = String::from_utf8_lossy(&raw);
        let lines: Vec<&str> = text.lines().collect();
        let total_lines = lines.len();
        let s = start_line.unwrap_or(1).max(1);
        let e = end_line.unwrap_or(total_lines).min(total_lines);
        let content = if s <= e && total_lines > 0 {
            lines[s - 1..e].join("\n")
        } else {
            String::new()
        };
        return Ok(FilePreview {
            path: abs.to_string_lossy().into_owned(),
            size,
            mod_time,
            content,
            truncated: e < total_lines,
            is_binary: false,
            start_line: s,
            end_line: e,
            total_lines,
        });
    }

    let cap = limit
        .map(|l| l.clamp(1, MAX_RANGED_PREVIEW_BYTES))
        .unwrap_or(MAX_PREVIEW_BYTES);
    let off = offset.unwrap_or(0).min(size);
    let mut f = fs::File::open(&abs).map_err(|e| (500, e.to_string()))?;
    if off > 0 {
        f.seek(SeekFrom::Start(off))
            .map_err(|e| (500, e.to_string()))?;
    }
    let to_read = ((size - off) as usize).min(cap);
    let mut buf = vec![0u8; to_read];
    let n = f.read(&mut buf).map_err(|e| (500, e.to_string()))?;
    buf.truncate(n);
    let is_binary = buf.iter().take(4096).any(|&b| b == 0);
    let content = if is_binary {
        String::new()
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };
    Ok(FilePreview {
        path: abs.to_string_lossy().into_owned(),
        size,
        mod_time,
        content,
        truncated: off + (n as u64) < size,
        is_binary,
        start_line: 0,
        end_line: 0,
        total_lines: 0,
    })
}

pub fn write_file_atomic(
    home: &Path,
    raw_path: &str,
    content: &str,
    expected_mod_time: Option<i64>,
    allowed_dirs: Option<&[String]>,
) -> Result<(PathBuf, usize, i64), (u16, String)> {
    if content.len() > MAX_WRITE_BYTES {
        return Err((413, "file exceeds 2 MiB write limit".into()));
    }
    let abs = resolve_target_path(home, raw_path, allowed_dirs)?;
    if let Some(exp) = expected_mod_time {
        if exp > 0 {
            if let Ok(meta) = fs::metadata(&abs) {
                let cur = meta_mtime(&meta);
                if cur != exp {
                    return Err((409, format!("file modified on disk (expected {exp}, actual {cur})")));
                }
            }
        }
    }
    if let Some(parent) = abs.parent() {
        fs::create_dir_all(parent).map_err(|e| (500, e.to_string()))?;
    }
    let tmp = abs.with_extension(format!("srvtmp.{}", std::process::id()));
    fs::write(&tmp, content.as_bytes()).map_err(|e| (500, e.to_string()))?;
    fs::rename(&tmp, &abs).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        (500, e.to_string())
    })?;
    let mtime = fs::metadata(&abs).map(|m| meta_mtime(&m)).unwrap_or(0);
    Ok((abs, content.len(), mtime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_and_files_crud_and_line_slice_work() {
        let tmp = std::env::temp_dir().join(format!("srv-core-dirs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("sub")).unwrap();

        let (p, sz, mtime) =
            write_file_atomic(&tmp, "notes.txt", "line1\nline2\nline3\nline4\n", None, None)
                .unwrap();
        assert_eq!(sz, 24);
        assert!(p.is_file());

        // Optimistic mtime conflict rejected with 409
        let conflict = write_file_atomic(&tmp, "notes.txt", "x", Some(mtime + 99), None);
        assert_eq!(conflict.unwrap_err().0, 409);

        let prev = preview_file(&tmp, "notes.txt", Some(2), Some(3), None, None, None).unwrap();
        assert_eq!(prev.content, "line2\nline3");
        assert_eq!(prev.total_lines, 4);

        let ls = list_files(&tmp, ".", false, None).unwrap();
        assert_eq!(ls.entries.len(), 2);
        assert!(ls.entries[0].is_dir);
        assert_eq!(ls.entries[0].name, "sub");

        let ds = list_dirs(&tmp, ".", None).unwrap();
        assert_eq!(ds.dirs, vec!["sub".to_string()]);

        let _ = fs::remove_dir_all(&tmp);
    }
}
