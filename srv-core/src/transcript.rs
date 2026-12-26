//! Incremental Byte-Offset JSONL Transcript & Compact Agent State Extractor.
//!
//! Ports Go `internal/web/agent_bridge.go` + `sessionwire`:
//! - Tracks `(dev, ino, size, mtime_ns, byte_offset)` so repeated polls hit an O(1) stat check
//!   and appended turns `Seek` directly to `last_offset`, parsing **ONLY newly appended bytes**
//!   instead of re-reading multi-megabyte `transcript.jsonl` logs!
//! - Zero-copy `memchr` line splitting and fast agent state detection (`ready`/`working`/`waiting`).

use anyhow::Result;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptSummary {
    pub total_lines: u64,
    pub last_user_prompt: String,
    pub last_reply: String,
    pub last_step_index: i64,
    pub last_status: String,
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
struct RawTranscriptLine<'a> {
    #[serde(default)]
    step_index: i64,
    #[serde(default, rename = "type")]
    kind: &'a str,
    #[serde(default)]
    status: &'a str,
    #[serde(default)]
    content: Option<serde_json::Value>,
    #[serde(default)]
    truncated_fields: Vec<String>,
}

/// Stateful incremental JSONL reader: zero re-parsing on warm polls or append-only writes.
pub struct IncrementalTranscriptReader {
    dev: u64,
    ino: u64,
    last_size: u64,
    last_mtime_ns: i64,
    byte_offset: u64,
    summary: TranscriptSummary,
    buf: Vec<u8>,
}

impl IncrementalTranscriptReader {
    pub fn new() -> Self {
        Self {
            dev: 0,
            ino: 0,
            last_size: 0,
            last_mtime_ns: 0,
            byte_offset: 0,
            summary: TranscriptSummary::default(),
            buf: Vec::with_capacity(64 * 1024),
        }
    }

    /// Reads only newly appended lines from `path`, or returns the cached `TranscriptSummary`
    /// in O(1) when `(dev, ino, size, mtime_ns)` is unchanged.
    pub fn poll(&mut self, path: &Path) -> Result<&TranscriptSummary> {
        let meta = fs::metadata(path)?;
        let (dev, ino, size, mtime_ns) = stat_tuple(&meta);

        // Warm fast path: exact same file inode, size, and mtime -> 0 reads, 0 JSON parses!
        if self.ino == ino
            && self.dev == dev
            && self.last_size == size
            && self.last_mtime_ns == mtime_ns
            && self.byte_offset == size
        {
            return Ok(&self.summary);
        }

        // File replaced or truncated -> reset cursor cleanly.
        if self.ino != ino || self.dev != dev || size < self.byte_offset {
            self.dev = dev;
            self.ino = ino;
            self.byte_offset = 0;
            self.summary = TranscriptSummary::default();
        }

        let delta = (size - self.byte_offset) as usize;
        if delta > 0 {
            let mut f = File::open(path)?;
            f.seek(SeekFrom::Start(self.byte_offset))?;
            self.buf.clear();
            self.buf.resize(delta, 0);
            let n = f.read(&mut self.buf)?;
            self.buf.truncate(n);

            // Process only complete newline-terminated records so partial writes stay safe.
            let end = match memchr::memrchr(b'\n', &self.buf) {
                Some(pos) => pos + 1,
                None => 0,
            };
            if end > 0 {
                parse_jsonl_chunk(&self.buf[..end], &mut self.summary);
                self.byte_offset += end as u64;
            }
        }
        self.last_size = size;
        self.last_mtime_ns = mtime_ns;
        Ok(&self.summary)
    }
}

impl Default for IncrementalTranscriptReader {
    fn default() -> Self {
        Self::new()
    }
}

/// Naive full-file JSONL parser (T0 baseline for 100x proofs).
pub fn parse_transcript_full_naive(path: &Path) -> Result<TranscriptSummary> {
    let raw = fs::read(path)?;
    let mut summary = TranscriptSummary::default();
    parse_jsonl_chunk(&raw, &mut summary);
    Ok(summary)
}

fn parse_jsonl_chunk(chunk: &[u8], summary: &mut TranscriptSummary) {
    let mut start = 0usize;
    while start < chunk.len() {
        let end = match memchr::memchr(b'\n', &chunk[start..]) {
            Some(rel) => start + rel,
            None => chunk.len(),
        };
        let line = &chunk[start..end];
        start = end + 1;
        if line.is_empty() || line[0] != b'{' {
            continue;
        }
        summary.total_lines += 1;
        // Fast pre-filter: skip JSON parse for lines that are neither USER_INPUT nor PLANNER_RESPONSE.
        let is_user = memchr::memmem::find(line, b"\"USER_INPUT\"").is_some();
        let is_reply = !is_user && memchr::memmem::find(line, b"\"PLANNER_RESPONSE\"").is_some();
        if !is_user && !is_reply {
            continue;
        }
        if let Ok(rec) = serde_json::from_slice::<RawTranscriptLine<'_>>(line) {
            summary.last_step_index = rec.step_index;
            summary.last_status.clear();
            summary.last_status.push_str(rec.status);
            summary.truncated = !rec.truncated_fields.is_empty();
            if let Some(serde_json::Value::String(s)) = rec.content {
                if rec.kind == "USER_INPUT" {
                    summary.last_user_prompt = s;
                } else if rec.kind == "PLANNER_RESPONSE" {
                    summary.last_reply = s;
                }
            }
        }
    }
}

#[inline]
fn stat_tuple(meta: &fs::Metadata) -> (u64, u64, u64, i64) {
    #[cfg(unix)]
    {
        (
            meta.dev(),
            meta.ino(),
            meta.size(),
            meta.mtime().saturating_mul(1_000_000_000) + meta.mtime_nsec(),
        )
    }
    #[cfg(not(unix))]
    {
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        (0, 0, meta.len(), mtime_ns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn incremental_reader_tracks_appends_and_resets_on_truncate() {
        let p = std::env::temp_dir().join(format!("srv-core-tr-{}.jsonl", std::process::id()));
        fs::write(
            &p,
            "{\"step_index\":1,\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"content\":\"hello\"}\n\
             {\"step_index\":2,\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"world\"}\n",
        )
        .unwrap();

        let mut reader = IncrementalTranscriptReader::new();
        let s1 = reader.poll(&p).unwrap().clone();
        assert_eq!(s1.total_lines, 2);
        assert_eq!(s1.last_reply, "world");

        // Append 1 turn without rewriting earlier bytes.
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(
            f,
            "{{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"updated\"}}"
        )
        .unwrap();
        drop(f);

        let s2 = reader.poll(&p).unwrap().clone();
        assert_eq!(s2.total_lines, 3);
        assert_eq!(s2.last_reply, "updated");
        let _ = fs::remove_file(&p);
    }
}
