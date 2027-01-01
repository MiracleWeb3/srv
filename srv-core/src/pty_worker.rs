//! Ultra-Low-RAM Native Linux PTY Worker Daemon (`srv-rs worker`).
//!
//! Directly replaces Go `srv-web` (15.1 MiB RSS idle), `srv-worker@*` (15+ MiB/worker),
//! and `srv-personal` (99.6 MiB RSS for 2–4 PTYs!):
//! - Native Linux `libc::openpty` + `setsid` + `TIOCSCTTY` + `TIOCSWINSZ`.
//! - Non-blocking `tokio::io::unix::AsyncFd` master reader feeding directly into our
//!   8-byte-cell `VtScreen` (`<900 KiB` total per 120×40 + 6000-line PTY, zero GC!).
//! - Event-driven `tokio::sync::Notify` for instant zero-polling `/api/sessions/wait`.
//! - Wire-compatible Unix-domain-socket HTTP/1.1 API serving `/api/sessions`,
//!   `/api/visible-sessions`, `/api/sessions/{id}/{output,input,resize,close}`,
//!   `/api/exec`, `/api/files*`, and `/api/system/stats`.

use crate::agent_bridge::{
    ask_batch, ask_session, collect_git_summary, detect_agent_ready_vt, detect_agent_working_vt,
    detect_trust_prompt, detect_waiting_approval, extract_ctx_pct, prepare_worktree,
    remove_worktree, resolve_session_selector, spawn_fleet, wait_sessions, AskBatchRequest,
    AskRequest, FleetRequest, WaitRequest, WorktreeSpec,
};
use crate::agents::{apply_agent_launch_options_ex, cached_owner_catalog_json, lookup_agent};
use crate::ansi::clean;
use crate::dirs::{list_dirs, list_files, preview_file, resolve_target_path, write_file_atomic};
use crate::exec_engine::{run_exec_request, ExecAPIRequest};
use crate::feedback::{
    format_events_digest, is_prompt_line_empty_for_wake, looks_like_question_reply,
    normalize_event_kind, truncate_chars, ChildEvent, EventIngestRequest, FeedbackConfigRequest,
    FeedbackHub, FeedbackPolicy, InboxAckRequest, InboxWaitRequest, DEFAULT_MAX_AUTO_WAKES,
    DEFAULT_STALL_SEC,
};
use crate::files::{build_merkle_manifest, surgical_replace, ShardedHashCache};
use crate::grants::{now_unix, random_hex, resolve_allowed_path, valid_worker_id};
use crate::proc_stats::{
    has_active_worker_child, inspect_process_tree, read_system_stats_cached, ProcessBrief,
};
use crate::real_vt::{build_real_wire_frame, RealStreamClientState, RealVt};
use crate::sound_packs::{
    catalog_response, delete_sound_pack, list_sound_packs, load_pack_manifest, serve_pack_bundle,
    serve_pack_clip,
};
use crate::transcript::{
    discover_session_transcript, IncrementalTranscriptReader, TranscriptTurn,
};
use crate::transfer::{
    serve_file_download, UploadCommitReq, UploadInitReq, UploadManager,
};
use crate::ws_frame::{
    build_ws_upgrade_response, read_ws_frame, write_ws_pong, write_ws_text, WsMessage,
};
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::unix::AsyncFd;
use tokio::net::UnixListener;
use tokio::sync::Notify;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchSpec {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub cols: usize,
    #[serde(default)]
    pub rows: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_session: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yolo: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_trust: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auto_approve: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deliver_after_ready: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree_repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree_branch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree_path: String,
    /// Bidirectional child→parent feedback mode: "auto" | "urgent" | "inbox" | "off" (default: "auto" when parent_session is set)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feedback: String,
    /// Auto-Answer Router policy attached to child events delivered to parent
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feedback_hint: String,
    /// Stall threshold in seconds for child agent watchdog (0 = default 180s when feedback enabled)
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub stall_sec: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionGroundTruth {
    pub state: String, // "booting" | "working" | "waiting" | "ready" | "exited"
    pub busy: bool,
    pub waiting: bool,
    pub exited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub transcript_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_reply: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_user_prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pending_question: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub transcript_status: String,
    pub transcript_in_progress: bool,
    pub transcript_lines: u64,
    pub has_active_child: bool,
    pub rss_mb: f64,
    pub proc_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub procs: Vec<ProcessBrief>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_turns: Vec<TranscriptTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    #[serde(flatten)]
    pub launch: LaunchSpec,
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worker: String,
    pub started: i64,
    pub updated: i64,
    pub exited: bool,
    pub shell: bool,
    pub shared: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_signal: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_event_kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_event_summary: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub last_event_ts: i64,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub unread_child_events: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactSession {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub agent: String,
    pub dir: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worker: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub rss_mb: f64,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub procs: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_event_kind: String,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub unread_child_events: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_line: String,
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

struct PtyInner {
    info: SessionInfo,
    vt: RealVt,
    exited: bool,
    exit_code: Option<i32>,
    exit_signal: Option<i32>,
    seen_idempotency: HashSet<String>,
    transcript_path: Option<PathBuf>,
    transcript_reader: IncrementalTranscriptReader,
    last_transcript_probe: Option<Instant>,
    auto_approve: String,
    auto_trust: bool,
    last_auto_action: Option<Instant>,
    has_reached_ready: bool,
    feedback_policy: FeedbackPolicy,
    feedback_hint: String,
    stall_sec: u64,
}

pub struct PtySession {
    pub id: String,
    pub owner: String,
    pub child_pid: i32,
    pub home: PathBuf,
    master_fd: OwnedFd,
    inner: Mutex<PtyInner>,
    changed_tx: tokio::sync::watch::Sender<u64>,
    async_tx: tokio::sync::mpsc::Sender<String>,
}

impl PtySession {
    pub fn memory_bytes(&self) -> usize {
        self.inner.lock().unwrap().vt.total_memory_bytes()
    }

    #[inline]
    fn notify_changed(&self) {
        self.changed_tx.send_modify(|v| *v = v.wrapping_add(1));
    }

    pub fn subscribe_changed(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed_tx.subscribe()
    }

    pub async fn changed_notified(&self) {
        let mut rx = self.changed_tx.subscribe();
        let _ = rx.changed().await;
    }

    /// Non-blocking fire-and-forget prompt enqueue (`<20µs`, never blocks on settle sleep!).
    pub fn write_prompt_async(&self, text: &str, idempotency_key: &str) -> Result<()> {
        if text.is_empty() || text.len() > 4 * 1024 * 1024 {
            return Err(anyhow!("invalid prompt length"));
        }
        if !idempotency_key.is_empty() {
            let mut g = self.inner.lock().unwrap();
            if g.exited {
                return Err(anyhow!("process exited"));
            }
            if g.seen_idempotency.contains(idempotency_key) {
                return Ok(());
            }
            if g.seen_idempotency.len() > 512 {
                g.seen_idempotency.clear();
            }
            g.seen_idempotency.insert(idempotency_key.to_string());
        }
        match self.async_tx.try_send(text.to_string()) {
            Ok(()) => Ok(()),
            Err(_) => self.write_input("prompt", text, ""),
        }
    }

    pub fn set_name(&self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.chars().count() > 80 || trimmed.chars().any(|c| c.is_control()) {
            return Err(anyhow!("invalid session name"));
        }
        let mut g = self.inner.lock().unwrap();
        g.info.launch.name = trimmed.to_string();
        drop(g);
        self.notify_changed();
        Ok(())
    }

    pub fn redraw(&self) -> Result<()> {
        self.write_bytes(b"\x0c")?;
        if self.child_pid > 0 {
            unsafe {
                libc::kill(-self.child_pid, libc::SIGWINCH);
            }
        }
        Ok(())
    }

    pub fn write_bytes(&self, data: &[u8]) -> Result<()> {
        let fd = self.master_fd.as_raw_fd();
        let mut written = 0usize;
        while written < data.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    data[written..].as_ptr() as *const libc::c_void,
                    data.len() - written,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EAGAIN)
                    || err.raw_os_error() == Some(libc::EINTR)
                {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                return Err(err.into());
            }
            written += n as usize;
        }
        Ok(())
    }

    pub fn write_input(&self, input_type: &str, text: &str, idempotency_key: &str) -> Result<()> {
        if !idempotency_key.is_empty() {
            let mut g = self.inner.lock().unwrap();
            if g.seen_idempotency.contains(idempotency_key) {
                return Ok(());
            }
            if g.seen_idempotency.len() > 512 {
                g.seen_idempotency.clear();
            }
            g.seen_idempotency.insert(idempotency_key.to_string());
        }
        match input_type {
            "prompt" => {
                self.write_bytes(text.as_bytes())?;
                self.write_bytes(b"\r")
            }
            "paste" => {
                let mut payload = Vec::with_capacity(text.len() + 16);
                payload.extend_from_slice(b"\x1b[200~");
                payload.extend_from_slice(text.as_bytes());
                payload.extend_from_slice(b"\x1b[201~");
                self.write_bytes(&payload)
            }
            "fast_cmd" => {
                let mut payload = text.trim_end_matches(&['\r', '\n'][..]).as_bytes().to_vec();
                payload.push(b'\n');
                self.write_bytes(&payload)
            }
            "key" => {
                let seq: &[u8] = match text {
                    "Enter" => b"\r",
                    "Esc" => b"\x1b",
                    "Ctrl+C" => b"\x03",
                    "Tab" => b"\t",
                    "⇧Tab" => b"\x1b[Z",
                    "Backspace" => b"\x7f",
                    "↑" => b"\x1b[A",
                    "↓" => b"\x1b[B",
                    "→" => b"\x1b[C",
                    "←" => b"\x1b[D",
                    "y" => b"y",
                    "n" => b"n",
                    "Ctrl+D" => b"\x04",
                    "Ctrl+Z" => b"\x1a",
                    "Space" => b" ",
                    _ => return Err(anyhow!("unknown key: {text}")),
                };
                self.write_bytes(seq)
            }
            _ => self.write_bytes(text.as_bytes()),
        }
    }

    /// Sends a POSIX signal (`SIGINT`, `SIGTERM`, `SIGKILL`, `SIGTSTP`, `SIGCONT`) to the session's process group.
    pub fn send_signal(&self, sig_name: &str) -> Result<&'static str> {
        if self.child_pid <= 1 {
            return Err(anyhow!("no active process"));
        }
        let (sig, canonical) = match sig_name.trim().to_ascii_uppercase().as_str() {
            "SIGINT" | "INT" | "2" => (libc::SIGINT, "SIGINT"),
            "SIGTERM" | "TERM" | "15" => (libc::SIGTERM, "SIGTERM"),
            "SIGKILL" | "KILL" | "9" => (libc::SIGKILL, "SIGKILL"),
            "SIGTSTP" | "TSTP" | "20" => (libc::SIGTSTP, "SIGTSTP"),
            "SIGCONT" | "CONT" | "18" => (libc::SIGCONT, "SIGCONT"),
            "SIGHUP" | "HUP" | "1" => (libc::SIGHUP, "SIGHUP"),
            other => return Err(anyhow!("unsupported signal: {other}")),
        };
        unsafe {
            let fg = libc::tcgetpgrp(self.master_fd.as_raw_fd());
            if fg > 1 && fg != self.child_pid && matches!(sig, libc::SIGINT | libc::SIGTSTP) {
                libc::kill(-fg, sig);
            } else {
                libc::kill(-self.child_pid, sig);
            }
        }
        Ok(canonical)
    }

    pub fn set_auto_approve(&self, mode: &str) -> Result<String> {
        let norm = match mode.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "false" | "none" => String::new(),
            "safe" => "safe".into(),
            "all" | "true" | "on" => "all".into(),
            other => return Err(anyhow!("auto_approve must be off, safe, or all (got {other:?})")),
        };
        let mut g = self.inner.lock().unwrap();
        g.auto_approve = norm.clone();
        g.info.launch.auto_approve = norm.clone();
        Ok(if norm.is_empty() { "off".into() } else { norm })
    }

    pub fn set_feedback_config(
        &self,
        feedback: Option<&str>,
        feedback_hint: Option<&str>,
        stall_sec: Option<u64>,
    ) -> (FeedbackPolicy, String, u64) {
        let mut g = self.inner.lock().unwrap();
        let has_parent = !g.info.launch.parent_session.is_empty();
        if let Some(fb) = feedback {
            let p = FeedbackPolicy::parse_for_session(fb, has_parent);
            g.feedback_policy = p;
            g.info.launch.feedback = p.as_str().to_string();
        }
        if let Some(hint) = feedback_hint {
            g.feedback_hint = hint.trim().to_string();
            g.info.launch.feedback_hint = g.feedback_hint.clone();
        }
        if let Some(sec) = stall_sec {
            g.stall_sec = sec;
            g.info.launch.stall_sec = sec;
        }
        (g.feedback_policy, g.feedback_hint.clone(), g.stall_sec)
    }

    pub fn feedback_settings(&self) -> (FeedbackPolicy, String, u64, String) {
        let g = self.inner.lock().unwrap();
        (
            g.feedback_policy,
            g.feedback_hint.clone(),
            g.stall_sec,
            g.info.launch.parent_session.clone(),
        )
    }

    pub fn tail_lines(&self, limit: usize) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        let mut plain = String::with_capacity(g.vt.cols() * g.vt.rows());
        g.vt.render_plain_into(&mut plain);
        let lines: Vec<String> = plain
            .lines()
            .map(|l| l.trim_end().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let start = lines.len().saturating_sub(limit);
        lines[start..].to_vec()
    }

    /// Computes 3-signal ground-truth state combining:
    /// 1. Kernel foreground process group (`tcgetpgrp`) + `/proc/<pid>/task/*/children` + VmRSS,
    /// 2. Live incremental JSONL agent transcript (`agy` / `claude` / `codex`),
    /// 3. Clean VT tail signals (boot splash, approval banners, spinners, `ctx_pct`).
    pub fn ground_truth(&self, include_procs: bool) -> SessionGroundTruth {
        let (
            exited,
            is_shell,
            agent,
            dir,
            started,
            updated,
            tail_lines,
            cached_tr_path,
            should_probe_tr,
            mut has_reached_ready,
        ) = {
            let g = self.inner.lock().unwrap();
            let is_shell = g.vt.shell_active || g.info.launch.agent.eq_ignore_ascii_case("shell");
            let mut plain = String::with_capacity(g.vt.cols() * g.vt.rows());
            g.vt.render_plain_into(&mut plain);
            let lines: Vec<String> = plain
                .lines()
                .map(|l| l.trim_end().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let start = lines.len().saturating_sub(24);
            let tail = lines[start..].to_vec();
            let should_probe = !is_shell
                && !g.exited
                && g.transcript_path.is_none()
                && g.last_transcript_probe
                    .map(|t| t.elapsed() >= Duration::from_millis(1500))
                    .unwrap_or(true);
            (
                g.exited,
                is_shell,
                g.info.launch.agent.clone(),
                g.info.launch.dir.clone(),
                g.info.started,
                g.info.updated,
                tail,
                g.transcript_path.clone(),
                should_probe,
                g.has_reached_ready,
            )
        };

        // 1. Kernel process/cgroup activity (outside inner mutex!)
        let fg_busy = if !exited && self.child_pid > 1 && is_shell {
            let fg = unsafe { libc::tcgetpgrp(self.master_fd.as_raw_fd()) };
            fg > 1 && fg != self.child_pid
        } else {
            false
        };
        let (procs, rss_mb) = if !exited && self.child_pid > 1 {
            inspect_process_tree(self.child_pid as u32)
        } else {
            (Vec::new(), 0.0)
        };
        let proc_count = procs.len();
        let has_active_child =
            fg_busy || has_active_worker_child(self.child_pid as u32, is_shell, &procs);

        // 2. Discover / incrementally poll live JSONL transcript
        let discovered_path = if should_probe_tr {
            discover_session_transcript(&self.home, &agent, &dir, self.child_pid, started)
        } else {
            None
        };
        let (tr_path_str, tr_summary) = {
            let mut g = self.inner.lock().unwrap();
            if should_probe_tr {
                g.last_transcript_probe = Some(Instant::now());
            }
            if let Some(p) = discovered_path {
                g.transcript_path = Some(p);
            }
            if let Some(ref p) = g.transcript_path.clone() {
                let _ = g.transcript_reader.poll(p);
                (
                    p.to_string_lossy().into_owned(),
                    Some(g.transcript_reader.cached().clone()),
                )
            } else if let Some(ref p) = cached_tr_path {
                let _ = g.transcript_reader.poll(p);
                (
                    p.to_string_lossy().into_owned(),
                    Some(g.transcript_reader.cached().clone()),
                )
            } else {
                (String::new(), None)
            }
        };

        let waiting = detect_waiting_approval(&tail_lines, is_shell, exited);
        let ctx_pct = extract_ctx_pct(&tail_lines);
        let now_ms = now_millis();
        let tr_lines = tr_summary.as_ref().map(|s| s.total_lines).unwrap_or(0);
        let tr_in_progress = tr_summary.as_ref().map(|s| s.in_progress).unwrap_or(false);

        // 3. Fuse all 3 signals into canonical state
        let state = if exited {
            "exited"
        } else if waiting {
            "waiting"
        } else if is_shell {
            if has_active_child {
                "working"
            } else {
                "ready"
            }
        } else {
            if !has_reached_ready {
                let ready_now = tr_lines > 0
                    || detect_agent_ready_vt(&agent, &tail_lines)
                    || (now_ms - started) > 30_000;
                if ready_now {
                    has_reached_ready = true;
                    if let Ok(mut g) = self.inner.lock() {
                        g.has_reached_ready = true;
                    }
                }
            }
            if !has_reached_ready {
                "booting"
            } else if tr_in_progress || has_active_child {
                "working"
            } else if detect_agent_working_vt(&tail_lines) && (now_ms - updated) < 6000 {
                "working"
            } else if (now_ms - updated) < 1200 && tr_lines == 0 {
                "working"
            } else {
                "ready"
            }
        };

        let busy = matches!(state, "booting" | "working");
        SessionGroundTruth {
            state: state.to_string(),
            busy,
            waiting,
            exited,
            ctx_pct,
            transcript_path: tr_path_str,
            last_reply: tr_summary
                .as_ref()
                .map(|s| s.last_reply.clone())
                .unwrap_or_default(),
            last_user_prompt: tr_summary
                .as_ref()
                .map(|s| s.last_user_prompt.clone())
                .unwrap_or_default(),
            last_error: tr_summary
                .as_ref()
                .map(|s| s.last_error.clone())
                .unwrap_or_default(),
            pending_question: tr_summary
                .as_ref()
                .map(|s| s.pending_question.clone())
                .unwrap_or_default(),
            transcript_status: tr_summary
                .as_ref()
                .map(|s| s.last_status.clone())
                .unwrap_or_default(),
            transcript_in_progress: tr_in_progress,
            transcript_lines: tr_lines,
            has_active_child,
            rss_mb,
            proc_count,
            procs: if include_procs { procs } else { Vec::new() },
            recent_turns: tr_summary
                .map(|s| s.recent_turns)
                .unwrap_or_default(),
        }
    }

    pub fn resize(&self, cols: usize, rows: usize) -> Result<()> {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let ws = libc::winsize {
            ws_row: rows as u16,
            ws_col: cols as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master_fd.as_raw_fd(), libc::TIOCSWINSZ, &ws);
        }
        let mut g = self.inner.lock().unwrap();
        g.vt.resize(cols, rows);
        g.info.launch.cols = cols;
        g.info.launch.rows = rows;
        drop(g);
        self.notify_changed();
        Ok(())
    }

    pub fn snapshot_info(&self, with_preview: bool) -> SessionInfo {
        let g = self.inner.lock().unwrap();
        let mut info = g.info.clone();
        info.exited = g.exited;
        info.exit_code = g.exit_code;
        info.exit_signal = g.exit_signal;
        info.shell = g.vt.shell_active || info.launch.agent.eq_ignore_ascii_case("shell");
        if with_preview || (!info.shell && !info.exited) {
            let mut plain = String::with_capacity(g.vt.cols() * g.vt.rows());
            g.vt.render_plain_into(&mut plain);
            let lines: Vec<String> = plain
                .lines()
                .map(|l| l.trim_end().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let start = lines.len().saturating_sub(16);
            let tail = &lines[start..];
            info.waiting = detect_waiting_approval(tail, info.shell, info.exited);
            if with_preview {
                info.preview = tail.to_vec();
            }
        }
        info
    }

    pub fn compact_info(&self) -> CompactSession {
        let gt = self.ground_truth(false);
        let g = self.inner.lock().unwrap();
        let mut plain = String::with_capacity(2048);
        g.vt.render_plain_into(&mut plain);
        let last_line = plain
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|l| clean(l).into_owned())
            .unwrap_or_default();
        CompactSession {
            id: g.info.id.clone(),
            name: g.info.launch.name.clone(),
            agent: g.info.launch.agent.clone(),
            dir: g.info.launch.dir.clone(),
            worker: g.info.worker.clone(),
            state: gt.state,
            ctx_pct: gt.ctx_pct,
            rss_mb: gt.rss_mb,
            procs: gt.proc_count,
            parent_session: g.info.launch.parent_session.clone(),
            last_event_kind: String::new(),
            unread_child_events: 0,
            last_line,
        }
    }

    pub fn output_text(&self, max_lines: usize) -> String {
        let g = self.inner.lock().unwrap();
        g.vt.render_output_text(max_lines)
    }

    pub fn terminate(&self) {
        if self.child_pid > 0 {
            unsafe {
                libc::kill(-self.child_pid, libc::SIGKILL);
                libc::kill(self.child_pid, libc::SIGKILL);
            }
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|_| now_unix() * 1000)
}

