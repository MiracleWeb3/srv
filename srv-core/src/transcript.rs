//! Incremental Byte-Offset JSONL Transcript & Compact Agent State Extractor.
//!
//! Supports zero-copy incremental reading of live agent JSONL transcripts across:
//! - **Antigravity (`agy`)**: `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`
//! - **Claude Code (`claude`)**: `~/.claude/projects/<encoded-cwd>/<id>.jsonl`
//! - **Codex (`codex`)**: `~/.codex/sessions/.../*.jsonl`
//!
//! Tracks `(dev, ino, size, mtime_ns, byte_offset)` so repeated polls hit an O(1) stat check
//! and appended turns `Seek` directly to `last_offset`, parsing **ONLY newly appended bytes**.

use crate::proc_stats::collect_fast_descendant_pids;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

const MAX_RECENT_TURNS: usize = 32;
const MAX_TURN_TEXT_CHARS: usize = 16_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptTurn {
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptSummary {
    pub total_lines: u64,
    pub last_user_prompt: String,
    pub last_reply: String,
    pub last_step_index: i64,
    pub last_status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pending_question: String,
    pub truncated: bool,
    /// True when the latest transcript event indicates an active turn (pending user input,
    /// running tool call, or assistant message that ended with `tool_use` rather than `end_turn`).
    pub in_progress: bool,
    /// Rolling buffer of recent structured conversation turns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_turns: Vec<TranscriptTurn>,
}

#[derive(Debug, Deserialize)]
struct RawAgyLine<'a> {
    #[serde(default)]
    step_index: i64,
    #[serde(default, rename = "type")]
    kind: &'a str,
    #[serde(default)]
    status: &'a str,
    #[serde(default)]
    content: Option<serde_json::Value>,
    #[serde(default)]
    error: Option<serde_json::Value>,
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

    pub fn cached(&self) -> &TranscriptSummary {
        &self.summary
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

fn push_turn(summary: &mut TranscriptSummary, role: &str, text: String, status: &str, tools: Vec<String>) {
    let trimmed = text.trim();
    if trimmed.is_empty() && tools.is_empty() {
        return;
    }
    let clipped = if trimmed.chars().count() > MAX_TURN_TEXT_CHARS {
        let mut s: String = trimmed.chars().take(MAX_TURN_TEXT_CHARS).collect();
        s.push_str("…");
        s
    } else {
        trimmed.to_string()
    };
    if summary.recent_turns.len() >= MAX_RECENT_TURNS {
        let drop_n = summary.recent_turns.len() - MAX_RECENT_TURNS + 1;
        summary.recent_turns.drain(0..drop_n);
    }
    summary.recent_turns.push(TranscriptTurn {
        role: role.to_string(),
        text: clipped,
        status: status.to_string(),
        tools,
    });
}

fn extract_claude_content(msg: &serde_json::Value) -> (String, Vec<String>, bool) {
    let mut texts = Vec::new();
    let mut tools = Vec::new();
    let mut has_tool_result = false;
    match msg.get("content") {
        Some(serde_json::Value::String(s)) => {
            if !s.trim().is_empty() {
                texts.push(s.clone());
            }
        }
        Some(serde_json::Value::Array(arr)) => {
            for item in arr {
                let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match kind {
                    "text" => {
                        if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                            if !t.trim().is_empty() {
                                texts.push(t.to_string());
                            }
                        }
                    }
                    "tool_use" => {
                        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                            tools.push(name.to_string());
                        }
                    }
                    "tool_result" => {
                        has_tool_result = true;
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    (texts.join("\n"), tools, has_tool_result)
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

        // Fast-path 1: Antigravity (`agy`) transcript records
        let is_agy_user = memchr::memmem::find(line, b"\"USER_INPUT\"").is_some();
        let is_agy_reply =
            !is_agy_user && memchr::memmem::find(line, b"\"PLANNER_RESPONSE\"").is_some();
        if is_agy_user || is_agy_reply {
            if let Ok(rec) = serde_json::from_slice::<RawAgyLine<'_>>(line) {
                summary.last_step_index = rec.step_index;
                summary.last_status.clear();
                summary.last_status.push_str(rec.status);
                summary.truncated = !rec.truncated_fields.is_empty();
                let txt = rec
                    .content
                    .and_then(|v| match v {
                        serde_json::Value::String(s) => Some(s),
                        serde_json::Value::Object(obj) => obj
                            .get("response")
                            .or_else(|| obj.get("text"))
                            .or_else(|| obj.get("user_response"))
                            .and_then(|x| x.as_str())
                            .map(str::to_string),
                        _ => None,
                    })
                    .unwrap_or_default();
                if rec.kind == "USER_INPUT" {
                    if !txt.is_empty() {
                        summary.last_user_prompt = txt.clone();
                    }
                    summary.in_progress = true;
                    summary.pending_question.clear();
                    push_turn(summary, "user", txt, rec.status, Vec::new());
                } else if rec.kind == "PLANNER_RESPONSE" {
                    if !txt.is_empty() {
                        summary.last_reply = txt.clone();
                    }
                    if rec.status.eq_ignore_ascii_case("ERROR") {
                        let err_txt = rec
                            .error
                            .as_ref()
                            .and_then(|v| {
                                v.as_str()
                                    .map(str::to_string)
                                    .or_else(|| Some(v.to_string()))
                            })
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                if !txt.is_empty() {
                                    txt.clone()
                                } else {
                                    "PLANNER_RESPONSE ERROR".into()
                                }
                            });
                        summary.last_error = err_txt;
                        summary.in_progress = false;
                    } else {
                        let done = rec.status.eq_ignore_ascii_case("DONE")
                            || rec.status.eq_ignore_ascii_case("COMPLETED");
                        summary.in_progress = !done && !rec.status.is_empty();
                    }
                    push_turn(summary, "assistant", txt, rec.status, Vec::new());
                }
            }
            continue;
        }
        // Any other agy tool step (`RUN_COMMAND`, `VIEW_FILE`, `GENERIC`, etc.)
        if memchr::memmem::find(line, b"\"step_index\"").is_some() {
            if memchr::memmem::find(line, b"\"ERROR\"").is_some() {
                if let Ok(rec) = serde_json::from_slice::<RawAgyLine<'_>>(line) {
                    if rec.status.eq_ignore_ascii_case("ERROR") {
                        if let Some(ev) = rec.error.as_ref() {
                            let s = ev
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| ev.to_string());
                            if !s.trim().is_empty() {
                                summary.last_error = s;
                            }
                        }
                    }
                }
            }
            if memchr::memmem::find(line, b"\"RUNNING\"").is_some()
                || memchr::memmem::find(line, b"\"WAITING\"").is_some()
            {
                summary.in_progress = true;
            }
            continue;
        }

        // Fast-path 2: Claude Code (`claude`) JSONL (`"type":"user"` / `"type":"assistant"`)
        let is_cc_user = memchr::memmem::find(line, b"\"type\":\"user\"").is_some()
            || memchr::memmem::find(line, b"\"type\": \"user\"").is_some();
        let is_cc_asst = !is_cc_user
            && (memchr::memmem::find(line, b"\"type\":\"assistant\"").is_some()
                || memchr::memmem::find(line, b"\"type\": \"assistant\"").is_some());
        if is_cc_user || is_cc_asst {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) {
                let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
                if let Some(msg) = v.get("message") {
                    let (txt, tools, has_tool_result) = extract_claude_content(msg);
                    if kind == "user" {
                        if !has_tool_result && !txt.is_empty() {
                            summary.last_user_prompt = txt.clone();
                            push_turn(summary, "user", txt, "USER", Vec::new());
                        }
                        summary.in_progress = true;
                        summary.pending_question.clear();
                        summary.last_status = "WORKING".into();
                    } else if kind == "assistant" {
                        let stop_reason = msg
                            .get("stop_reason")
                            .and_then(|x| x.as_str())
                            .unwrap_or("");
                        if !txt.is_empty() {
                            summary.last_reply = txt.clone();
                        }
                        if tools.iter().any(|t| t == "AskUserQuestion") {
                            summary.pending_question = if !txt.is_empty() {
                                txt.clone()
                            } else {
                                "AskUserQuestion".into()
                            };
                        }
                        let still_running = stop_reason == "tool_use"
                            || (stop_reason.is_empty() && !tools.is_empty());
                        summary.in_progress = still_running;
                        summary.last_status = if still_running {
                            "TOOL_USE".into()
                        } else if !stop_reason.is_empty() {
                            stop_reason.to_ascii_uppercase()
                        } else {
                            "DONE".into()
                        };
                        push_turn(summary, "assistant", txt, &summary.last_status.clone(), tools);
                    }
                }
            }
            continue;
        }

        // Fast-path 3: Codex JSONL (`"role":"assistant"` / `"role":"user"`)
        if memchr::memmem::find(line, b"\"response_item\"").is_some()
            || memchr::memmem::find(line, b"\"event_msg\"").is_some()
        {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) {
                let payload = v.get("payload").unwrap_or(&v);
                let role = payload.get("role").and_then(|x| x.as_str()).unwrap_or("");
                if role == "user" || role == "assistant" {
                    let (txt, tools, _) = extract_claude_content(payload);
                    if role == "user" {
                        if !txt.is_empty() {
                            summary.last_user_prompt = txt.clone();
                        }
                        summary.in_progress = true;
                        push_turn(summary, "user", txt, "USER", Vec::new());
                    } else {
                        if !txt.is_empty() {
                            summary.last_reply = txt.clone();
                        }
                        summary.in_progress = !tools.is_empty();
                        summary.last_status = if tools.is_empty() { "DONE".into() } else { "TOOL_USE".into() };
                        push_turn(summary, "assistant", txt, &summary.last_status.clone(), tools);
                    }
                }
            }
        }
    }
}