fn should_enable_claude_srv_channel(home: &Path, argv: &[String]) -> bool {
    if let Ok(flag) = std::env::var("SRV_CLAUDE_CHANNELS") {
        let low = flag.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "0" | "false" | "off" | "no") {
            return false;
        }
    }
    if argv.iter().any(|a| {
        a == "--channels"
            || a == "--bare"
            || a == "-p"
            || a == "--print"
            || a == "--version"
            || a == "-v"
            || a == "--help"
            || a == "-h"
    }) {
        return false;
    }
    let cfg_path = home.join(".claude.json");
    let Ok(raw) = std::fs::read(&cfg_path) else {
        return false;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return false;
    };
    v.get("mcpServers")
        .and_then(|m| m.get("srv"))
        .is_some()
}

#[cfg(unix)]
fn set_nonblocking(fd: RawFd) -> Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// Pure-Rust PTY Session Hub + File Hash Cache + Non-PTY Exec Engine.
pub struct PtyHub {
    pub home: PathBuf,
    pub sessions: RwLock<HashMap<String, Arc<PtySession>>>,
    pub hash_cache: ShardedHashCache,
    pub uploads: UploadManager,
    pub events_notify: Notify,
    pub feedback: Arc<FeedbackHub>,
}

impl PtyHub {
    pub fn new(home: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            sessions: RwLock::new(HashMap::with_capacity(16)),
            hash_cache: ShardedHashCache::new(),
            uploads: UploadManager::new(),
            events_notify: Notify::new(),
            feedback: Arc::new(FeedbackHub::new()),
        })
    }

    /// Publishes a child event into `FeedbackHub`, wakes `/api/events` UI subscribers,
    /// and schedules Safe PTY Wake-Up for the parent session when eligible.
    pub fn emit_child_event(self: &Arc<Self>, ev: ChildEvent) -> Option<ChildEvent> {
        let published = self.feedback.push_event(ev)?;
        self.events_notify.notify_waiters();
        if !published.parent_id.is_empty() {
            self.schedule_parent_wake(published.parent_id.clone());
        }
        Some(published)
    }

    /// Event-driven, debounce-coalesced Safe PTY Wake-Up for an idle parent session.
    /// Automatically yields to Claude `--channels` when a live MCP channel subscriber is active,
    /// and NEVER injects while a human is typing or an interactive modal/approval is open.
    pub fn schedule_parent_wake(self: &Arc<Self>, parent_id: String) {
        if parent_id.is_empty() || !self.feedback.try_acquire_wake_slot(&parent_id) {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move {
            struct WakeGuard<'a> {
                hub: &'a PtyHub,
                parent_id: &'a str,
            }
            impl<'a> Drop for WakeGuard<'a> {
                fn drop(&mut self) {
                    self.hub.feedback.release_wake_slot(self.parent_id);
                }
            }
            let _guard = WakeGuard {
                hub: &hub,
                parent_id: &parent_id,
            };

            // Coalesce bursty events from parallel fleet workers into one clean digest.
            tokio::time::sleep(Duration::from_millis(900)).await;

            // Wait up to 20s for the parent PTY to become cleanly idle and safe to inject.
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                // If Claude's native MCP channel subscriber is live, never double-deliver via PTY!
                if hub.feedback.is_channel_active(&parent_id) {
                    return;
                }
                let Some(parent) = hub.get(&parent_id) else {
                    return;
                };
                let p_snap = parent.snapshot_info(false);
                if p_snap.exited {
                    return;
                }

                // Check if any undelivered events still qualify for PTY wake-up
                let pending = hub.feedback.list_inbox(&parent_id, true, &[]);
                let has_wakeable = pending.iter().any(|ev| {
                    let policy = hub
                        .get(&ev.child_id)
                        .map(|c| c.feedback_settings().0)
                        .unwrap_or(FeedbackPolicy::Auto);
                    policy.should_pty_wake(&ev.kind)
                        && hub
                            .feedback
                            .can_auto_wake(&parent_id, &ev.child_id, DEFAULT_MAX_AUTO_WAKES)
                });
                if !has_wakeable {
                    return;
                }

                let gt = parent.ground_truth(false);
                let human_quiet = hub.feedback.seconds_since_human_input(&parent_id) >= 3.0;
                let tail = parent.tail_lines(14);
                let prompt_empty =
                    is_prompt_line_empty_for_wake(&tail, &p_snap.launch.agent);

                if gt.state == "ready" && human_quiet && prompt_empty {
                    let batch =
                        hub.feedback
                            .drain_wakeable(&parent_id, DEFAULT_MAX_AUTO_WAKES, |ev| {
                                let policy = hub
                                    .get(&ev.child_id)
                                    .map(|c| c.feedback_settings().0)
                                    .unwrap_or(FeedbackPolicy::Auto);
                                policy.should_pty_wake(&ev.kind)
                            });
                    if batch.is_empty() {
                        return;
                    }
                    let digest = format_events_digest(&batch, true);
                    if parent.write_prompt_async(&digest, "").is_err() {
                        let seqs: Vec<u64> = batch.iter().map(|e| e.seq).collect();
                        hub.feedback.restore_undelivered(&parent_id, &seqs);
                    } else {
                        let mut counted = HashSet::new();
                        for ev in &batch {
                            if counted.insert(ev.child_id.clone()) {
                                hub.feedback.record_auto_wake(&parent_id, &ev.child_id);
                            }
                        }
                        hub.events_notify.notify_waiters();
                    }
                    return;
                }

                if Instant::now() >= deadline {
                    return;
                }
                let rem = deadline.saturating_duration_since(Instant::now());
                tokio::select! {
                    _ = parent.changed_notified() => {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    _ = tokio::time::sleep(rem.min(Duration::from_millis(800))) => {}
                }
            }
        });
    }

    /// Spawns a real Linux PTY session via `libc::openpty` + `fork/exec` with zero GC overhead.
    pub fn spawn_session(self: &Arc<Self>, spec: LaunchSpec, owner: String) -> Result<Arc<PtySession>> {
        self.spawn_session_with_id(spec, owner, None)
    }

    pub fn spawn_session_with_id(
        self: &Arc<Self>,
        mut spec: LaunchSpec,
        owner: String,
        fixed_id: Option<String>,
    ) -> Result<Arc<PtySession>> {
        if spec.cols == 0 {
            spec.cols = 120;
        }
        if spec.rows == 0 {
            spec.rows = 40;
        }
        spec.cols = spec.cols.clamp(20, 240);
        spec.rows = spec.rows.clamp(6, 240);
        if spec.host.is_empty() {
            spec.host = "local".into();
        }
        if spec.agent.is_empty() {
            spec.agent = "shell".into();
        }
        let work_dir = if spec.dir.is_empty() || spec.dir == "~" {
            self.home.clone()
        } else if let Some(rest) = spec.dir.strip_prefix("~/") {
            self.home.join(rest)
        } else if Path::new(&spec.dir).is_absolute() {
            PathBuf::from(&spec.dir)
        } else {
            self.home.join(&spec.dir)
        };
        if !work_dir.is_dir() {
            return Err(anyhow!("working directory does not exist: {}", work_dir.display()));
        }
        spec.dir = work_dir.to_string_lossy().into_owned();

        let defer_prompt = spec.deliver_after_ready
            && !spec.prompt.trim().is_empty()
            && !spec.agent.eq_ignore_ascii_case("shell");
        let (prog, mut argv): (String, Vec<String>) = if !spec.args.is_empty() {
            (spec.args[0].clone(), spec.args[1..].to_vec())
        } else if spec.agent.eq_ignore_ascii_case("shell") {
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            let sh = if Path::new(&sh).is_file() {
                sh
            } else {
                "/bin/sh".into()
            };
            (sh, vec!["-i".into()])
        } else {
            let base = lookup_agent(&spec.agent)
                .map(|a| a.command)
                .unwrap_or_else(|| vec![spec.agent.clone()]);
            let (full_argv, _) = apply_agent_launch_options_ex(
                &spec.agent,
                &base,
                &spec.model,
                &spec.effort,
                &spec.prompt,
                spec.yolo,
                defer_prompt,
            );
            if full_argv.is_empty() {
                (spec.agent.clone(), Vec::new())
            } else {
                (full_argv[0].clone(), full_argv[1..].to_vec())
            }
        };

        let is_claude_launch = spec.agent.eq_ignore_ascii_case("claude")
            || prog == "claude"
            || prog.ends_with("/claude");
        // Auto-wire Claude Code native MCP push channel (`--channels server:srv`) whenever `srv`
        // MCP is registered in `~/.claude.json` and the launch is interactive (opt-out via `SRV_CLAUDE_CHANNELS=0`).
        if is_claude_launch && should_enable_claude_srv_channel(&self.home, &argv) {
            let mut next = Vec::with_capacity(argv.len() + 2);
            next.push("--channels".into());
            next.push("server:srv".into());
            next.extend(argv);
            argv = next;
        }

        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let mut ws = libc::winsize {
            ws_row: spec.rows as u16,
            ws_col: spec.cols as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut ws,
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }

        // Dup master FD for the async reader task; keep one owned master FD on PtySession for writes/ioctl.
        let read_fd = unsafe { libc::dup(master) };
        if read_fd < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(err.into());
        }
        set_nonblocking(master)?;
        set_nonblocking(read_fd)?;

        let id = fixed_id.unwrap_or_else(|| random_hex(16));
        let need_root_sandbox = is_claude_launch
            && unsafe { libc::geteuid() == 0 }
            && std::env::var_os("IS_SANDBOX").is_none();
        let c_sandbox_k = CString::new("IS_SANDBOX").unwrap();
        let c_sandbox_v = CString::new("1").unwrap();
        let c_prog = CString::new(prog.as_str())?;
        let mut c_args: Vec<CString> = Vec::with_capacity(argv.len() + 1);
        c_args.push(c_prog.clone());
        for a in &argv {
            c_args.push(CString::new(a.as_str())?);
        }
        let mut c_ptrs: Vec<*const libc::c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        c_ptrs.push(std::ptr::null());
        let c_dir = CString::new(work_dir.to_string_lossy().as_bytes())?;
        let c_term_k = CString::new("TERM").unwrap();
        let c_term_v = CString::new("xterm-256color").unwrap();
        let c_path_k = CString::new("PATH").unwrap();
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let mut path_parts: Vec<String> = Vec::new();
        for extra in [
            self.home.join(".local/bin"),
            self.home.join(".cargo/bin"),
            self.home.join(".opencode/bin"),
            self.home.join(".npm-global/bin"),
            PathBuf::from("/usr/local/lib/srv-web/agents"),
        ] {
            let s = extra.to_string_lossy().into_owned();
            if extra.is_dir() && !cur_path.split(':').any(|p| p == s) && !path_parts.contains(&s) {
                path_parts.push(s);
            }
        }
        if !cur_path.is_empty() {
            path_parts.push(cur_path);
        }
        let c_path_v = CString::new(path_parts.join(":")).ok();
        let c_sid_k = CString::new("SRV_SESSION_ID").unwrap();
        let c_sid_v = CString::new(id.as_str())?;
        let c_owner_k = CString::new("SRV_SESSION_OWNER").unwrap();
        let c_owner_v = if !owner.is_empty() {
            Some(CString::new(owner.as_str())?)
        } else {
            None
        };
        let c_parent_k = CString::new("SRV_PARENT_SESSION_ID").unwrap();
        let c_parent_v = if !spec.parent_session.is_empty() {
            Some(CString::new(spec.parent_session.as_str())?)
        } else {
            None
        };
        let mut c_extra_env: Vec<(CString, CString)> = Vec::with_capacity(spec.env.len());
        for (k, v) in &spec.env {
            let kt = k.trim();
            if kt.is_empty() || kt.contains('=') || kt.bytes().any(|b| b == 0) {
                continue;
            }
            if let (Ok(ck), Ok(cv)) = (CString::new(kt), CString::new(v.as_str())) {
                c_extra_env.push((ck, cv));
            }
        }

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(read_fd);
                libc::close(slave);
            }
            return Err(err.into());
        }
        if pid == 0 {
            // Child process: detach session, attach controlling TTY, dup2 stdio, chdir, execvp!
            unsafe {
                libc::close(master);
                libc::close(read_fd);
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                let _ = libc::chdir(c_dir.as_ptr());
                let prev_umask = libc::umask(0o022);
                if prev_umask != 0o077 {
                    libc::umask(prev_umask);
                }
                libc::setenv(c_term_k.as_ptr(), c_term_v.as_ptr(), 1);
                if let Some(ref v) = c_path_v {
                    libc::setenv(c_path_k.as_ptr(), v.as_ptr(), 1);
                }
                libc::setenv(c_sid_k.as_ptr(), c_sid_v.as_ptr(), 1);
                if let Some(ref v) = c_owner_v {
                    libc::setenv(c_owner_k.as_ptr(), v.as_ptr(), 1);
                } else {
                    libc::unsetenv(c_owner_k.as_ptr());
                }
                if let Some(ref v) = c_parent_v {
                    libc::setenv(c_parent_k.as_ptr(), v.as_ptr(), 1);
                } else {
                    libc::unsetenv(c_parent_k.as_ptr());
                }
                if need_root_sandbox {
                    libc::setenv(c_sandbox_k.as_ptr(), c_sandbox_v.as_ptr(), 1);
                }
                for (ck, cv) in &c_extra_env {
                    libc::setenv(ck.as_ptr(), cv.as_ptr(), 1);
                }
                libc::execvp(c_prog.as_ptr(), c_ptrs.as_ptr());
                libc::_exit(127);
            }
        }

        // Parent closes slave FD immediately so EOF triggers cleanly on child exit.
        unsafe {
            libc::close(slave);
        }

        let now = now_millis();
        let has_parent = !spec.parent_session.trim().is_empty();
        let feedback_policy = FeedbackPolicy::parse_for_session(&spec.feedback, has_parent);
        if has_parent && spec.feedback.trim().is_empty() {
            spec.feedback = feedback_policy.as_str().to_string();
        }
        let feedback_hint = spec.feedback_hint.trim().to_string();
        let stall_sec = if spec.stall_sec > 0 {
            spec.stall_sec
        } else if feedback_policy.is_enabled() {
            DEFAULT_STALL_SEC
        } else {
            0
        };
        let info = SessionInfo {
            launch: spec.clone(),
            id: id.clone(),
            worker: owner.clone(),
            started: now,
            updated: now,
            exited: false,
            shell: spec.agent.eq_ignore_ascii_case("shell"),
            shared: false,
            preview: Vec::new(),
            waiting: false,
            revision: random_hex(8),
            exit_code: None,
            exit_signal: None,
            last_event_kind: String::new(),
            last_event_summary: String::new(),
            last_event_ts: 0,
            unread_child_events: 0,
        };

        let is_shell_launch = spec.agent.eq_ignore_ascii_case("shell");
        let auto_approve_norm = match spec.auto_approve.trim().to_ascii_lowercase().as_str() {
            "safe" => "safe".to_string(),
            "all" | "on" | "true" => "all".to_string(),
            _ => String::new(),
        };
        let auto_trust_flag = spec.auto_trust;
        let deferred_prompt = if defer_prompt {
            Some(spec.prompt.clone())
        } else if is_shell_launch && !spec.prompt.trim().is_empty() {
            Some(spec.prompt.clone())
        } else {
            None
        };

        let (async_tx, mut async_rx) = tokio::sync::mpsc::channel::<String>(64);
        let (changed_tx, _changed_rx_keepalive) = tokio::sync::watch::channel(0u64);
        let sess = Arc::new(PtySession {
            id: id.clone(),
            owner,
            child_pid: pid,
            home: self.home.clone(),
            master_fd: unsafe { OwnedFd::from_raw_fd(master) },
            inner: Mutex::new(PtyInner {
                info,
                vt: RealVt::new(spec.cols, spec.rows, 6000),
                exited: false,
                exit_code: None,
                exit_signal: None,
                seen_idempotency: HashSet::new(),
                transcript_path: None,
                transcript_reader: IncrementalTranscriptReader::new(),
                last_transcript_probe: None,
                auto_approve: auto_approve_norm,
                auto_trust: auto_trust_flag,
                last_auto_action: None,
                has_reached_ready: is_shell_launch,
                feedback_policy,
                feedback_hint,
                stall_sec,
            }),
            changed_tx,
            async_tx,
        });

        // Event-driven deferred prompt delivery (`deliver_after_ready: true` or shell initial prompt):
        // waits cleanly until the agent transitions out of `booting` into `ready`, then injects prompt.
        if let Some(prompt_to_send) = deferred_prompt {
            let sess_del = sess.clone();
            tokio::spawn(async move {
                let deadline = Instant::now() + Duration::from_secs(60);
                while Instant::now() < deadline {
                    let gt = sess_del.ground_truth(false);
                    if gt.exited {
                        return;
                    }
                    if gt.state == "ready" {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        let _ = sess_del.write_prompt_async(&prompt_to_send, "");
                        return;
                    }
                    tokio::select! {
                        _ = sess_del.changed_notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(150)) => {}
                    }
                }
            });
        }

        // Per-session FIFO async prompt drain task (non-blocking wait: false ask delivery)
        let sess_async = sess.clone();
        tokio::spawn(async move {
            while let Some(text) = async_rx.recv().await {
                let (exited, is_shell) = {
                    let g = sess_async.inner.lock().unwrap();
                    (g.exited, g.info.shell || g.info.launch.agent.eq_ignore_ascii_case("shell"))
                };
                if exited {
                    break;
                }
                if is_shell {
                    let _ = sess_async.write_input("fast_cmd", &text, "");
                } else {
                    if sess_async.write_input("paste", &text, "").is_ok() {
                        tokio::time::sleep(Duration::from_millis(35)).await;
                        let _ = sess_async.write_bytes(b"\r");
                    }
                }
            }
        });

        self.sessions.write().unwrap().insert(id, sess.clone());
        self.events_notify.notify_waiters();

        // Spawn async non-blocking PTY master reader task (feeds directly into VtScreen!)
        let sess_reader = sess.clone();
        let hub_reader = self.clone();
        tokio::spawn(async move {
            let owned_read = unsafe { OwnedFd::from_raw_fd(read_fd) };
            #[allow(deprecated)]
            let Ok(async_fd) = AsyncFd::new(owned_read) else {
                return;
            };
            let mut buf = [0u8; 32768];
            loop {
                let Ok(mut guard) = async_fd.readable().await else {
                    break;
                };
                match guard.try_io(|inner| {
                    let n = unsafe {
                        libc::read(
                            inner.as_raw_fd(),
                            buf.as_mut_ptr() as *mut libc::c_void,
                            buf.len(),
                        )
                    };
                    if n < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(n as usize)
                    }
                }) {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        let (pty_replies, auto_bytes) = {
                            let mut g = sess_reader.inner.lock().unwrap();
                            let replies = g.vt.feed(&buf[..n]);
                            g.info.updated = now_millis();
                            let mut auto_send: Option<&'static [u8]> = None;
                            let want_auto = (g.auto_trust || !g.auto_approve.is_empty())
                                && !g.exited
                                && !g.info.shell
                                && g.last_auto_action
                                    .map(|t| t.elapsed() >= Duration::from_millis(1500))
                                    .unwrap_or(true);
                            if want_auto {
                                let mut plain = String::with_capacity(2048);
                                g.vt.render_plain_into(&mut plain);
                                let tail: Vec<String> = plain
                                    .lines()
                                    .map(|l| l.trim_end().to_string())
                                    .filter(|l| !l.is_empty())
                                    .rev()
                                    .take(14)
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .collect();
                                if g.auto_trust
                                    && (now_millis() - g.info.started) < 45_000
                                    && detect_trust_prompt(&tail)
                                {
                                    g.last_auto_action = Some(Instant::now());
                                    auto_send = Some(b"\r");
                                } else if !g.auto_approve.is_empty()
                                    && detect_waiting_approval(&tail, false, false)
                                {
                                    let joined = tail.join("\n").to_ascii_lowercase();
                                    let is_destructive = joined.contains("rm -rf")
                                        || joined.contains("drop table")
                                        || joined.contains("force push")
                                        || joined.contains("git push --force")
                                        || joined.contains("format ")
                                        || joined.contains("mkfs");
                                    if g.auto_approve == "all" || !is_destructive {
                                        g.last_auto_action = Some(Instant::now());
                                        auto_send = if joined.contains("(y/n)") || joined.contains("[y/n]") {
                                            Some(b"y\r")
                                        } else {
                                            Some(b"\r")
                                        };
                                    }
                                }
                            }
                            (replies, auto_send)
                        };
                        for reply in pty_replies {
                            let _ = sess_reader.write_bytes(reply.as_bytes());
                        }
                        if let Some(ab) = auto_bytes {
                            let _ = sess_reader.write_bytes(ab);
                        }
                        sess_reader.notify_changed();
                    }
                    Ok(Err(_)) => break,
                    Err(_would_block) => continue,
                }
            }
            // Reap child without blocking the Tokio runtime threads, capturing real exit code / signal.
            let cpid = sess_reader.child_pid;
            let raw_status = tokio::task::spawn_blocking(move || -> libc::c_int {
                let mut status: libc::c_int = 0;
                unsafe {
                    libc::waitpid(cpid, &mut status, 0);
                }
                status
            })
            .await
            .unwrap_or(0);
            let exit_code = if libc::WIFEXITED(raw_status) {
                Some(libc::WEXITSTATUS(raw_status))
            } else {
                None
            };
            let exit_signal = if libc::WIFSIGNALED(raw_status) {
                Some(libc::WTERMSIG(raw_status))
            } else {
                None
            };
            let (child_name, child_agent, parent_id, policy, fb_hint, tail_summary) = {
                let mut g = sess_reader.inner.lock().unwrap();
                g.exited = true;
                g.exit_code = exit_code;
                g.exit_signal = exit_signal;
                g.info.exited = true;
                g.info.exit_code = exit_code;
                g.info.exit_signal = exit_signal;
                g.info.updated = now_millis();
                let mut plain = String::with_capacity(1024);
                g.vt.render_plain_into(&mut plain);
                let tail: String = plain
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .rev()
                    .take(6)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    g.info.launch.name.clone(),
                    g.info.launch.agent.clone(),
                    g.info.launch.parent_session.clone(),
                    g.feedback_policy,
                    g.feedback_hint.clone(),
                    tail,
                )
            };
            sess_reader.notify_changed();
            hub_reader.events_notify.notify_waiters();

            if policy.is_enabled() && !parent_id.is_empty() {
                let crashed = exit_signal.is_some() || exit_code.map(|c| c != 0).unwrap_or(false);
                let kind = if crashed { "error" } else { "exited" };
                let summary = if let Some(sig) = exit_signal {
                    if sig == libc::SIGKILL {
                        "Child process killed by SIGKILL (possible OOM or external kill)".to_string()
                    } else {
                        format!("Child process terminated by signal {sig}")
                    }
                } else if let Some(code) = exit_code {
                    if code == 0 {
                        "Child session exited cleanly (code 0)".to_string()
                    } else {
                        format!("Child session exited with non-zero code {code}")
                    }
                } else {
                    "Child session exited".to_string()
                };
                hub_reader.emit_child_event(ChildEvent {
                    child_id: sess_reader.id.clone(),
                    child_name,
                    child_agent,
                    parent_id,
                    kind: kind.into(),
                    source: "pty_exit".into(),
                    summary,
                    detail: truncate_chars(&tail_summary, 700),
                    exit_code,
                    signal: exit_signal,
                    feedback_hint: fb_hint,
                    dedup_key: format!("pty_exit:{}:{kind}", sess_reader.id),
                    ..Default::default()
                });
            }
        });

        // Daemon-side catch-all feedback watcher for child sessions: catches approval prompts,
        // transcript errors/turns (when hooks aren't installed), and silent stalls with zero idle CPU.
        if has_parent && feedback_policy.is_enabled() {
            let sess_watch = sess.clone();
            let hub_watch = self.clone();
            tokio::spawn(async move {
                let mut rx = sess_watch.subscribe_changed();
                let mut prev_waiting = false;
                let mut prev_in_progress = false;
                let mut last_tr_lines: u64 = 0;
                let mut last_reply_seen = String::new();
                let mut last_error_seen = String::new();
                let mut last_q_seen = String::new();
                let mut last_progress_at = Instant::now();
                let mut stalled_reported = false;

                loop {
                    let (policy, fb_hint, cur_stall_sec, parent_id) = sess_watch.feedback_settings();
                    if !policy.is_enabled() || parent_id.is_empty() {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        if sess_watch.snapshot_info(false).exited {
                            break;
                        }
                        continue;
                    }
                    let gt = sess_watch.ground_truth(false);
                    if gt.exited {
                        break;
                    }
                    let snap = sess_watch.snapshot_info(false);

                    // Track real progress for stall detection
                    if gt.transcript_lines != last_tr_lines {
                        last_tr_lines = gt.transcript_lines;
                        last_progress_at = Instant::now();
                        stalled_reported = false;
                    }

                    // 1. Transcript pending_question (e.g. AskUserQuestion caught without hook)
                    if !gt.pending_question.is_empty() && gt.pending_question != last_q_seen {
                        last_q_seen = gt.pending_question.clone();
                        tokio::time::sleep(Duration::from_millis(600)).await;
                        hub_watch.emit_child_event(ChildEvent {
                            child_id: sess_watch.id.clone(),
                            child_name: snap.launch.name.clone(),
                            child_agent: snap.launch.agent.clone(),
                            parent_id: parent_id.clone(),
                            kind: "question".into(),
                            source: "transcript".into(),
                            summary: truncate_chars(&gt.pending_question, 260),
                            detail: truncate_chars(&gt.pending_question, 900),
                            ctx_pct: gt.ctx_pct,
                            feedback_hint: fb_hint.clone(),
                            ..Default::default()
                        });
                    }

                    // 2. Transcript error detection (`PLANNER_RESPONSE ERROR` / tool errors)
                    if !gt.last_error.is_empty() && gt.last_error != last_error_seen {
                        last_error_seen = gt.last_error.clone();
                        hub_watch.emit_child_event(ChildEvent {
                            child_id: sess_watch.id.clone(),
                            child_name: snap.launch.name.clone(),
                            child_agent: snap.launch.agent.clone(),
                            parent_id: parent_id.clone(),
                            kind: "error".into(),
                            source: "transcript".into(),
                            summary: truncate_chars(&gt.last_error, 260),
                            detail: truncate_chars(&gt.last_error, 900),
                            ctx_pct: gt.ctx_pct,
                            feedback_hint: fb_hint.clone(),
                            ..Default::default()
                        });
                    }

                    // 3. VT approval / interactive choice banner catch-all (after 2s grace for auto_approve)
                    if gt.waiting && !prev_waiting {
                        prev_waiting = true;
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let recheck = sess_watch.ground_truth(false);
                        if recheck.waiting && !recheck.exited {
                            let tail = sess_watch.tail_lines(12);
                            let tail_str = tail.join("\n");
                            let low = tail_str.to_ascii_lowercase();
                            let kind = if low.contains("enter to select")
                                || low.contains("select an option")
                                || low.contains("choose an option")
                            {
                                "question"
                            } else {
                                "approval_needed"
                            };
                            let summary = tail
                                .iter()
                                .rev()
                                .find(|l| !l.trim().is_empty())
                                .cloned()
                                .unwrap_or_else(|| "Awaiting user input/approval".into());
                            hub_watch.emit_child_event(ChildEvent {
                                child_id: sess_watch.id.clone(),
                                child_name: snap.launch.name.clone(),
                                child_agent: snap.launch.agent.clone(),
                                parent_id: parent_id.clone(),
                                kind: kind.into(),
                                source: "vt".into(),
                                summary: truncate_chars(&summary, 260),
                                detail: truncate_chars(&tail_str, 900),
                                ctx_pct: recheck.ctx_pct,
                                feedback_hint: fb_hint.clone(),
                                ..Default::default()
                            });
                        }
                    } else if !gt.waiting {
                        prev_waiting = false;
                    }

                    // 4. Transcript turn completion fallback (yields 1.2s so native Stop hook wins when active)
                    if prev_in_progress
                        && !gt.transcript_in_progress
                        && !gt.last_reply.is_empty()
                        && gt.last_reply != last_reply_seen
                    {
                        last_reply_seen = gt.last_reply.clone();
                        let reply_snap = gt.last_reply.clone();
                        let ctx_snap = gt.ctx_pct;
                        let dir_snap = snap.launch.dir.clone();
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                        let is_q = looks_like_question_reply(&reply_snap);
                        let kind = if is_q { "question" } else { "turn_done" };
                        let git_stat = collect_git_summary(PathBuf::from(&dir_snap))
                            .await
                            .and_then(|g| g.get("diff_stat").and_then(|v| v.as_str()).map(str::to_string))
                            .unwrap_or_default();
                        let summary = reply_snap
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("Turn completed");
                        hub_watch.emit_child_event(ChildEvent {
                            child_id: sess_watch.id.clone(),
                            child_name: snap.launch.name.clone(),
                            child_agent: snap.launch.agent.clone(),
                            parent_id: parent_id.clone(),
                            kind: kind.into(),
                            source: "transcript".into(),
                            summary: truncate_chars(summary, 260),
                            detail: truncate_chars(&reply_snap, 1000),
                            ctx_pct: ctx_snap,
                            git_stat,
                            feedback_hint: fb_hint.clone(),
                            ..Default::default()
                        });
                    }
                    prev_in_progress = gt.transcript_in_progress;

                    // 5. Silent stall detection (working with zero VT/transcript progress for stall_sec)
                    if cur_stall_sec > 0
                        && gt.state == "working"
                        && !gt.has_active_child
                        && !stalled_reported
                        && last_progress_at.elapsed() >= Duration::from_secs(cur_stall_sec)
                    {
                        stalled_reported = true;
                        let tail = sess_watch.tail_lines(8).join("\n");
                        hub_watch.emit_child_event(ChildEvent {
                            child_id: sess_watch.id.clone(),
                            child_name: snap.launch.name.clone(),
                            child_agent: snap.launch.agent.clone(),
                            parent_id: parent_id.clone(),
                            kind: "stalled".into(),
                            source: "stall".into(),
                            summary: format!(
                                "No output or transcript progress for {}s while working",
                                cur_stall_sec
                            ),
                            detail: truncate_chars(&tail, 600),
                            ctx_pct: gt.ctx_pct,
                            feedback_hint: fb_hint.clone(),
                            dedup_key: format!("stall:{}:{}", sess_watch.id, last_tr_lines),
                            ..Default::default()
                        });
                    }

                    tokio::select! {
                        res = rx.changed() => {
                            if res.is_err() {
                                break;
                            }
                            last_progress_at = Instant::now();
                            stalled_reported = false;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                    }
                }
            });
        }

        Ok(sess)
    }

    pub fn get(&self, id: &str) -> Option<Arc<PtySession>> {
        self.sessions.read().unwrap().get(id).cloned()
    }

    pub fn list(&self, with_preview: bool) -> Vec<SessionInfo> {
        let sessions: Vec<Arc<PtySession>> = self.sessions.read().unwrap().values().cloned().collect();
        let mut out: Vec<SessionInfo> = sessions
            .into_iter()
            .map(|s| {
                let mut info = s.snapshot_info(with_preview);
                if let Some(badge) = self.feedback.latest_for_child(&info.id) {
                    info.last_event_kind = badge.kind;
                    info.last_event_summary = badge.summary;
                    info.last_event_ts = badge.ts_ms;
                }
                info.unread_child_events = self.feedback.unread_count_for_parent(&info.id);
                info
            })
            .collect();
        out.sort_by(|a, b| a.started.cmp(&b.started));
        out
    }

    pub fn list_compact(&self) -> Vec<CompactSession> {
        let sessions: Vec<Arc<PtySession>> = self.sessions.read().unwrap().values().cloned().collect();
        sessions
            .into_iter()
            .map(|s| {
                let mut c = s.compact_info();
                if let Some(badge) = self.feedback.latest_for_child(&c.id) {
                    c.last_event_kind = badge.kind;
                }
                c.unread_child_events = self.feedback.unread_count_for_parent(&c.id);
                c
            })
            .collect()
    }

    pub fn restart_session(
        self: &Arc<Self>,
        id: &str,
        to_shell: bool,
    ) -> Result<Arc<PtySession>> {
        let Some(old) = self.get(id) else {
            return Err(anyhow!("not found"));
        };
        let (mut spec, owner) = {
            let g = old.inner.lock().unwrap();
            (g.info.launch.clone(), old.owner.clone())
        };
        if to_shell {
            spec.agent = "shell".into();
            spec.args.clear();
            spec.prompt.clear();
        }
        old.terminate();
        self.spawn_session_with_id(spec, owner, Some(id.to_string()))
    }

    pub fn close(&self, id: &str) -> bool {
        if let Some(sess) = self.sessions.write().unwrap().remove(id) {
            sess.terminate();
            self.feedback.remove_session_state(id);
            self.events_notify.notify_waiters();
            true
        } else {
            false
        }
    }

    /// Resolves `(parent_session_id, owner)` for a Unix socket caller PID by walking its
    /// kernel-verified ancestor PID chain against active PTY sessions, with a fallback to
    /// `/proc/<pid>/environ` (`SRV_SESSION_ID` / `SRV_SESSION_OWNER`) for reparented children.
    pub fn resolve_caller_session(&self, peer_pid: i32) -> Option<(String, String)> {
        if peer_pid <= 1 || peer_pid == std::process::id() as i32 {
            return None;
        }
        let pid_map: HashMap<i32, (String, String)> = {
            let g = self.sessions.read().unwrap();
            g.values()
                .filter(|s| s.child_pid > 0)
                .map(|s| (s.child_pid, (s.id.clone(), s.owner.clone())))
                .collect()
        };

        if !pid_map.is_empty() {
            let mut cur = peer_pid;
            for _ in 0..64 {
                if let Some(found) = pid_map.get(&cur) {
                    return Some(found.clone());
                }
                let Some(ppid) = read_proc_ppid(cur) else {
                    break;
                };
                if ppid <= 1 || ppid == cur {
                    break;
                }
                cur = ppid;
            }
        }

        // Fallback for detached/reparented subprocesses (setsid / nohup / double-fork)
        let (env_sid, env_owner) = read_proc_srv_env(peer_pid);
        if let Some(ref sid) = env_sid {
            if let Some(sess) = self.get(sid) {
                return Some((sess.id.clone(), sess.owner.clone()));
            }
        }
        if let Some(owner) = env_owner {
            if valid_worker_id(&owner) {
                return Some((env_sid.unwrap_or_default(), owner));
            }
        }
        None
    }
}

fn read_proc_ppid(pid: i32) -> Option<i32> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = raw.rfind(')')?;
    let after = raw.get(rparen + 1..)?.trim_start();
    // Fields after "(comm)": state(0) ppid(1) pgrp(2) session(3) ...
    after.split_whitespace().nth(1)?.parse::<i32>().ok()
}

fn read_proc_srv_env(pid: i32) -> (Option<String>, Option<String>) {
    let Ok(raw) = std::fs::read(format!("/proc/{pid}/environ")) else {
        return (None, None);
    };
    let mut sid = None;
    let mut owner = None;
    for entry in raw.split(|&b| b == 0) {
        if let Some(v) = entry.strip_prefix(b"SRV_SESSION_ID=") {
            let s = String::from_utf8_lossy(v).trim().to_string();
            if !s.is_empty() {
                sid = Some(s);
            }
        } else if let Some(v) = entry.strip_prefix(b"SRV_SESSION_OWNER=") {
            let s = String::from_utf8_lossy(v).trim().to_string();
            if !s.is_empty() {
                owner = Some(s);
            }
        }
    }
    (sid, owner)
}

fn resolve_effective_owner_and_parent(
    hub: &PtyHub,
    viewer_hdr: &str,
    parent_hdr: &str,
    owner_hdr: &str,
    body_parent: &str,
    peer_pid: Option<i32>,
) -> (String, String) {
    let explicit_parent = if !body_parent.trim().is_empty() {
        body_parent.trim()
    } else {
        parent_hdr.trim()
    };

    if !viewer_hdr.trim().is_empty() {
        return (viewer_hdr.trim().to_string(), explicit_parent.to_string());
    }

    if !explicit_parent.is_empty() {
        if let Some(parent_sess) = hub.get(explicit_parent) {
            return (parent_sess.owner.clone(), parent_sess.id.clone());
        }
        let oh = owner_hdr.trim();
        if !oh.is_empty() && valid_worker_id(oh) {
            return (oh.to_string(), explicit_parent.to_string());
        }
    }

    if let Some(pid) = peer_pid {
        if let Some((psid, owner)) = hub.resolve_caller_session(pid) {
            let parent = if !explicit_parent.is_empty() {
                explicit_parent.to_string()
            } else {
                psid
            };
            return (owner, parent);
        }
    }

    let oh = owner_hdr.trim();
    if !oh.is_empty() && valid_worker_id(oh) {
        return (oh.to_string(), explicit_parent.to_string());
    }

    (String::new(), explicit_parent.to_string())
}