/// Encodes a working directory into Claude Code's `~/.claude/projects/<slug>` directory name.
pub fn encode_claude_project_slug(work_dir: &str) -> String {
    let trimmed = work_dir.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "-".to_string();
    }
    trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn file_mtime_secs(path: &Path) -> i64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Discovers the live JSONL transcript path for a running PTY session.
///
/// Order of precision:
/// 1. Open file descriptors of the session process tree (`/proc/<pid>/fd/*`) pointing to
///    a transcript `.jsonl` (100% exact even with multiple concurrent sessions in the same dir!).
/// 2. Newest `.jsonl` modified after `started_unix - 2` in the agent's canonical log directory.
pub fn discover_session_transcript(
    home: &Path,
    agent: &str,
    work_dir: &str,
    child_pid: i32,
    started_ms: i64,
) -> Option<PathBuf> {
    let ag = agent.trim().to_ascii_lowercase();
    if ag == "shell" || ag.is_empty() {
        return None;
    }

    // 1. Inspect open file descriptors in `/proc/<pid>/fd` across descendant PIDs.
    #[cfg(target_os = "linux")]
    if child_pid > 1 {
        for pid in collect_fast_descendant_pids(child_pid as u32) {
            let fd_dir = format!("/proc/{pid}/fd");
            let Ok(rd) = fs::read_dir(&fd_dir) else {
                continue;
            };
            for ent in rd.flatten() {
                let Ok(target) = fs::read_link(ent.path()) else {
                    continue;
                };
                let s = target.to_string_lossy();
                if s.ends_with("transcript.jsonl")
                    || (s.contains("/.claude/projects/") && s.ends_with(".jsonl") && !s.contains("agent-"))
                    || (s.contains("/.codex/sessions/") && s.ends_with(".jsonl"))
                {
                    if target.is_file() {
                        return Some(target);
                    }
                }
            }
        }
    }

    let min_mtime = (started_ms / 1000).saturating_sub(2);

    // 2. Canonical directory scan by agent type (strictly bounded & fast).
    if ag == "claude" {
        let slug = encode_claude_project_slug(work_dir);
        let proj_dir = home.join(".claude/projects").join(slug);
        if let Ok(rd) = fs::read_dir(&proj_dir) {
            let mut best: Option<(i64, PathBuf)> = None;
            for ent in rd.flatten() {
                let p = ent.path();
                let fname = ent.file_name();
                let fs_name = fname.to_string_lossy();
                if !fs_name.ends_with(".jsonl") || fs_name.starts_with("agent-") {
                    continue;
                }
                let mt = file_mtime_secs(&p);
                if mt >= min_mtime && best.as_ref().map(|(b, _)| mt > *b).unwrap_or(true) {
                    best = Some((mt, p));
                }
            }
            if let Some((_, p)) = best {
                return Some(p);
            }
        }
    } else if ag == "agy" || ag.contains("antigravity") {
        let brain_dir = home.join(".gemini/antigravity-cli/brain");
        if let Ok(rd) = fs::read_dir(&brain_dir) {
            let mut best: Option<(i64, PathBuf)> = None;
            for ent in rd.flatten() {
                let tr = ent.path().join(".system_generated/logs/transcript.jsonl");
                if !tr.is_file() {
                    continue;
                }
                let mt = file_mtime_secs(&tr);
                if mt >= min_mtime && best.as_ref().map(|(b, _)| mt > *b).unwrap_or(true) {
                    best = Some((mt, tr));
                }
            }
            if let Some((_, p)) = best {
                return Some(p);
            }
        }
    }

    None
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
        assert!(!s1.in_progress);
        assert_eq!(s1.recent_turns.len(), 2);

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
        assert_eq!(s2.recent_turns.len(), 3);
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn incremental_reader_parses_claude_code_jsonl_and_in_progress() {
        let p = std::env::temp_dir().join(format!("srv-core-cc-{}.jsonl", std::process::id()));
        fs::write(
            &p,
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"fix the bug\"}}\n\
             {\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"stop_reason\":\"tool_use\",\"content\":[{\"type\":\"text\",\"text\":\"Checking file...\"},{\"type\":\"tool_use\",\"name\":\"Read\"}]}}\n",
        )
        .unwrap();

        let mut reader = IncrementalTranscriptReader::new();
        let s1 = reader.poll(&p).unwrap().clone();
        assert_eq!(s1.last_user_prompt, "fix the bug");
        assert!(s1.in_progress, "tool_use stop_reason must keep in_progress=true");

        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"message\":{{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{{\"type\":\"text\",\"text\":\"All fixed!\"}}]}}}}"
        )
        .unwrap();
        drop(f);

        let s2 = reader.poll(&p).unwrap().clone();
        assert!(!s2.in_progress, "end_turn must clear in_progress");
        assert_eq!(s2.last_reply, "All fixed!");
        assert_eq!(encode_claude_project_slug("/root/srv"), "-root-srv");
        let _ = fs::remove_file(&p);
    }
}