fn json_resp<T: Serialize>(status: StatusCode, val: &T) -> Response<Full<Bytes>> {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap()
}

fn err_resp(status: StatusCode, msg: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from(msg.to_string())))
        .unwrap()
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub async fn handle_worker_request(
    hub: Arc<PtyHub>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    handle_worker_request_with_peer(hub, req, None).await
}

pub async fn handle_worker_request_with_peer(
    hub: Arc<PtyHub>,
    mut req: Request<Incoming>,
    peer_pid: Option<i32>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let viewer_id = req
        .headers()
        .get("x-srv-viewer")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let parent_session_hdr = req
        .headers()
        .get("x-srv-parent-session")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let session_owner_hdr = req
        .headers()
        .get("x-srv-session-owner")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let idem_key = req
        .headers()
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let policy_allowed_dirs: Option<Vec<String>> = req
        .headers()
        .get("x-srv-policy")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.get("allowed_dirs")?.as_array().cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        });

    let route = path.strip_prefix("/api/").unwrap_or("");
    let parts: Vec<&str> = route.split('/').filter(|s| !s.is_empty()).collect();

    match (method.clone(), parts.as_slice()) {
        (Method::GET, ["catalog"]) => {
            let role = req
                .headers()
                .get("x-srv-role")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("owner");
            let is_owner = role == "owner";
            let payload = cached_owner_catalog_json(&hub.home, is_owner, is_owner, false);
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(payload)))
                .unwrap());
        }
        (Method::GET, ["sound-packs"]) => {
            return Ok(json_resp(StatusCode::OK, &list_sound_packs(&hub.home)));
        }
        (Method::GET, ["sound-packs", "catalog"]) => {
            return Ok(json_resp(StatusCode::OK, &catalog_response(&hub.home)));
        }
        (Method::GET, ["sound-packs", "pack", pack_id]) => {
            match load_pack_manifest(&hub.home, pack_id) {
                Ok(manifest) => return Ok(json_resp(StatusCode::OK, &manifest)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::DELETE, ["sound-packs", "pack", pack_id]) => {
            match delete_sound_pack(&hub.home, pack_id) {
                Ok(()) => return Ok(err_resp(StatusCode::NO_CONTENT, "")),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["sound-packs", "bundle", pack_id]) => {
            match serve_pack_bundle(&hub.home, pack_id) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["sound-packs", "audio", pack_id, rest @ ..]) if !rest.is_empty() => {
            let rel = rest.join("/");
            match serve_pack_clip(&hub.home, pack_id, &rel) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["sound-packs", pack_id, "clip", rest @ ..]) if !rest.is_empty() => {
            let rel = rest.join("/");
            match serve_pack_clip(&hub.home, pack_id, &rel) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["sessions", "fleet"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(mut freq) = serde_json::from_slice::<FleetRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                &freq.parent_session,
                peer_pid,
            );
            if !effective_parent.is_empty() {
                for item in &mut freq.sessions {
                    if item.launch.parent_session.trim().is_empty() {
                        item.launch.parent_session = effective_parent.clone();
                    }
                }
            }
            let resp = spawn_fleet(&hub, &freq, effective_owner).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::POST, ["sessions", "ask-batch"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(breq) = serde_json::from_slice::<AskBatchRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let resp = ask_batch(&hub, &breq).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::POST, ["sessions", "wait"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(wreq) = serde_json::from_slice::<WaitRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let resp = wait_sessions(&hub, &wreq).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::GET, ["system", "stats"]) => {
            return Ok(json_resp(StatusCode::OK, &read_system_stats_cached()));
        }
        (Method::GET, ["sessions"]) | (Method::GET, ["visible-sessions"]) => {
            if query_param(&query, "compact").as_deref() == Some("1") {
                return Ok(json_resp(StatusCode::OK, &hub.list_compact()));
            }
            let preview = query_param(&query, "preview").as_deref() == Some("1");
            return Ok(json_resp(StatusCode::OK, &hub.list(preview)));
        }
        (Method::GET, ["session-access", sid]) => {
            if let Some(sess) = hub.get(sid) {
                return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
            }
            return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
        }
        (Method::POST, ["sessions", "handoff"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct HandoffReq {
                from_session: String,
                to_session: String,
                #[serde(default)]
                note: String,
                #[serde(default)]
                turns: usize,
                #[serde(default = "d_true_handoff")]
                include_diff: bool,
                #[serde(default)]
                wait: bool,
                #[serde(default)]
                timeout_sec: u64,
            }
            fn d_true_handoff() -> bool { true }
            let Ok(hreq) = serde_json::from_slice::<HandoffReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let all = hub.list(false);
            let Ok(from_info) = resolve_session_selector(&all, &hreq.from_session) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "from_session not found"));
            };
            let Ok(to_info) = resolve_session_selector(&all, &hreq.to_session) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "to_session not found"));
            };
            let (Some(from_sess), Some(to_sess)) = (hub.get(&from_info.id), hub.get(&to_info.id)) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "session vanished"));
            };
            let gt = from_sess.ground_truth(false);
            let turn_n = if hreq.turns == 0 { 4 } else { hreq.turns.min(16) };
            let mut brief = format!(
                "[SRV HANDOFF from session {} ({} · {} · {})]\n",
                &from_info.id[..from_info.id.len().min(8)],
                from_info.launch.name,
                from_info.launch.agent,
                from_info.launch.dir
            );
            if !hreq.note.trim().is_empty() {
                brief.push_str("\nNote:\n");
                brief.push_str(hreq.note.trim());
                brief.push('\n');
            }
            if !gt.recent_turns.is_empty() {
                brief.push_str("\nRecent transcript turns:\n");
                let start = gt.recent_turns.len().saturating_sub(turn_n);
                for t in &gt.recent_turns[start..] {
                    let clip: String = t.text.chars().take(1500).collect();
                    brief.push_str(&format!("- [{}]: {}\n", t.role, clip));
                }
            } else {
                let vt_tail = from_sess.output_text(40);
                if !vt_tail.trim().is_empty() {
                    brief.push_str("\nRecent terminal output:\n");
                    brief.push_str(vt_tail.trim());
                    brief.push('\n');
                }
            }
            if hreq.include_diff {
                if let Some(git) = collect_git_summary(PathBuf::from(&from_info.launch.dir)).await {
                    let branch = git["branch"].as_str().unwrap_or("");
                    let diff_stat = git["diff_stat"].as_str().unwrap_or("");
                    let status_arr: Vec<&str> = git["status"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                        .unwrap_or_default();
                    brief.push_str(&format!("\nGit branch: {branch}\n"));
                    if !status_arr.is_empty() {
                        brief.push_str("Modified files:\n");
                        for line in status_arr.iter().take(25) {
                            brief.push_str(&format!("  {line}\n"));
                        }
                    }
                    if !diff_stat.is_empty() {
                        brief.push_str("Diff stat:\n");
                        brief.push_str(diff_stat);
                        brief.push('\n');
                    }
                }
            }
            let areq = AskRequest {
                prompt: brief.clone(),
                wait: Some(hreq.wait),
                timeout_sec: hreq.timeout_sec,
                ..Default::default()
            };
            match ask_session(&to_sess, &areq).await {
                Ok(ar) => {
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "ok": true,
                            "from_session": from_info.id,
                            "to_session": to_info.id,
                            "brief_bytes": brief.len(),
                            "ask": ar,
                        }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct CreateSessionBody {
                #[serde(flatten)]
                launch: LaunchSpec,
                #[serde(default)]
                worktree: Option<WorktreeSpec>,
            }
            let Ok(mut cbody) = serde_json::from_slice::<CreateSessionBody>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if let Some(wt) = &cbody.worktree {
                match prepare_worktree(&hub.home, wt, &cbody.launch.dir).await {
                    Ok(wt_dir) => {
                        cbody.launch.dir = wt_dir.clone();
                        cbody.launch.worktree_repo = wt.repo.clone();
                        cbody.launch.worktree_branch = wt.branch.clone();
                        cbody.launch.worktree_path = wt_dir;
                    }
                    Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
                }
            }
            let mut spec = cbody.launch;
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                &spec.parent_session,
                peer_pid,
            );
            if spec.parent_session.trim().is_empty() && !effective_parent.is_empty() {
                spec.parent_session = effective_parent;
            }
            match hub.spawn_session(spec, effective_owner) {
                Ok(sess) => return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false))),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::GET, ["sessions", sid, "stream"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Some(resp) = build_ws_upgrade_response(&req) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "websocket upgrade required"));
            };
            let is_desktop = query_param(&query, "client").as_deref() == Some("desktop");
            let no_clipboard = query_param(&query, "noclip").as_deref() == Some("1");
            let stream_read_only = req
                .headers()
                .get("x-srv-read-only")
                .and_then(|v| v.to_str().ok())
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let upgrade_fut = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                let Ok(upgraded) = upgrade_fut.await else {
                    return;
                };
                let io = TokioIo::new(upgraded);
                let (mut r_half, mut w_half) = tokio::io::split(io);
                enum CtrlOut {
                    JsonPong(String),
                    WsPong(Vec<u8>),
                }
                let (pong_tx, mut pong_rx) = tokio::sync::mpsc::channel::<CtrlOut>(16);
                let sess_in = sess.clone();
                let hub_in = hub.clone();
                let reader_task = tokio::spawn(async move {
                    while let Ok(msg) = read_ws_frame(&mut r_half, 4 * 1024 * 1024).await {
                        match msg {
                            WsMessage::Text(txt) => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                                    let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("raw");
                                    let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
                                    if kind == "ping" {
                                        let _ = pong_tx.try_send(CtrlOut::JsonPong(text.to_string()));
                                    } else if !stream_read_only && kind != "pong" && kind != "ack" {
                                        hub_in.feedback.record_human_input(&sess_in.id);
                                        let _ = sess_in.write_input(kind, text, "");
                                    }
                                }
                            }
                            WsMessage::Binary(raw) => {
                                if !stream_read_only {
                                    hub_in.feedback.record_human_input(&sess_in.id);
                                    let _ = sess_in.write_bytes(&raw);
                                }
                            }
                            WsMessage::Ping(payload) => {
                                let _ = pong_tx.try_send(CtrlOut::WsPong(payload));
                            }
                            WsMessage::Close => break,
                            _ => {}
                        }
                    }
                });

                let mut seq = 0u64;
                let mut client_st = RealStreamClientState {
                    desktop: is_desktop,
                    no_clipboard,
                    ..Default::default()
                };
                // Subscribe BEFORE taking the initial snapshot so PTY writes arriving during
                // first_json or write_ws_text().await can NEVER be lost (watch::Receiver retains
                // dirty state across awaits, unlike Notify::notify_waiters).
                let mut changed_rx = sess.subscribe_changed();
                // Initial 100% srv-desktop/xterm.js wire-compatible snapshot frame
                let first_json = {
                    let g = sess.inner.lock().unwrap();
                    let exited = g.exited;
                    seq += 1;
                    let f = build_real_wire_frame(&g.vt, exited, seq, true, &mut client_st)
                        .expect("initial snapshot frame");
                    serde_json::to_vec(&f).unwrap_or_default()
                };
                if write_ws_text(&mut w_half, &first_json).await.is_err() {
                    reader_task.abort();
                    return;
                }
                let frame_interval = Duration::from_millis(16);
                let mut last_send = tokio::time::Instant::now();
                loop {
                    tokio::select! {
                        Some(ctrl) = pong_rx.recv() => {
                            let res = match ctrl {
                                CtrlOut::JsonPong(nonce) => {
                                    let pong = serde_json::to_vec(&serde_json::json!({"type":"pong","text":nonce})).unwrap();
                                    write_ws_text(&mut w_half, &pong).await
                                }
                                CtrlOut::WsPong(payload) => write_ws_pong(&mut w_half, &payload).await,
                            };
                            if res.is_err() {
                                break;
                            }
                        }
                        changed_res = changed_rx.changed() => {
                            if changed_res.is_err() {
                                break;
                            }
                            // 60 FPS frame coalescing: first frame after idle fires immediately (0ms),
                            // while bursty PTY writes batch cleanly into one synchronized frame.
                            let elapsed = last_send.elapsed();
                            if elapsed < frame_interval {
                                tokio::time::sleep(frame_interval - elapsed).await;
                            }
                            // Mark latest version observed right before building the frame so any
                            // PTY write arriving while write_ws_text().await runs triggers an
                            // immediate follow-up wakeup with zero lost frames!
                            let _ = changed_rx.borrow_and_update();
                            let next_frame = {
                                let g = sess.inner.lock().unwrap();
                                let exited = g.exited;
                                seq += 1;
                                build_real_wire_frame(&g.vt, exited, seq, false, &mut client_st)
                                    .map(|f| (serde_json::to_vec(&f).unwrap_or_default(), exited))
                            };
                            if let Some((frame_json, exited)) = next_frame {
                                last_send = tokio::time::Instant::now();
                                if write_ws_text(&mut w_half, &frame_json).await.is_err() || exited {
                                    break;
                                }
                            }
                        }
                        _ = tokio::time::sleep(Duration::from_secs(15)) => {
                            if write_ws_pong(&mut w_half, b"").await.is_err() {
                                break;
                            }
                        }
                    }
                }
                reader_task.abort();
            });
            return Ok(resp);
        }
        (Method::POST, ["sessions", sid, "ask"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(areq) = serde_json::from_slice::<AskRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match ask_session(&sess, &areq).await {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "name"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct NameReq { name: String }
            let Ok(nreq) = serde_json::from_slice::<NameReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match sess.set_name(&nreq.name) {
                Ok(()) => {
                    hub.events_notify.notify_waiters();
                    return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
                }
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "redraw"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let _ = sess.redraw();
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::GET, ["sessions", sid, "output"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let lines = query_param(&query, "lines")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 6000);
            let msg_limit = query_param(&query, "messages")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(6)
                .clamp(1, 32);
            let source_req = query_param(&query, "source")
                .unwrap_or_else(|| "auto".into())
                .to_ascii_lowercase();
            let snap = sess.snapshot_info(true);
            let gt = sess.ground_truth(false);
            let vt_text = sess.output_text(lines);
            let has_tr = !gt.recent_turns.is_empty() || !gt.last_reply.is_empty();
            let use_tr = match source_req.as_str() {
                "transcript" => true,
                "vt" => false,
                _ => has_tr,
            };
            let turns_slice = if !gt.recent_turns.is_empty() {
                let start = gt.recent_turns.len().saturating_sub(msg_limit);
                gt.recent_turns[start..].to_vec()
            } else {
                Vec::new()
            };
            let mut obj = serde_json::json!({
                "id": sid,
                "name": snap.launch.name,
                "agent": snap.launch.agent,
                "dir": snap.launch.dir,
                "state": gt.state,
                "source": if use_tr && has_tr { "transcript" } else { "vt" },
                "text": vt_text,
                "exited": gt.exited,
                "waiting": gt.waiting,
                "busy": gt.busy,
                "rss_mb": gt.rss_mb,
                "procs": gt.proc_count,
            });
            if let Some(pct) = gt.ctx_pct {
                obj["ctx_pct"] = serde_json::json!(pct);
            }
            if !gt.transcript_path.is_empty() {
                obj["transcript_path"] = serde_json::json!(gt.transcript_path);
            }
            if !gt.last_reply.is_empty() {
                obj["last_reply"] = serde_json::json!(gt.last_reply);
            }
            if !turns_slice.is_empty() {
                obj["turns"] = serde_json::json!(turns_slice);
            }
            return Ok(json_resp(StatusCode::OK, &obj));
        }
        (Method::GET, ["sessions", sid, "inspect"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let snap = sess.snapshot_info(true);
            let gt = sess.ground_truth(true);
            let (fb_pol, fb_hint, stall_sec, _) = sess.feedback_settings();
            let last_badge = hub.feedback.latest_for_child(sid);
            let unread_child_events = hub.feedback.unread_count_for_parent(sid);
            let git = collect_git_summary(PathBuf::from(&snap.launch.dir)).await;
            let mut obj = serde_json::json!({
                "id": sid,
                "name": snap.launch.name,
                "agent": snap.launch.agent,
                "dir": snap.launch.dir,
                "parent_session": snap.launch.parent_session,
                "started": snap.started,
                "updated": snap.updated,
                "pid": sess.child_pid,
                "state": gt.state,
                "busy": gt.busy,
                "waiting": gt.waiting,
                "exited": gt.exited,
                "exit_code": snap.exit_code,
                "exit_signal": snap.exit_signal,
                "ctx_pct": gt.ctx_pct,
                "rss_mb": gt.rss_mb,
                "proc_count": gt.proc_count,
                "procs": gt.procs,
                "has_active_child": gt.has_active_child,
                "transcript_path": gt.transcript_path,
                "transcript_status": gt.transcript_status,
                "transcript_in_progress": gt.transcript_in_progress,
                "transcript_lines": gt.transcript_lines,
                "last_reply": gt.last_reply,
                "last_error": gt.last_error,
                "recent_turns": gt.recent_turns,
                "auto_approve": if snap.launch.auto_approve.is_empty() { "off" } else { snap.launch.auto_approve.as_str() },
                "feedback": fb_pol.as_str(),
                "feedback_hint": fb_hint,
                "stall_sec": stall_sec,
                "unread_child_events": unread_child_events,
                "last_event": last_badge,
                "worktree": {
                    "repo": snap.launch.worktree_repo,
                    "branch": snap.launch.worktree_branch,
                    "path": snap.launch.worktree_path,
                },
                "preview": snap.preview,
            });
            if let Some(g) = git {
                obj["git"] = g;
            }
            return Ok(json_resp(StatusCode::OK, &obj));
        }
        (Method::POST, ["sessions", sid, "signal"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct SigReq {
                #[serde(default)]
                signal: String,
            }
            let Ok(sreq) = serde_json::from_slice::<SigReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let sig = if sreq.signal.trim().is_empty() { "SIGINT" } else { sreq.signal.trim() };
            match sess.send_signal(sig) {
                Ok(canon) => {
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({ "ok": true, "id": sid, "signal": canon }),
                    ))
                }
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "auto-approve"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct AutoReq {
                #[serde(default)]
                mode: String,
            }
            let Ok(areq) = serde_json::from_slice::<AutoReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match sess.set_auto_approve(&areq.mode) {
                Ok(mode) => {
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({ "ok": true, "id": sid, "auto_approve": mode }),
                    ))
                }
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "worktree-cleanup"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize, Default)]
            struct WtCleanReq {
                #[serde(default)]
                force: bool,
                #[serde(default = "d_true_wt")]
                close_session: bool,
                #[serde(default)]
                repo: String,
                #[serde(default)]
                path: String,
            }
            fn d_true_wt() -> bool { true }
            let creq = serde_json::from_slice::<WtCleanReq>(&body.to_bytes()).unwrap_or_default();
            let snap = sess.snapshot_info(false);
            let wt_path = if !creq.path.trim().is_empty() {
                creq.path.clone()
            } else if !snap.launch.worktree_path.is_empty() {
                snap.launch.worktree_path.clone()
            } else {
                snap.launch.dir.clone()
            };
            let wt_repo = if !creq.repo.trim().is_empty() {
                creq.repo.clone()
            } else {
                snap.launch.worktree_repo.clone()
            };
            if creq.close_session {
                hub.close(sid);
            }
            match remove_worktree(&hub.home, &wt_repo, &wt_path, creq.force).await {
                Ok(v) => return Ok(json_resp(StatusCode::OK, &v)),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "png"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let data = body.to_bytes();
            if data.len() > 12 * 1024 * 1024 {
                return Ok(err_resp(
                    StatusCode::BAD_REQUEST,
                    "PNG, JPEG, or WebP up to 16 megapixels and 12 MiB required",
                ));
            }
            let ext = match validate_clipboard_image(&data) {
                Ok(e) => e,
                Err(msg) => return Ok(err_resp(StatusCode::BAD_REQUEST, &msg)),
            };
            let path = format!("/tmp/clip_{}_{}{}", now_unix(), random_hex(4), ext);
            match write_private_temp_file(&path, &data) {
                Ok(()) => {
                    let pasted = if query_param(&query, "paste").as_deref() == Some("1") {
                        let insert = format!("{path} ");
                        sess.write_bytes(insert.as_bytes()).is_ok()
                    } else {
                        false
                    };
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({ "path": path, "pasted": pasted }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "shell"]) => {
            match hub.restart_session(sid, true) {
                Ok(next) => return Ok(json_resp(StatusCode::OK, &next.snapshot_info(false))),
                Err(e) => {
                    let st = if e.to_string() == "not found" {
                        StatusCode::NOT_FOUND
                    } else {
                        StatusCode::CONFLICT
                    };
                    return Ok(err_resp(st, &e.to_string()));
                }
            }
        }
        (Method::POST, ["sessions", sid, "restart"]) => {
            match hub.restart_session(sid, false) {
                Ok(next) => return Ok(json_resp(StatusCode::OK, &next.snapshot_info(false))),
                Err(e) => {
                    let st = if e.to_string() == "not found" {
                        StatusCode::NOT_FOUND
                    } else {
                        StatusCode::CONFLICT
                    };
                    return Ok(err_resp(st, &e.to_string()));
                }
            }
        }
        (Method::POST, ["sessions", sid, "input"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let is_mcp_call = req.headers().get("x-srv-mcp").is_some();
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct InReq {
                #[serde(rename = "type", default)]
                kind: String,
                #[serde(default)]
                text: String,
            }
            let Ok(inp) = serde_json::from_slice::<InReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if !is_mcp_call {
                hub.feedback.record_human_input(sid);
            }
            if let Err(e) = sess.write_input(&inp.kind, &inp.text, &idem_key) {
                return Ok(err_resp(StatusCode::CONFLICT, &e.to_string()));
            }
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::POST, ["sessions", sid, "events"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(ereq) = serde_json::from_slice::<EventIngestRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (child_name, child_agent, parent_id, policy, fb_hint, ctx_pct, dir_for_git) =
                if let Some(sess) = hub.get(sid) {
                    let snap = sess.snapshot_info(false);
                    let gt = sess.ground_truth(false);
                    let (pol, hint, _, stored_parent) = sess.feedback_settings();
                    let eff_parent = if !stored_parent.is_empty() {
                        stored_parent
                    } else if !ereq.parent_id.trim().is_empty() {
                        ereq.parent_id.trim().to_string()
                    } else {
                        parent_session_hdr.clone()
                    };
                    (
                        snap.launch.name,
                        snap.launch.agent,
                        eff_parent,
                        pol,
                        hint,
                        gt.ctx_pct,
                        snap.launch.dir,
                    )
                } else {
                    let eff_parent = if !ereq.parent_id.trim().is_empty() {
                        ereq.parent_id.trim().to_string()
                    } else {
                        parent_session_hdr.clone()
                    };
                    (
                        String::new(),
                        String::new(),
                        eff_parent,
                        FeedbackPolicy::Auto,
                        String::new(),
                        None,
                        String::new(),
                    )
                };
            if !policy.is_enabled() && ereq.source != "manual" {
                return Ok(json_resp(
                    StatusCode::OK,
                    &serde_json::json!({ "ok": true, "ignored": true }),
                ));
            }
            let norm_kind = normalize_event_kind(&ereq.kind);
            let git_stat = if norm_kind == "turn_done" && !dir_for_git.is_empty() {
                collect_git_summary(PathBuf::from(&dir_for_git))
                    .await
                    .and_then(|g| g.get("diff_stat").and_then(|v| v.as_str()).map(str::to_string))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let published = hub.emit_child_event(ChildEvent {
                child_id: sid.to_string(),
                child_name,
                child_agent,
                parent_id,
                kind: norm_kind.to_string(),
                source: if ereq.source.is_empty() {
                    "hook".into()
                } else {
                    ereq.source
                },
                summary: ereq.summary,
                detail: ereq.detail,
                options: ereq.options,
                exit_code: ereq.exit_code,
                signal: ereq.signal,
                ctx_pct,
                git_stat,
                feedback_hint: fb_hint,
                dedup_key: ereq.dedup_key,
                ..Default::default()
            });
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "ok": true,
                    "deduped": published.is_none(),
                    "event": published,
                }),
            ));
        }
        (Method::GET, ["sessions", sid, "inbox"]) => {
            let only_undel = query_param(&query, "undelivered").as_deref() == Some("1");
            let events = hub.feedback.list_inbox(sid, only_undel, &[]);
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "parent_id": sid,
                    "events": events,
                    "last_seq": hub.feedback.current_seq(),
                }),
            ));
        }
        (Method::POST, ["sessions", sid, "inbox", "drain"]) => {
            let events = hub.feedback.drain_inbox(sid, &[]);
            if !events.is_empty() {
                hub.events_notify.notify_waiters();
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "parent_id": sid,
                    "events": events,
                    "last_seq": hub.feedback.current_seq(),
                }),
            ));
        }
        (Method::POST, ["sessions", sid, "inbox", "ack"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let areq = serde_json::from_slice::<InboxAckRequest>(&body.to_bytes()).unwrap_or_default();
            let acked = hub.feedback.ack_inbox(sid, areq.up_to_seq, &areq.child_id);
            if acked > 0 {
                hub.events_notify.notify_waiters();
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "ok": true,
                    "parent_id": sid,
                    "acked": acked,
                    "last_seq": hub.feedback.current_seq(),
                }),
            ));
        }
        (Method::POST, ["sessions", sid, "feedback"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(freq) = serde_json::from_slice::<FeedbackConfigRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (pol, hint, stall) = sess.set_feedback_config(
                freq.feedback.as_deref(),
                freq.feedback_hint.as_deref(),
                freq.stall_sec,
            );
            hub.events_notify.notify_waiters();
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "ok": true,
                    "id": sid,
                    "feedback": pol.as_str(),
                    "feedback_hint": hint,
                    "stall_sec": stall,
                }),
            ));
        }
        (Method::POST, ["inbox", "wait"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let wreq = serde_json::from_slice::<InboxWaitRequest>(&body.to_bytes()).unwrap_or_default();
            let resp = hub.feedback.wait_events(&wreq).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::POST, ["sessions", sid, "resize"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct Sz {
                #[serde(alias = "Cols")]
                cols: usize,
                #[serde(alias = "Rows")]
                rows: usize,
            }
            let Ok(sz) = serde_json::from_slice::<Sz>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let _ = sess.resize(sz.cols, sz.rows);
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::POST, ["sessions", sid, "visibility"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let _ = req.into_body().collect().await;
            return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
        }
        (Method::POST, ["sessions", sid, "close"]) => {
            if hub.close(sid) {
                return Ok(err_resp(StatusCode::NO_CONTENT, ""));
            }
            return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
        }
        (Method::POST, ["exec"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(mut exec_req) = serde_json::from_slice::<ExecAPIRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                "",
                peer_pid,
            );
            if !effective_owner.is_empty() {
                exec_req
                    .item
                    .env
                    .insert("SRV_SESSION_OWNER".into(), effective_owner.clone());
                if !effective_parent.is_empty() {
                    exec_req
                        .item
                        .env
                        .entry("SRV_SESSION_ID".into())
                        .or_insert_with(|| effective_parent.clone());
                }
                for sub in &mut exec_req.commands {
                    sub.env
                        .insert("SRV_SESSION_OWNER".into(), effective_owner.clone());
                    if !effective_parent.is_empty() {
                        sub.env
                            .entry("SRV_SESSION_ID".into())
                            .or_insert_with(|| effective_parent.clone());
                    }
                }
            }
            match run_exec_request(&hub.home, &exec_req, policy_allowed_dirs.as_deref()).await {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((code, msg)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST),
                        &msg,
                    ));
                }
            }
        }
        (Method::GET, ["dirs"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            match list_dirs(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["dirs"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct MkdirReq {
                path: String,
            }
            let Ok(mreq) = serde_json::from_slice::<MkdirReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let target = match resolve_target_path(&hub.home, &mreq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::create_dir_all(&target) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            match list_dirs(&hub.home, &target.to_string_lossy(), policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["files"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            let show_hidden = query_param(&query, "hidden").as_deref() == Some("1");
            match list_files(&hub.home, &raw_path, show_hidden, policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["files", "preview"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let start_line = query_param(&query, "start_line").and_then(|s| s.parse().ok());
            let end_line = query_param(&query, "end_line").and_then(|s| s.parse().ok());
            let offset = query_param(&query, "offset").and_then(|s| s.parse().ok());
            let limit = query_param(&query, "limit").and_then(|s| s.parse().ok());
            match preview_file(
                &hub.home,
                &raw_path,
                start_line,
                end_line,
                offset,
                limit,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(prev) => return Ok(json_resp(StatusCode::OK, &prev)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "write"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct WriteReq {
                #[serde(default)]
                path: String,
                #[serde(default)]
                content: String,
                #[serde(default)]
                expected_mod_time: Option<i64>,
            }
            let Ok(mut wreq) = serde_json::from_slice::<WriteReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if wreq.path.trim().is_empty() {
                wreq.path = query_param(&query, "path").unwrap_or_default();
            }
            if wreq.path.trim().is_empty() {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "path is required"));
            }
            match write_file_atomic(
                &hub.home,
                &wreq.path,
                &wreq.content,
                wreq.expected_mod_time,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok((p, sz, mtime)) => {
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "path": p.to_string_lossy(),
                            "size": sz,
                            "mod_time": mtime,
                        }),
                    ))
                }
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "upload"]) => {
            let raw_dir = query_param(&query, "dir").unwrap_or_default();
            let raw_name = query_param(&query, "name").unwrap_or_default();
            let name = raw_name.trim().to_string();
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.contains('/')
                || name.contains('\\')
                || name.len() > 255
                || name.bytes().any(|b| b < 0x20 || b == 0x7f)
            {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid file name"));
            }
            let dir_abs = match resolve_target_path(&hub.home, &raw_dir, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            let dst = dir_abs.join(&name);
            if let Some(ref allowed) = policy_allowed_dirs {
                if resolve_allowed_path(&hub.home, &dst.to_string_lossy(), allowed).is_none() {
                    return Ok(err_resp(StatusCode::FORBIDDEN, "path forbidden by access policy"));
                }
            }
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let bytes = body.to_bytes();
            if bytes.len() > 100 * 1024 * 1024 {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "upload exceeds 100 MiB limit"));
            }
            let perm = parse_optional_mode(query_param(&query, "mode").as_deref(), &dst, 0o644);
            let tmp = dir_abs.join(format!(".srv-upload-{}-{}", std::process::id(), random_hex(4)));
            if let Err(e) = std::fs::write(&tmp, &bytes) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &format!("failed to create file: {e}")));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(perm));
            }
            if let Err(e) = std::fs::rename(&tmp, &dst) {
                let _ = std::fs::remove_file(&tmp);
                return Ok(err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "path": dst.to_string_lossy(),
                    "name": name,
                    "size": bytes.len(),
                }),
            ));
        }
        (Method::GET, ["files", "watch"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let abs = match resolve_target_path(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if abs.is_dir() {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "path is a directory"));
            }
            let Some(resp) = build_ws_upgrade_response(&req) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "websocket upgrade required"));
            };
            let upgrade_fut = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                let Ok(upgraded) = upgrade_fut.await else {
                    return;
                };
                run_file_watch_ws(TokioIo::new(upgraded), abs).await;
            });
            return Ok(resp);
        }
        (Method::GET, ["files", "activity"]) => {
            let raw_dir = query_param(&query, "dir")
                .filter(|s| !s.trim().is_empty())
                .or_else(|| query_param(&query, "path"))
                .unwrap_or_default();
            let mut abs = match resolve_target_path(&hub.home, &raw_dir, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if !abs.exists() {
                return Ok(err_resp(StatusCode::NOT_FOUND, "directory not found"));
            }
            if !abs.is_dir() {
                if let Some(p) = abs.parent() {
                    abs = p.to_path_buf();
                }
            }
            let Some(resp) = build_ws_upgrade_response(&req) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "websocket upgrade required"));
            };
            let upgrade_fut = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                let Ok(upgraded) = upgrade_fut.await else {
                    return;
                };
                run_dir_activity_ws(TokioIo::new(upgraded), abs).await;
            });
            return Ok(resp);
        }
        (Method::POST, ["files", "mkdir"]) => {
            let body_bytes = req
                .into_body()
                .collect()
                .await
                .map(|b| b.to_bytes())
                .unwrap_or_default();
            #[derive(Deserialize, Default)]
            struct MkReq {
                #[serde(default)]
                path: String,
            }
            let raw_p = serde_json::from_slice::<MkReq>(&body_bytes)
                .ok()
                .map(|r| r.path)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| query_param(&query, "path"))
                .unwrap_or_default();
            if raw_p.trim().is_empty() {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "path is required"));
            }
            let target = match resolve_target_path(&hub.home, &raw_p, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::create_dir_all(&target) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({ "path": target.to_string_lossy() }),
            ));
        }
        (Method::DELETE, ["files"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let recursive = query_param(&query, "recursive").as_deref() == Some("1");
            let target = match resolve_target_path(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            let res = if target.is_dir() {
                if recursive {
                    std::fs::remove_dir_all(&target)
                } else {
                    std::fs::remove_dir(&target)
                }
            } else {
                std::fs::remove_file(&target)
            };
            match res {
                Ok(()) => return Ok(err_resp(StatusCode::NO_CONTENT, "")),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["files", "rename"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct RenReq {
                from: String,
                to: String,
            }
            let Ok(rreq) = serde_json::from_slice::<RenReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let src = match resolve_target_path(&hub.home, &rreq.from, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            let dst = match resolve_target_path(&hub.home, &rreq.to, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::rename(&src, &dst) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({ "from": src.to_string_lossy(), "to": dst.to_string_lossy() }),
            ));
        }
        (Method::GET, ["files", "download"]) | (Method::HEAD, ["files", "download"]) => {
            let head_only = method == Method::HEAD;
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let range_hdr = req
                .headers()
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok());
            match serve_file_download(
                &hub.home,
                &raw_path,
                range_hdr,
                head_only,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "upload-init"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(ireq) = serde_json::from_slice::<UploadInitReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match hub.uploads.init_upload(
                &hub.home,
                &ireq,
                &viewer_id,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::PUT, ["files", "upload-chunk"]) => {
            let id = query_param(&query, "id").unwrap_or_default();
            let offset: u64 = query_param(&query, "offset")
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX);
            if id.is_empty() || offset == u64::MAX {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid chunk parameters"));
            }
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            match hub.uploads.write_chunk(&id, &viewer_id, offset, &body.to_bytes()) {
                Ok(()) => return Ok(err_resp(StatusCode::NO_CONTENT, "")),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "upload-commit"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(creq) = serde_json::from_slice::<UploadCommitReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match hub.uploads.commit_upload(&creq, &viewer_id) {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::DELETE, ["files", "upload-abort"]) => {
            let id = query_param(&query, "id").unwrap_or_default();
            hub.uploads.abort_upload(&id, &viewer_id);
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::GET, ["files", "hash"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            let target = match resolve_file_target(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            match hub.hash_cache.hash_file(&target) {
                Ok(digest) => {
                    let meta = std::fs::metadata(&target).ok();
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "path": target.to_string_lossy(),
                            "sha256": hex::encode(digest),
                            "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
                        }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::NOT_FOUND, &e.to_string())),
            }
        }
        (Method::POST, ["files", "edit"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct EditReq {
                #[serde(default)]
                path: String,
                #[serde(default)]
                target: String,
                #[serde(default)]
                replacement: String,
                #[serde(default)]
                allow_multiple: bool,
                #[serde(default)]
                edits: Vec<EditItem>,
            }
            #[derive(Deserialize)]
            struct EditItem {
                target: String,
                replacement: String,
                #[serde(default)]
                allow_multiple: bool,
            }
            let Ok(mut ereq) = serde_json::from_slice::<EditReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if ereq.path.trim().is_empty() {
                ereq.path = query_param(&query, "path").unwrap_or_default();
            }
            let target = match resolve_file_target(&hub.home, &ereq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            let Ok(mut updated) = std::fs::read_to_string(&target) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "file not found"));
            };
            let mut total_count = 0usize;
            if !ereq.edits.is_empty() {
                for e in &ereq.edits {
                    match surgical_replace(&updated, &e.target, &e.replacement, e.allow_multiple) {
                        Ok((next, cnt)) => {
                            updated = next;
                            total_count += cnt;
                        }
                        Err(err) => return Ok(err_resp(StatusCode::CONFLICT, &err.to_string())),
                    }
                }
            } else {
                match surgical_replace(&updated, &ereq.target, &ereq.replacement, ereq.allow_multiple) {
                    Ok((next, cnt)) => {
                        updated = next;
                        total_count += cnt;
                    }
                    Err(err) => return Ok(err_resp(StatusCode::CONFLICT, &err.to_string())),
                }
            }
            if let Err(e) = std::fs::write(&target, updated.as_bytes()) {
                return Ok(err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "path": target.to_string_lossy(),
                    "replacements": total_count,
                    "size": updated.len(),
                }),
            ));
        }
        (Method::POST, ["files", "manifest"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct ManReq {
                #[serde(alias = "root")]
                path: String,
                #[serde(default, alias = "known_digest")]
                known_root: String,
            }
            let Ok(mreq) = serde_json::from_slice::<ManReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let target = match resolve_file_target(&hub.home, &mreq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            let known: Option<[u8; 32]> = hex::decode(&mreq.known_root)
                .ok()
                .and_then(|v| v.try_into().ok());
            match build_merkle_manifest(&target, &hub.hash_cache, known) {
                Ok(man) => {
                    let total_bytes: u64 = man.entries.iter().map(|e| e.size).sum();
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "root": target.to_string_lossy(),
                            "merkle_root": hex::encode(man.merkle_root),
                            "unchanged": man.unchanged,
                            "total_files": man.entries.len(),
                            "total_bytes": total_bytes,
                            "entries": man.entries.iter().map(|e| serde_json::json!({
                                "rel_path": e.rel_path,
                                "size": e.size,
                                "sha256": hex::encode(e.sha256),
                            })).collect::<Vec<_>>(),
                        }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::NOT_FOUND, &e.to_string())),
            }
        }
        _ => Ok(err_resp(StatusCode::NOT_FOUND, "not found")),
    }
}

fn resolve_file_target(
    home: &Path,
    raw: &str,
    allowed_dirs: Option<&[String]>,
) -> Result<PathBuf, (StatusCode, String)> {
    if let Some(dirs) = allowed_dirs {
        resolve_allowed_path(home, raw, dirs)
            .ok_or_else(|| (StatusCode::FORBIDDEN, "path forbidden by access policy".into()))
    } else if raw == "~" || raw.is_empty() {
        Ok(home.to_path_buf())
    } else if let Some(rest) = raw.strip_prefix("~/") {
        Ok(home.join(rest))
    } else if Path::new(raw).is_absolute() {
        Ok(PathBuf::from(raw))
    } else {
        Ok(home.join(raw))
    }
}

/// Spawns the pure-Rust PTY worker daemon listening on a Unix domain socket.
pub async fn spawn_worker_unix(
    sock_path: PathBuf,
    hub: Arc<PtyHub>,
) -> Result<tokio::task::JoinHandle<()>> {
    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _ = std::fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o660));
    }
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let peer_pid = stream.peer_cred().ok().and_then(|c| c.pid());
            let io = TokioIo::new(stream);
            let h = hub.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req| {
                    handle_worker_request_with_peer(h.clone(), req, peer_pid)
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .with_upgrades()
                    .await;
            });
        }
    });
    Ok(handle)
}

const MAX_IMAGE_PIXELS: u64 = 16_000_000;

/// Validates PNG, JPEG, or WebP magic headers and dimensions (<= 16 MP), matching Go `upload.go`.
pub fn validate_clipboard_image(data: &[u8]) -> Result<&'static str, String> {
    const ERR_INVALID: &str = "PNG, JPEG, or WebP up to 16 megapixels and 12 MiB required";
    if data.len() >= 24 && data.starts_with(b"\x89PNG\r\n\x1a\n") && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]) as u64;
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]) as u64;
        if w == 0 || h == 0 || w.saturating_mul(h) > MAX_IMAGE_PIXELS {
            return Err(ERR_INVALID.into());
        }
        return Ok(".png");
    }
    if data.len() >= 4 && data[0] == 0xff && data[1] == 0xd8 && data[2] == 0xff {
        let mut i = 2usize;
        while i + 4 <= data.len() {
            if data[i] != 0xff {
                return Err(ERR_INVALID.into());
            }
            while i < data.len() && data[i] == 0xff {
                i += 1;
            }
            if i >= data.len() {
                break;
            }
            let marker = data[i];
            i += 1;
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if matches!(marker, 0x01 | 0xd0..=0xd8) {
                continue;
            }
            if i + 2 > data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > data.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
            );
            if is_sof && seg_len >= 7 {
                let h = u16::from_be_bytes([data[i + 3], data[i + 4]]) as u64;
                let w = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u64;
                if w == 0 || h == 0 || w.saturating_mul(h) > MAX_IMAGE_PIXELS {
                    return Err(ERR_INVALID.into());
                }
                return Ok(".jpg");
            }
            i += seg_len;
        }
        return Err(ERR_INVALID.into());
    }
    if data.len() >= 20 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        let riff_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as u64;
        if riff_size < 12 || riff_size + 8 > data.len() as u64 {
            return Err(ERR_INVALID.into());
        }
        let chunk_size = u32::from_le_bytes([data[16], data[17], data[18], data[19]]) as u64;
        if 20 + chunk_size > data.len() as u64 {
            return Err(ERR_INVALID.into());
        }
        let dims = match &data[12..16] {
            b"VP8 " if data.len() >= 30 && chunk_size >= 10 => {
                if (data[20] & 1) == 0 && data[23] == 0x9d && data[24] == 0x01 && data[25] == 0x2a {
                    let w = (u16::from_le_bytes([data[26], data[27]]) & 0x3fff) as u64;
                    let h = (u16::from_le_bytes([data[28], data[29]]) & 0x3fff) as u64;
                    Some((w, h))
                } else {
                    None
                }
            }
            b"VP8L" if data.len() >= 25 && chunk_size >= 5 && data[20] == 0x2f => {
                let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
                let w = ((bits & 0x3fff) + 1) as u64;
                let h = (((bits >> 14) & 0x3fff) + 1) as u64;
                Some((w, h))
            }
            b"VP8X" if data.len() >= 30 && chunk_size >= 10 => {
                let w = (data[24] as u64 | ((data[25] as u64) << 8) | ((data[26] as u64) << 16)) + 1;
                let h = (data[27] as u64 | ((data[28] as u64) << 8) | ((data[29] as u64) << 16)) + 1;
                Some((w, h))
            }
            _ => None,
        };
        if let Some((w, h)) = dims {
            if w > 0 && h > 0 && w.saturating_mul(h) <= MAX_IMAGE_PIXELS {
                return Ok(".webp");
            }
        }
        return Err(ERR_INVALID.into());
    }
    Err(ERR_INVALID.into())
}

fn write_private_temp_file(path: &str, data: &[u8]) -> Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts.open(path)?;
    f.write_all(data)?;
    f.flush()?;
    Ok(())
}

fn parse_optional_mode(raw: Option<&str>, existing_dst: &Path, fallback: u32) -> u32 {
    if let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) {
        let s = s
            .strip_prefix("0o")
            .or_else(|| s.strip_prefix("0O"))
            .unwrap_or(s);
        if let Ok(v) = u32::from_str_radix(s, 8) {
            let perm = v & 0o777;
            if perm != 0 {
                return perm;
            }
        }
    }
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(existing_dst) {
        use std::os::unix::fs::MetadataExt;
        if !meta.is_dir() {
            let perm = meta.mode() & 0o777;
            if perm != 0 {
                return perm;
            }
        }
    }
    fallback
}

async fn run_file_watch_ws<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(
    io: S,
    abs: PathBuf,
) {
    use sha2::{Digest, Sha256};
    let (mut r_half, mut w_half) = tokio::io::split(io);
    let (pong_tx, mut pong_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(8);
    let reader_task = tokio::spawn(async move {
        while let Ok(msg) = read_ws_frame(&mut r_half, 64 * 1024).await {
            match msg {
                WsMessage::Ping(p) => {
                    let _ = pong_tx.try_send(p);
                }
                WsMessage::Close => break,
                _ => {}
            }
        }
    });

    fn snapshot_file_event(abs: &Path) -> (serde_json::Value, [u8; 32], bool, i64, u64) {
        use std::io::Read;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = std::fs::metadata(abs) else {
            return (
                serde_json::json!({ "type": "deleted", "path": abs.to_string_lossy() }),
                [0u8; 32],
                false,
                0,
                0,
            );
        };
        let size = meta.len();
        #[cfg(unix)]
        let mtime_ns = meta.mtime().saturating_mul(1_000_000_000) + meta.mtime_nsec();
        #[cfg(not(unix))]
        let mtime_ns = 0i64;
        let mod_time = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let max_bytes = 512 * 1024usize;
        let mut buf = Vec::with_capacity((size as usize).min(max_bytes + 1));
        if let Ok(f) = std::fs::File::open(abs) {
            let _ = f.take((max_bytes + 1) as u64).read_to_end(&mut buf);
        }
        let truncated = buf.len() > max_bytes;
        if truncated {
            buf.truncate(max_bytes);
        }
        let binary = buf.iter().take(4096).any(|&b| b == 0) || std::str::from_utf8(&buf).is_err();
        let content = if binary {
            String::new()
        } else {
            String::from_utf8_lossy(&buf).into_owned()
        };
        let digest: [u8; 32] = Sha256::digest(&buf).into();
        let ev = serde_json::json!({
            "type": "change",
            "path": abs.to_string_lossy(),
            "size": size,
            "mod_time": mod_time,
            "truncated": truncated,
            "binary": binary,
            "content": content,
        });
        (ev, digest, true, mtime_ns, size)
    }

    let (ev, mut last_hash, mut last_exists, mut last_mtime_ns, mut last_size) =
        snapshot_file_event(&abs);
    if write_ws_text(&mut w_half, &serde_json::to_vec(&ev).unwrap_or_default())
        .await
        .is_err()
    {
        reader_task.abort();
        return;
    }

    let mut poll = tokio::time::interval(Duration::from_millis(150));
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    loop {
        tokio::select! {
            Some(p) = pong_rx.recv() => {
                if write_ws_pong(&mut w_half, &p).await.is_err() {
                    break;
                }
            }
            _ = ping.tick() => {
                if write_ws_pong(&mut w_half, b"").await.is_err() {
                    break;
                }
            }
            _ = poll.tick() => {
                #[cfg(unix)]
                use std::os::unix::fs::MetadataExt;
                match std::fs::metadata(&abs) {
                    Err(_) => {
                        if last_exists {
                            last_exists = false;
                            last_mtime_ns = 0;
                            last_size = 0;
                            last_hash = [0u8; 32];
                            let del = serde_json::json!({ "type": "deleted", "path": abs.to_string_lossy() });
                            if write_ws_text(&mut w_half, &serde_json::to_vec(&del).unwrap_or_default()).await.is_err() {
                                break;
                            }
                        }
                    }
                    Ok(meta) if !meta.is_dir() => {
                        let sz = meta.len();
                        #[cfg(unix)]
                        let mns = meta.mtime().saturating_mul(1_000_000_000) + meta.mtime_nsec();
                        #[cfg(not(unix))]
                        let mns = 0i64;
                        if last_exists && mns == last_mtime_ns && sz == last_size {
                            continue;
                        }
                        let (next_ev, next_hash, next_exists, next_mns, next_sz) = snapshot_file_event(&abs);
                        let changed = next_exists != last_exists || next_hash != last_hash || next_sz != last_size;
                        last_exists = next_exists;
                        last_mtime_ns = next_mns;
                        last_size = next_sz;
                        last_hash = next_hash;
                        if changed && write_ws_text(&mut w_half, &serde_json::to_vec(&next_ev).unwrap_or_default()).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        if reader_task.is_finished() {
            break;
        }
    }
    reader_task.abort();
}

async fn run_dir_activity_ws<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(
    io: S,
    root: PathBuf,
) {
    let (mut r_half, mut w_half) = tokio::io::split(io);
    let (pong_tx, mut pong_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(8);
    let reader_task = tokio::spawn(async move {
        while let Ok(msg) = read_ws_frame(&mut r_half, 64 * 1024).await {
            match msg {
                WsMessage::Ping(p) => {
                    let _ = pong_tx.try_send(p);
                }
                WsMessage::Close => break,
                _ => {}
            }
        }
    });

    fn scan_snapshot(root: &Path) -> HashMap<String, (i64, i64, u64)> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let mut out = HashMap::with_capacity(64);
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((root.to_path_buf(), 0usize));
        let mut seen = 0usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if seen >= 2000 {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                if seen >= 2000 {
                    break;
                }
                let Ok(ft) = ent.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().into_owned();
                if ft.is_dir() {
                    if depth < 5
                        && !name.starts_with('.')
                        && !matches!(
                            name.as_str(),
                            "node_modules" | "target" | "dist" | "build" | "__pycache__" | "vendor"
                        )
                    {
                        queue.push_back((ent.path(), depth + 1));
                    }
                    continue;
                }
                if !ft.is_file()
                    || name.starts_with(".srv-")
                    || name.starts_with('#')
                    || name.ends_with(".swp")
                    || name.ends_with(".tmp")
                    || name.ends_with('~')
                    || name == ".DS_Store"
                {
                    continue;
                }
                if let Ok(meta) = ent.metadata() {
                    seen += 1;
                    #[cfg(unix)]
                    let mns = meta.mtime().saturating_mul(1_000_000_000) + meta.mtime_nsec();
                    #[cfg(not(unix))]
                    let mns = 0i64;
                    let munix = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    out.insert(ent.path().to_string_lossy().into_owned(), (mns, munix, meta.len()));
                }
            }
        }
        out
    }

    let mut prev = scan_snapshot(&root);
    let ready = serde_json::json!({ "type": "ready", "path": root.to_string_lossy() });
    if write_ws_text(&mut w_half, &serde_json::to_vec(&ready).unwrap_or_default())
        .await
        .is_err()
    {
        reader_task.abort();
        return;
    }

    let mut poll = tokio::time::interval(Duration::from_millis(300));
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    loop {
        tokio::select! {
            Some(p) = pong_rx.recv() => {
                if write_ws_pong(&mut w_half, &p).await.is_err() {
                    break;
                }
            }
            _ = ping.tick() => {
                if write_ws_pong(&mut w_half, b"").await.is_err() {
                    break;
                }
            }
            _ = poll.tick() => {
                let next = scan_snapshot(&root);
                let mut changed: Vec<(String, i64, i64, u64)> = Vec::new();
                for (p, &(mns, munix, sz)) in &next {
                    match prev.get(p) {
                        Some(&(omns, _, osz)) if omns == mns && osz == sz => {}
                        _ => changed.push((p.clone(), mns, munix, sz)),
                    }
                }
                prev = next;
                if changed.is_empty() {
                    continue;
                }
                changed.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
                let start = changed.len().saturating_sub(5);
                for (p, _, munix, sz) in &changed[start..] {
                    let ev = serde_json::json!({
                        "type": "touch",
                        "path": p,
                        "mod_time": munix,
                        "size": sz,
                    });
                    if write_ws_text(&mut w_half, &serde_json::to_vec(&ev).unwrap_or_default()).await.is_err() {
                        reader_task.abort();
                        return;
                    }
                }
            }
        }
        if reader_task.is_finished() {
            break;
        }
    }
    reader_task.abort();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc_stats::self_vm_rss_kib;
    use crate::unix_proxy::unix_json_call;

    #[tokio::test]
    async fn rust_pty_worker_spawns_real_linux_pty_exec_and_stays_ultra_low_ram() {
        let home = std::env::temp_dir();
        let hub = PtyHub::new(home);
        let sock = std::env::temp_dir().join(format!(
            "srv-core-pty-worker-test-{}.sock",
            std::process::id()
        ));
        let handle = spawn_worker_unix(sock.clone(), hub.clone()).await.unwrap();

        // Spawn 4 live real Linux PTY shells over the Unix socket API
        let mut ids = Vec::new();
        for i in 0..4 {
            let body = serde_json::to_vec(&serde_json::json!({
                "agent": "shell",
                "name": format!("rust-pty-{i}"),
                "cols": 120,
                "rows": 40,
            }))
            .unwrap();
            let (st, info): (StatusCode, Option<SessionInfo>) = unix_json_call(
                &sock,
                Method::POST,
                "/api/sessions",
                &[("Content-Type", "application/json")],
                Some(Bytes::from(body)),
                Duration::from_secs(3),
            )
            .await
            .unwrap();
            assert_eq!(st, StatusCode::OK);
            ids.push(info.unwrap().id);
        }

        // Send a command into PTY 0 and verify live VT output comes back cleanly!
        let sess0 = hub.get(&ids[0]).unwrap();
        sess0
            .write_input("prompt", "echo SRV_RUST_PTY_OK_42", "idem-1")
            .unwrap();
        // Idempotent duplicate is ignored
        sess0
            .write_input("prompt", "echo SHOULD_NOT_REPEAT", "idem-1")
            .unwrap();

        let mut got_marker = false;
        for _ in 0..40 {
            let out = sess0.output_text(40);
            if out.contains("SRV_RUST_PTY_OK_42") {
                got_marker = true;
                assert!(!out.contains("SHOULD_NOT_REPEAT"));
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(got_marker, "PTY 0 did not emit expected output: {}", sess0.output_text(40));

        // Verify per-PTY memory stays under 900 KiB each
        for id in &ids {
            let s = hub.get(id).unwrap();
            assert!(
                s.memory_bytes() < 900 * 1024,
                "PTY {} memory {} bytes >= 900 KiB",
                id,
                s.memory_bytes()
            );
        }
        let rss_with_4_ptys = self_vm_rss_kib();
        println!(
            "Rust PTY worker with 4 live 120x40 Linux PTYs: VmRSS = {} KiB ({:.2} MiB)",
            rss_with_4_ptys,
            rss_with_4_ptys as f64 / 1024.0
        );

        // Close all 4 sessions cleanly
        for id in &ids {
            assert!(hub.close(id));
        }
        handle.abort();
        let _ = std::fs::remove_file(&sock);
    }

    #[tokio::test]
    async fn png_paste_file_upload_query_write_binary_preview_and_restart_work_end_to_end() {
        use crate::unix_proxy::unix_raw_call;

        let work = std::env::temp_dir().join(format!(
            "srv-core-parity-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();

        let hub = PtyHub::new(work.clone());
        let sock = work.join("pty.sock");
        let handle = spawn_worker_unix(sock.clone(), hub.clone()).await.unwrap();

        // 1. Spawn a live session
        let (st, created): (StatusCode, Option<SessionInfo>) = unix_json_call(
            &sock,
            Method::POST,
            "/api/sessions",
            &[("Content-Type", "application/json")],
            Some(Bytes::from(
                serde_json::to_vec(&serde_json::json!({
                    "agent": "shell",
                    "dir": work.to_string_lossy(),
                    "name": "parity",
                    "cols": 80,
                    "rows": 24,
                }))
                .unwrap(),
            )),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st, StatusCode::OK);
        let sid = created.unwrap().id;

        // 2. POST /api/sessions/{sid}/png?paste=1 with valid minimal PNG header (4x3)
        let mut fake_png = Vec::new();
        fake_png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        fake_png.extend_from_slice(&13u32.to_be_bytes());
        fake_png.extend_from_slice(b"IHDR");
        fake_png.extend_from_slice(&4u32.to_be_bytes());
        fake_png.extend_from_slice(&3u32.to_be_bytes());
        fake_png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        let (st, _, body) = unix_raw_call(
            &sock,
            Method::POST,
            &format!("/api/sessions/{sid}/png?paste=1"),
            &[("Content-Type", "image/png")],
            Bytes::from(fake_png.clone()),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st, StatusCode::OK, "png upload failed: {:?}", String::from_utf8_lossy(&body));
        let png_resp: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let saved_png = png_resp["path"].as_str().unwrap().to_string();
        assert_eq!(png_resp["pasted"].as_bool(), Some(true));
        assert!(saved_png.starts_with("/tmp/clip_") && saved_png.ends_with(".png"));
        assert_eq!(std::fs::read(&saved_png).unwrap(), fake_png);
        let _ = std::fs::remove_file(&saved_png);

        // Reject invalid non-image payload
        let (st_bad, _, _) = unix_raw_call(
            &sock,
            Method::POST,
            &format!("/api/sessions/{sid}/png"),
            &[("Content-Type", "image/png")],
            Bytes::from_static(b"not an image"),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st_bad, StatusCode::BAD_REQUEST);

        // 3. POST /api/files/write?path=... (Desktop Editor & Web UI send path in query string!)
        let note_path = work.join("hello.txt");
        let (st_w, _, body_w) = unix_raw_call(
            &sock,
            Method::POST,
            &format!("/api/files/write?path={}", note_path.to_string_lossy()),
            &[("Content-Type", "application/json")],
            Bytes::from_static(br#"{"content":"saved via query path\n"}"#),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st_w, StatusCode::OK, "write failed: {:?}", String::from_utf8_lossy(&body_w));
        assert_eq!(std::fs::read_to_string(&note_path).unwrap(), "saved via query path\n");

        // 4. POST /api/files/upload?dir=...&name=... (Desktop drag-drop & Web File Manager!)
        let (st_u, _, body_u) = unix_raw_call(
            &sock,
            Method::POST,
            &format!("/api/files/upload?dir={}&name=bin.dat", work.to_string_lossy()),
            &[("Content-Type", "application/octet-stream")],
            Bytes::from_static(b"\x00\x01\x02BIN"),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st_u, StatusCode::OK, "upload failed: {:?}", String::from_utf8_lossy(&body_u));
        let uresp: serde_json::Value = serde_json::from_slice(&body_u).unwrap();
        assert_eq!(uresp["name"].as_str(), Some("bin.dat"));
        assert_eq!(uresp["size"].as_u64(), Some(6));

        // 5. GET /api/files/preview?path=... must serialize `"binary": true` (not `"is_binary"`)
        let bin_path = work.join("bin.dat");
        let (st_p, _, body_p) = unix_raw_call(
            &sock,
            Method::GET,
            &format!("/api/files/preview?path={}", bin_path.to_string_lossy()),
            &[],
            Bytes::new(),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st_p, StatusCode::OK);
        let prev: serde_json::Value = serde_json::from_slice(&body_p).unwrap();
        assert_eq!(prev["binary"].as_bool(), Some(true), "expected `binary: true`, got {prev}");

        // 6. POST /api/sessions/{sid}/restart preserves session ID
        let (st_r, restarted): (StatusCode, Option<SessionInfo>) = unix_json_call(
            &sock,
            Method::POST,
            &format!("/api/sessions/{sid}/restart"),
            &[],
            None,
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(st_r, StatusCode::OK);
        assert_eq!(restarted.unwrap().id, sid);

        assert!(hub.close(&sid));
        handle.abort();
        let _ = std::fs::remove_dir_all(&work);
    }
}
