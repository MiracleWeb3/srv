//! Ultra-Low-RAM Pure-Rust `srv-mcp` v4 Stdio JSON-RPC 2.0 Control Plane (`srv mcp`).
//!
//! 100% wire-compatible with both pure-Rust `srv` v4 workers AND pre-v4 daemons (graceful 404 fallbacks):
//! - Zero-alloc pre-serialized static `tools/list` schema (`OnceLock<&'static [u8]>`) splicing raw
//!   JSON-RPC `id` bytes in ~65 ns.
//! - Pooled HTTP/1+HTTP/2 TLS client (`hyper-util` + `hyper-rustls` + `ring` + `webpki-roots`)
//!   AND direct Unix-domain-socket transport for local `unix://` SRV nodes.
//! - Strict minimal JSON payloads (never forwarding MCP wrapper fields like `host`, `session`,
//!   `action`, `key`, or `raw` into upstream HTTP bodies).
//! - Full 17-tool Ground-Truth Control Plane:
//!   - Sessions & Orchestration: `srv_hosts`, `srv_sessions`, `srv_new_session`, `srv_fleet`,
//!     `srv_read`, `srv_send`, `srv_ask`, `srv_wait`, `srv_session_ctl`
//!   - Compute & Files: `srv_exec`, `srv_edit`, `srv_files`, `srv_transfer`, `srv_sync`
//!   - Browser, Telemetry & Access: `srv_browser`, `srv_system`, `srv_access`
//! - Native MCP 2025+ `resources/list`, `resources/templates/list`, `resources/read`, and
//!   live `notifications/progress` heartbeats during long `srv_wait` / `srv_ask` calls.

use crate::feedback::{format_events_digest, ChildEvent, InboxWaitResponse};
use crate::files::{build_merkle_manifest, sha256_file_uncached, ShardedHashCache};
#[cfg(unix)]
use crate::unix_proxy::unix_raw_call;
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::{connect::HttpConnector, Client};
use hyper_util::rt::TokioExecutor;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, Notify};

pub const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "srv-mcp";
pub const SERVER_VERSION: &str = "4.0.0-rust";

pub const MCP_INSTRUCTIONS: &str = "SRV Ground-Truth MCP v4 (Rust zero-GC control plane): \
use srv_fleet or srv_new_session (supports yolo, auto_trust, auto_approve, deliver_after_ready, feedback: auto|urgent|inbox|off, feedback_hint, stall_sec, args, env, worktree) to spawn agent sessions; \
child sessions automatically push questions, approvals, errors, exits, stalls, and turn completions back to their parent via native hooks, Claude MCP channel (<channel source=\"srv\">), Safe PTY Wake-Up, and _child_events piggyback; \
use srv_inbox (list/drain/ack/wait/emit) or `srv watch --once` (for non-SRV background wake-up) to read or send child feedback; \
when a child feedback event arrives with a question or approval you can answer from context or its routing policy (feedback_hint), reply directly via srv_send/srv_ask instead of interrupting the human, and escalate only when a human decision is genuinely needed; \
srv_ask (single or parallel prompts batch with wait: true/false, structured transcript replies); \
srv_wait for 3-signal barriers (booting/working/waiting/ready/exited + marker); \
srv_sessions (compact: true, host: '*' fan-out); \
srv_read (source: auto/transcript/vt, inspect: true for PIDs/RSS/git); \
srv_send (keys, paste/raw text, or image_path screenshot paste); \
srv_session_ctl (single or batch sessions: close/restart/shell/rename/resize/signal/auto_approve/feedback/share/unshare/inspect/worktree_diff/worktree_cleanup/handoff); \
srv_exec (host: '*' fan-out), srv_edit, srv_files, srv_transfer, srv_sync; \
srv_browser (headless Chrome CDP: navigate/screenshot/text/eval/click/type); \
srv_system (stats/catalog/dirs/health); srv_access (grants/invites/shares/path-guard); \
plus MCP resources srv://hosts, srv://sessions, srv://system/stats, srv://session/{host}/{id}/{screen,transcript,inspect}.";

/// YAML-compatible layout of `~/.config/srv/config.yaml`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClientConfig {
    #[serde(default)]
    pub servers: Vec<NodeServer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NodeServer {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub pinned_dirs: Vec<String>,
}

impl NodeServer {
    pub fn is_node(&self) -> bool {
        !self.url.trim().is_empty() && !self.token.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActiveSessionHint {
    #[serde(default)]
    host: String,
    #[serde(default)]
    session_id: String,
}

#[derive(Debug, Deserialize)]
struct RpcRequest {
    #[serde(default)]
    id: Option<Box<serde_json::value::RawValue>>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

/// Builds the full 17-tool schema dynamically (also used as baseline for `perf_proof` + `OnceLock`).
pub fn build_tools_schema_dynamic() -> Value {
    Value::Array(vec![
        json!({
            "name": "srv_hosts",
            "description": "List configured SRV node servers from local srv config and active session hint.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "srv_sessions",
            "description": "List live SRV sessions across one or all hosts (pass host: '*' for all, compact: true for <1KB 3-signal state with ctx_pct/rss_mb/procs).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "compact": { "type": "boolean" },
                    "filter": { "type": "string" },
                    "state": { "type": "string", "enum": ["booting", "working", "waiting", "ready", "exited"] },
                    "agent": { "type": "string" },
                    "preview": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "srv_exec",
            "description": "Fast zero-idle (<1ms) non-PTY command or parallel batch execution on one SRV server or fan-out across hosts (`host: '*'` or `hosts: [...]`).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "hosts": { "type": "array", "items": { "type": "string" } },
                    "cmd": { "type": "string" },
                    "argv": { "type": "array", "items": { "type": "string" } },
                    "dir": { "type": "string" },
                    "env": { "type": "object", "additionalProperties": { "type": "string" } },
                    "stdin": { "type": "string" },
                    "timeout_sec": { "type": "integer" },
                    "max_output_bytes": { "type": "integer" },
                    "parallel": { "type": "boolean" },
                    "commands": { "type": "array" }
                }
            }
        }),
        json!({
            "name": "srv_edit",
            "description": "Atomic server-side surgical search-and-replace on a remote text file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "path": { "type": "string" },
                    "target": { "type": "string" },
                    "replacement": { "type": "string" },
                    "allow_multiple": { "type": "boolean" },
                    "edits": { "type": "array" },
                    "expected_mod_time": { "type": "integer" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "srv_files",
            "description": "Authenticated SRV file Swiss-Army tool: list, read, write, edit, stat, hash, mkdir, delete, rename, upload, download, sync_push, sync_pull, manifest.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["list", "read", "write", "edit", "stat", "hash", "mkdir", "delete", "rename", "upload", "download", "sync_push", "sync_pull", "manifest"]
                    },
                    "path": { "type": "string" },
                    "local_path": { "type": "string" },
                    "to_path": { "type": "string" },
                    "content": { "type": "string" },
                    "target": { "type": "string" },
                    "replacement": { "type": "string" },
                    "allow_multiple": { "type": "boolean" },
                    "edits": { "type": "array" },
                    "expected_mod_time": { "type": "integer" },
                    "start_line": { "type": "integer" },
                    "end_line": { "type": "integer" },
                    "offset": { "type": "integer" },
                    "limit": { "type": "integer" },
                    "hidden": { "type": "boolean" },
                    "recursive": { "type": "boolean" },
                    "mode": { "type": "string" }
                },
                "required": ["action", "path"]
            }
        }),
        json!({
            "name": "srv_new_session",
            "description": "Spawn an interactive agent/shell PTY session on an SRV server with full options (model, effort, yolo, auto_trust, auto_approve, deliver_after_ready, feedback, feedback_hint, stall_sec, args, env, cols, rows, git worktree, prompt, wait_ready).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "agent": { "type": "string" },
                    "dir": { "type": "string" },
                    "name": { "type": "string" },
                    "model": { "type": "string" },
                    "effort": { "type": "string" },
                    "yolo": { "type": "boolean" },
                    "auto_trust": { "type": "boolean" },
                    "auto_approve": { "type": "string", "enum": ["off", "safe", "all"] },
                    "deliver_after_ready": { "type": "boolean" },
                    "feedback": { "type": "string", "enum": ["auto", "urgent", "inbox", "off"] },
                    "feedback_hint": { "type": "string" },
                    "stall_sec": { "type": "integer" },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "env": { "type": "object", "additionalProperties": { "type": "string" } },
                    "cols": { "type": "integer" },
                    "rows": { "type": "integer" },
                    "prompt": { "type": "string" },
                    "repo": { "type": "string" },
                    "worktree": { "type": "object" },
                    "sessions": { "type": "array" },
                    "parallel": { "type": "boolean" },
                    "wait_ready": { "type": "boolean" },
                    "wait_timeout_sec": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "srv_fleet",
            "description": "Spawn up to 32 parallel configured agent sessions (model, effort, yolo, auto_trust, auto_approve, deliver_after_ready, feedback, feedback_hint, stall_sec, git worktrees, prompts) in ONE call across one or multiple hosts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "agent": { "type": "string" },
                    "dir": { "type": "string" },
                    "model": { "type": "string" },
                    "effort": { "type": "string" },
                    "yolo": { "type": "boolean" },
                    "auto_trust": { "type": "boolean" },
                    "auto_approve": { "type": "string", "enum": ["off", "safe", "all"] },
                    "deliver_after_ready": { "type": "boolean" },
                    "feedback": { "type": "string", "enum": ["auto", "urgent", "inbox", "off"] },
                    "feedback_hint": { "type": "string" },
                    "stall_sec": { "type": "integer" },
                    "cols": { "type": "integer" },
                    "rows": { "type": "integer" },
                    "env": { "type": "object", "additionalProperties": { "type": "string" } },
                    "repo": { "type": "string" },
                    "parallel": { "type": "boolean" },
                    "wait_ready": { "type": "boolean" },
                    "wait_timeout_sec": { "type": "integer" },
                    "sessions": { "type": "array" }
                },
                "required": ["sessions"]
            }
        }),
        json!({
            "name": "srv_read",
            "description": "Read clean recent terminal/transcript output from an SRV session (`source`: auto|transcript|vt, `messages`, `lines`, or `inspect: true` for deep PIDs/RSS/git/turns).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "lines": { "type": "integer" },
                    "messages": { "type": "integer" },
                    "source": { "type": "string", "enum": ["auto", "transcript", "vt"] },
                    "inspect": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "srv_send",
            "description": "Send a quick key (Enter, Esc, Ctrl+C, Ctrl+D, Ctrl+Z, Tab, Shift+Tab, Backspace, Space, Up, Down, Left, Right, y, n), raw/pasted text, or a local image screenshot (`image_path`) directly into an SRV session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "key": { "type": "string" },
                    "text": { "type": "string" },
                    "image_path": { "type": "string" },
                    "paste_image": { "type": "boolean" },
                    "raw": { "type": "boolean" },
                    "type": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "srv_ask",
            "description": "Send a prompt to one live session or parallel batch (`prompts: [...]`) using 3-signal ground-truth completion (`wait: true/false`, structured transcript reply, progress heartbeats).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "prompt": { "type": "string" },
                    "prompts": { "type": "array" },
                    "wait": { "type": "boolean" },
                    "timeout_sec": { "type": "integer" },
                    "idle_ms": { "type": "integer" },
                    "done_marker": { "type": "string" },
                    "max_hops": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "srv_wait",
            "description": "Event-driven 3-signal barrier waiting for any/all sessions to reach target states (`booting`, `working`, `waiting`, `ready`, `exited`) or output marker.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "sessions": { "type": "array", "items": { "type": "string" } },
                    "mode": { "type": "string", "enum": ["any", "all"] },
                    "states": { "type": "array", "items": { "type": "string" } },
                    "marker": { "type": "string" },
                    "timeout_sec": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "srv_inbox",
            "description": "Read, drain, acknowledge, wait for, or manually emit bidirectional child→parent feedback events (questions, approvals, errors, exits, stalls, turn completions).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["list", "drain", "ack", "wait", "emit"]
                    },
                    "parent_session": { "type": "string" },
                    "session": { "type": "string" },
                    "child_ids": { "type": "array", "items": { "type": "string" } },
                    "undelivered": { "type": "boolean" },
                    "up_to_seq": { "type": "integer" },
                    "after_seq": { "type": "integer" },
                    "timeout_sec": { "type": "integer" },
                    "kind": { "type": "string", "enum": ["question", "approval_needed", "turn_done", "error", "exited", "stalled"] },
                    "summary": { "type": "string" },
                    "detail": { "type": "string" },
                    "options": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({
            "name": "srv_session_ctl",
            "description": "Full session lifecycle & orchestration control (single `session` or batch `sessions`): close/kill, restart, shell, redraw, rename, resize, signal, auto_approve, feedback, share/unshare (per-grant with read_only), inspect, worktree_diff, worktree_cleanup, handoff.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "sessions": { "type": "array", "items": { "type": "string" } },
                    "action": {
                        "type": "string",
                        "enum": ["close", "kill", "restart", "shell", "redraw", "rename", "resize", "signal", "auto_approve", "feedback", "share", "unshare", "inspect", "worktree_diff", "worktree_cleanup", "handoff"]
                    },
                    "name": { "type": "string" },
                    "cols": { "type": "integer" },
                    "rows": { "type": "integer" },
                    "signal": { "type": "string", "enum": ["SIGINT", "SIGTERM", "SIGKILL", "SIGTSTP", "SIGCONT", "SIGHUP"] },
                    "mode": { "type": "string", "enum": ["off", "safe", "all"] },
                    "feedback": { "type": "string", "enum": ["auto", "urgent", "inbox", "off"] },
                    "feedback_hint": { "type": "string" },
                    "stall_sec": { "type": "integer" },
                    "grant_id": { "type": "string" },
                    "read_only": { "type": "boolean" },
                    "force": { "type": "boolean" },
                    "close_session": { "type": "boolean" },
                    "to_session": { "type": "string" },
                    "note": { "type": "string" },
                    "turns": { "type": "integer" },
                    "include_diff": { "type": "boolean" },
                    "wait": { "type": "boolean" },
                    "timeout_sec": { "type": "integer" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "srv_transfer",
            "description": "Binary-safe HTTP/2 chunked upload or download with SHA-256 skip for unchanged files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "direction": { "type": "string", "enum": ["upload", "download"] },
                    "local_path": { "type": "string" },
                    "remote_path": { "type": "string" },
                    "mode": { "type": "string" }
                },
                "required": ["direction", "local_path", "remote_path"]
            }
        }),
        json!({
            "name": "srv_sync",
            "description": "High-speed parallel HTTP/2 directory delta synchronization using 1-RTT Merkle manifests.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "direction": { "type": "string", "enum": ["push", "pull"] },
                    "local_dir": { "type": "string" },
                    "remote_dir": { "type": "string" },
                    "delete": { "type": "boolean" }
                },
                "required": ["direction", "local_dir", "remote_dir"]
            }
        }),
        json!({
            "name": "srv_browser",
            "description": "Control SRV headless Chrome CDP browser daemon on any host: status, start, tabs, new_tab, activate_tab, close_tab, navigate, reload, screenshot, text, eval, click, type, key, wait_selector.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["status", "start", "tabs", "new_tab", "activate_tab", "close_tab", "navigate", "reload", "screenshot", "text", "eval", "click", "type", "key", "wait_selector"]
                    },
                    "tab_id": { "type": "string" },
                    "url": { "type": "string" },
                    "selector": { "type": "string" },
                    "expression": { "type": "string" },
                    "text": { "type": "string" },
                    "key": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "clear": { "type": "boolean" },
                    "await_promise": { "type": "boolean" },
                    "format": { "type": "string", "enum": ["png", "jpeg"] },
                    "full_page": { "type": "boolean" },
                    "save_path": { "type": "string" },
                    "inline_image": { "type": "boolean" },
                    "max_chars": { "type": "integer" },
                    "timeout_ms": { "type": "integer" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "srv_system",
            "description": "Live node telemetry, installed agents catalog, fast directory listing/mkdir, and daemon health probe (supports host: '*' fan-out).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["stats", "catalog", "dirs", "mkdir", "health"]
                    },
                    "path": { "type": "string" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "srv_access",
            "description": "Owner access control plane: manage worker grants, one-time invite links, device revocation, per-session sharing, protected paths, and Path Guard approval requests.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["list_grants", "create_grant", "update_grant", "delete_grant", "invite", "rotate", "kick", "revoke_device", "list_shares", "set_share", "list_requests", "decide_request", "get_protected_paths", "set_protected_paths"]
                    },
                    "grant_id": { "type": "string" },
                    "label": { "type": "string" },
                    "status": { "type": "string" },
                    "full_access": { "type": "boolean" },
                    "read_only": { "type": "boolean" },
                    "allow_desktop": { "type": "boolean" },
                    "allow_web": { "type": "boolean" },
                    "allow_shell": { "type": "boolean" },
                    "allowed_agents": { "type": "array", "items": { "type": "string" } },
                    "allowed_dirs": { "type": "array", "items": { "type": "string" } },
                    "max_sessions": { "type": "integer" },
                    "memory_mb": { "type": "integer" },
                    "cpu_percent": { "type": "integer" },
                    "device_id": { "type": "string" },
                    "session": { "type": "string" },
                    "enabled": { "type": "boolean" },
                    "request_id": { "type": "string" },
                    "decision": { "type": "string", "enum": ["approved_read", "approved_full", "denied"] },
                    "ttl_sec": { "type": "integer" },
                    "paths": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["action"]
            }
        }),
    ])
}

/// Pre-serialized static JSON fragment for `{"tools":[...]}` computed once for O(1) zero-reencode responses.
fn static_tools_list_result() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        serde_json::to_vec(&json!({ "tools": build_tools_schema_dynamic() })).unwrap()
    })
}

/// Fast-path serializer splicing a pre-serialized JSON result into a JSON-RPC 2.0 envelope.
#[inline]
pub fn format_fast_rpc_response(id_raw: &str, result_bytes: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(32 + id_raw.len() + result_bytes.len());
    out.extend_from_slice(br#"{"jsonrpc":"2.0","id":"#);
    out.extend_from_slice(id_raw.as_bytes());
    out.extend_from_slice(br#","result":"#);
    out.extend_from_slice(result_bytes);
    out.extend_from_slice(b"}\n");
}

/// Naive baseline re-building the entire tool schema `Value` tree and serializing on every request.
pub fn format_tools_list_naive(id_raw: &str) -> Vec<u8> {
    let id_val: Value = serde_json::from_str(id_raw).unwrap_or(Value::Null);
    let resp = json!({
        "jsonrpc": "2.0",
        "id": id_val,
        "result": {
            "tools": build_tools_schema_dynamic()
        }
    });
    let mut v = serde_json::to_vec(&resp).unwrap();
    v.push(b'\n');
    v
}

#[inline]
fn is_exact_session_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 32
        && b.iter()
            .all(|&c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn normalize_quick_key(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" | "cr" => Some("Enter"),
        "esc" | "escape" => Some("Esc"),
        "ctrl+c" | "ctrl-c" | "c-c" | "sigint" => Some("Ctrl+C"),
        "ctrl+d" | "ctrl-d" | "c-d" | "eof" => Some("Ctrl+D"),
        "ctrl+z" | "ctrl-z" | "c-z" => Some("Ctrl+Z"),
        "tab" => Some("Tab"),
        "shift+tab" | "shift-tab" | "s-tab" | "⇧tab" => Some("⇧Tab"),
        "backspace" | "bs" => Some("Backspace"),
        "space" | "spc" => Some("Space"),
        "up" | "↑" => Some("↑"),
        "down" | "↓" => Some("↓"),
        "right" | "→" => Some("→"),
        "left" | "←" => Some("←"),
        "y" => Some("y"),
        "n" => Some("n"),
        _ => None,
    }
}

fn pick_fields(src: &Value, allowed: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(obj) = src.as_object() {
        for &k in allowed {
            if let Some(v) = obj.get(k) {
                if !v.is_null() {
                    out.insert(k.to_string(), v.clone());
                }
            }
        }
    }
    out
}

#[derive(Clone, Default)]
struct SessionDefaults<'a> {
    agent: &'a str,
    dir: &'a str,
    model: &'a str,
    effort: &'a str,
    yolo: bool,
    auto_trust: bool,
    auto_approve: &'a str,
    deliver_after_ready: bool,
    feedback: &'a str,
    feedback_hint: &'a str,
    stall_sec: u64,
    cols: usize,
    rows: usize,
    shared_repo: &'a str,
    env: Option<&'a Map<String, Value>>,
}

fn build_create_session_payload(sp: &Value, d: &SessionDefaults<'_>) -> Value {
    let ag = sp
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(d.agent);
    let dir = sp
        .get("dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if d.dir.is_empty() { "~" } else { d.dir });
    let cols = sp
        .get("cols")
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)
        .map(|v| v as usize)
        .unwrap_or(if d.cols > 0 { d.cols } else { 120 });
    let rows = sp
        .get("rows")
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)
        .map(|v| v as usize)
        .unwrap_or(if d.rows > 0 { d.rows } else { 40 });

    let mut m = Map::new();
    m.insert("host".into(), json!("local"));
    m.insert("dir".into(), json!(dir));
    m.insert("agent".into(), json!(ag));
    m.insert("cols".into(), json!(cols));
    m.insert("rows".into(), json!(rows));

    if let Some(name) = sp.get("name").and_then(Value::as_str).map(str::trim) {
        if !name.is_empty() {
            m.insert("name".into(), json!(name));
        }
    }
    if let Some(args) = sp.get("args").and_then(Value::as_array) {
        let clean_args: Vec<Value> = args
            .iter()
            .filter_map(|v| v.as_str().map(|s| json!(s)))
            .collect();
        if !clean_args.is_empty() {
            m.insert("args".into(), Value::Array(clean_args));
        }
    }
    let model = sp
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(d.model);
    if !model.is_empty() {
        m.insert("model".into(), json!(model));
    }
    let effort = sp
        .get("effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(d.effort);
    if !effort.is_empty() {
        m.insert("effort".into(), json!(effort));
    }
    let yolo = sp.get("yolo").and_then(Value::as_bool).unwrap_or(d.yolo);
    if yolo {
        m.insert("yolo".into(), json!(true));
    }
    let auto_trust = sp
        .get("auto_trust")
        .and_then(Value::as_bool)
        .unwrap_or(d.auto_trust);
    if auto_trust {
        m.insert("auto_trust".into(), json!(true));
    }
    let auto_approve = sp
        .get("auto_approve")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("off"))
        .unwrap_or(d.auto_approve);
    if !auto_approve.is_empty() && !auto_approve.eq_ignore_ascii_case("off") {
        m.insert("auto_approve".into(), json!(auto_approve));
    }
    let deliver_after_ready = sp
        .get("deliver_after_ready")
        .and_then(Value::as_bool)
        .unwrap_or(d.deliver_after_ready);
    if deliver_after_ready {
        m.insert("deliver_after_ready".into(), json!(true));
    }
    let feedback = sp
        .get("feedback")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(d.feedback);
    if !feedback.is_empty() {
        m.insert("feedback".into(), json!(feedback));
    }
    let feedback_hint = sp
        .get("feedback_hint")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(d.feedback_hint);
    if !feedback_hint.is_empty() {
        m.insert("feedback_hint".into(), json!(feedback_hint));
    }
    let stall_sec = sp
        .get("stall_sec")
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)
        .unwrap_or(d.stall_sec);
    if stall_sec > 0 {
        m.insert("stall_sec".into(), json!(stall_sec));
    }
    if let Some(prompt) = sp.get("prompt").and_then(Value::as_str) {
        if !prompt.is_empty() {
            m.insert("prompt".into(), json!(prompt));
        }
    }
    // Merge shared + per-session env
    let mut merged_env = Map::new();
    if let Some(de) = d.env {
        for (k, v) in de {
            if let Some(s) = v.as_str() {
                merged_env.insert(k.clone(), json!(s));
            }
        }
    }
    if let Some(se) = sp.get("env").and_then(Value::as_object) {
        for (k, v) in se {
            if let Some(s) = v.as_str() {
                merged_env.insert(k.clone(), json!(s));
            }
        }
    }
    if !merged_env.is_empty() {
        m.insert("env".into(), Value::Object(merged_env));
    }
    if let Some(wt_obj) = sp.get("worktree").and_then(Value::as_object) {
        let mut wt = pick_fields(
            &Value::Object(wt_obj.clone()),
            &["repo", "branch", "base", "path"],
        );
        if !wt.contains_key("repo") && !d.shared_repo.is_empty() {
            wt.insert("repo".into(), json!(d.shared_repo));
        }
        if !wt.is_empty() {
            m.insert("worktree".into(), Value::Object(wt));
        }
    } else if let Some(branch) = sp.get("branch").and_then(Value::as_str).map(str::trim) {
        if !branch.is_empty() && !d.shared_repo.is_empty() {
            let mut wt = Map::new();
            wt.insert("repo".into(), json!(d.shared_repo));
            wt.insert("branch".into(), json!(branch));
            if let Some(base) = sp.get("base").and_then(Value::as_str).map(str::trim) {
                if !base.is_empty() {
                    wt.insert("base".into(), json!(base));
                }
            }
            if let Some(sp_dir) = sp.get("dir").and_then(Value::as_str).map(str::trim) {
                if !sp_dir.is_empty() {
                    wt.insert("path".into(), json!(sp_dir));
                }
            }
            m.insert("worktree".into(), Value::Object(wt));
        }
    }
    Value::Object(m)
}

fn match_session_in_rows(rows: &[Value], selector: &str) -> Result<String> {
    let sel = selector.trim();
    for r in rows {
        if r.get("id").and_then(Value::as_str) == Some(sel) {
            return Ok(sel.to_string());
        }
    }
    let low = sel.to_ascii_lowercase();
    let prefix: Vec<&Value> = rows
        .iter()
        .filter(|r| {
            r.get("id")
                .and_then(Value::as_str)
                .map(|id| id.to_ascii_lowercase().starts_with(&low))
                .unwrap_or(false)
        })
        .collect();
    if prefix.len() == 1 {
        return Ok(prefix[0]["id"].as_str().unwrap_or_default().to_string());
    }
    let mut exact_name = Vec::new();
    let mut fuzzy = Vec::new();
    for r in rows {
        let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.eq_ignore_ascii_case(sel) {
            exact_name.push(r);
            continue;
        }
        let agent = r.get("agent").and_then(Value::as_str).unwrap_or("");
        let dir = r.get("dir").and_then(Value::as_str).unwrap_or("");
        let hay = format!("{name} {agent} {dir}").to_ascii_lowercase();
        if hay.contains(&low) {
            fuzzy.push(r);
        }
    }
    if exact_name.len() == 1 {
        return Ok(exact_name[0]["id"].as_str().unwrap_or_default().to_string());
    }
    if fuzzy.len() == 1 {
        return Ok(fuzzy[0]["id"].as_str().unwrap_or_default().to_string());
    }
    let matches = if !prefix.is_empty() {
        prefix
    } else if !exact_name.is_empty() {
        exact_name
    } else {
        fuzzy
    };
    if matches.len() > 1 {
        let desc: Vec<String> = matches
            .iter()
            .map(|m| {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("");
                let short = &id[..id.len().min(8)];
                let name = m.get("name").and_then(Value::as_str).unwrap_or("");
                let agent = m.get("agent").and_then(Value::as_str).unwrap_or("");
                let dir = m.get("dir").and_then(Value::as_str).unwrap_or("");
                format!("{short} ({name} · {agent} · {dir})")
            })
            .collect();
        return Err(anyhow!(
            "ambiguous session selector {sel:?} matched {} sessions: {}",
            matches.len(),
            desc.join("; ")
        ));
    }
    Err(anyhow!(
        "session {sel:?} not found (call srv_sessions to see live IDs)"
    ))
}

#[derive(Clone)]
struct ProgressSink {
    token: Value,
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl ProgressSink {
    fn emit(&self, progress: u64, total: Option<u64>, message: &str) {
        let mut params = json!({
            "progressToken": self.token,
            "progress": progress,
            "message": message,
        });
        if let Some(t) = total {
            params["total"] = json!(t);
        }
        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/progress",
            "params": params,
        });
        if let Ok(mut b) = serde_json::to_vec(&notif) {
            b.push(b'\n');
            let _ = self.tx.send(b);
        }
    }
}

type HttpsClient = Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>;

pub struct McpServer {
    cfg_path: PathBuf,
    default_host: String,
    http: HttpsClient,
    base_hop: i64,
    max_hops: i64,
    parent_session_id: String,
    session_owner: String,
    channel_enabled: Arc<AtomicBool>,
    spawned_children: Arc<Mutex<Vec<(String, String)>>>,
    channel_wake: Arc<Notify>,
}

impl McpServer {
    pub fn new(cfg_path: PathBuf, default_host: String) -> Self {
        #[allow(deprecated)]
        let https = HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .build();
        let http = Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(60))
            .build(https);
        let base_hop = std::env::var("SRV_MCP_HOP")
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let parent_session_id = std::env::var("SRV_SESSION_ID")
            .unwrap_or_default()
            .trim()
            .to_string();
        let session_owner = std::env::var("SRV_SESSION_OWNER")
            .unwrap_or_default()
            .trim()
            .to_string();
        let channel_init = detect_claude_channel_parent();
        Self {
            cfg_path,
            default_host,
            http,
            base_hop,
            max_hops: 4,
            parent_session_id,
            session_owner,
            channel_enabled: Arc::new(AtomicBool::new(channel_init)),
            spawned_children: Arc::new(Mutex::new(Vec::new())),
            channel_wake: Arc::new(Notify::new()),
        }
    }

    pub fn with_parent_session(mut self, sid: String) -> Self {
        self.parent_session_id = sid;
        self
    }

    pub fn with_channel_enabled(self, enabled: bool) -> Self {
        self.channel_enabled.store(enabled, Ordering::Relaxed);
        self
    }

    fn record_spawned_child(&self, host: &str, sid: &str) {
        if sid.is_empty() {
            return;
        }
        let mut g = self.spawned_children.lock().unwrap();
        let key = (host.to_string(), sid.to_string());
        if !g.contains(&key) {
            if g.len() >= 128 {
                g.remove(0);
            }
            g.push(key);
        }
        drop(g);
        self.channel_wake.notify_waiters();
    }

    fn spawn_context_headers(&self) -> Vec<(&str, &str)> {
        let mut hdrs = Vec::with_capacity(2);
        if !self.parent_session_id.is_empty() {
            hdrs.push(("X-Srv-Parent-Session", self.parent_session_id.as_str()));
        }
        if !self.session_owner.is_empty() {
            hdrs.push(("X-Srv-Session-Owner", self.session_owner.as_str()));
        }
        hdrs
    }

    fn load_nodes(&self) -> Result<Vec<NodeServer>> {
        let raw = std::fs::read_to_string(&self.cfg_path)
            .map_err(|e| anyhow!("failed to load srv config ({}): {e}", self.cfg_path.display()))?;
        let cfg: ClientConfig = serde_yaml::from_str(&raw)?;
        let nodes: Vec<NodeServer> = cfg.servers.into_iter().filter(|s| s.is_node()).collect();
        if nodes.is_empty() {
            return Err(anyhow!(
                "no SRV node servers configured in {}",
                self.cfg_path.display()
            ));
        }
        Ok(nodes)
    }

    fn active_hint(&self) -> Option<ActiveSessionHint> {
        let p = self.cfg_path.parent()?.join("active_session.json");
        let raw = std::fs::read(p).ok()?;
        let hint: ActiveSessionHint = serde_json::from_slice(&raw).ok()?;
        if hint.session_id.is_empty() {
            None
        } else {
            Some(hint)
        }
    }

    fn resolve_host(&self, requested: &str, use_active_hint: bool) -> Result<NodeServer> {
        let nodes = self.load_nodes()?;
        let target = if !requested.trim().is_empty() {
            requested.trim().to_string()
        } else if use_active_hint {
            if let Some(h) = self.active_hint() {
                if !h.host.is_empty() {
                    h.host
                } else {
                    self.default_host.clone()
                }
            } else {
                self.default_host.clone()
            }
        } else {
            self.default_host.clone()
        };
        if !target.is_empty() {
            for n in &nodes {
                if n.host.eq_ignore_ascii_case(&target) {
                    return Ok(n.clone());
                }
            }
            let names: Vec<&str> = nodes.iter().map(|n| n.host.as_str()).collect();
            return Err(anyhow!(
                "unknown SRV host {target:?}; configured node hosts: {}",
                names.join(", ")
            ));
        }
        if nodes.len() == 1 {
            return Ok(nodes.into_iter().next().unwrap());
        }
        let names: Vec<&str> = nodes.iter().map(|n| n.host.as_str()).collect();
        Err(anyhow!(
            "multiple SRV hosts configured ({}); specify \"host\"",
            names.join(", ")
        ))
    }

    fn resolve_target_hosts(&self, requested: &str, hosts_arr: Option<&Vec<Value>>) -> Result<Vec<NodeServer>> {
        if let Some(arr) = hosts_arr {
            if !arr.is_empty() {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    if let Some(h) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        if h == "*" {
                            return self.load_nodes();
                        }
                        out.push(self.resolve_host(h, false)?);
                    }
                }
                if !out.is_empty() {
                    return Ok(out);
                }
            }
        }
        if requested.trim() == "*" {
            return self.load_nodes();
        }
        Ok(vec![self.resolve_host(requested, false)?])
    }

    async fn resolve_session_id(&self, node: &NodeServer, selector: &str) -> Result<String> {
        let sel = selector.trim();
        if is_exact_session_id(sel) {
            return Ok(sel.to_string());
        }
        let val = self
            .node_call(node, Method::GET, "/api/sessions", None)
            .await?;
        let rows = val
            .as_array()
            .ok_or_else(|| anyhow!("unexpected /api/sessions response"))?;
        if rows.is_empty() {
            return Err(anyhow!(
                "no sessions running on host {:?} (use srv_new_session to start one)",
                node.host
            ));
        }
        if sel.is_empty() || sel.eq_ignore_ascii_case("active") || sel.eq_ignore_ascii_case("latest")
        {
            if let Some(hint) = self.active_hint() {
                if hint.host.is_empty() || hint.host.eq_ignore_ascii_case(&node.host) {
                    if let Some(found) = rows.iter().find(|r| {
                        r.get("id").and_then(Value::as_str) == Some(hint.session_id.as_str())
                            && r.get("exited").and_then(Value::as_bool) != Some(true)
                    }) {
                        return Ok(found["id"].as_str().unwrap_or_default().to_string());
                    }
                }
            }
            let mut alive: Vec<&Value> = rows
                .iter()
                .filter(|r| {
                    r.get("exited").and_then(Value::as_bool) != Some(true)
                        && r.get("name").and_then(Value::as_str) != Some("__srv_exec_runner__")
                })
                .collect();
            if alive.is_empty() {
                alive = rows.iter().collect();
            }
            alive.sort_by(|a, b| {
                let a_shell = a
                    .get("agent")
                    .and_then(Value::as_str)
                    .map(|s| s.eq_ignore_ascii_case("shell"))
                    .unwrap_or(false);
                let b_shell = b
                    .get("agent")
                    .and_then(Value::as_str)
                    .map(|s| s.eq_ignore_ascii_case("shell"))
                    .unwrap_or(false);
                a_shell.cmp(&b_shell).then_with(|| {
                    let bu = b.get("updated").and_then(Value::as_i64).unwrap_or(0);
                    let au = a.get("updated").and_then(Value::as_i64).unwrap_or(0);
                    bu.cmp(&au)
                })
            });
            return Ok(alive[0]["id"].as_str().unwrap_or_default().to_string());
        }
        match_session_in_rows(rows, sel)
    }

    async fn node_call(
        &self,
        node: &NodeServer,
        method: Method,
        api_path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        self.node_call_ex(node, method, api_path, body, &[], Duration::from_secs(60))
            .await
    }

    /// Calls an SRV node over HTTP/2+TLS OR directly over a `unix://` domain socket.
    async fn node_call_ex(
        &self,
        node: &NodeServer,
        method: Method,
        api_path: &str,
        body: Option<Value>,
        extra_headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Value> {
        let payload = match body {
            Some(v) => Bytes::from(serde_json::to_vec(&v)?),
            None => Bytes::new(),
        };
        if let Some(sock) = node.url.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                let mut hdrs: Vec<(&str, &str)> = vec![("X-Srv-Role", "owner")];
                if !payload.is_empty() {
                    hdrs.push(("Content-Type", "application/json"));
                }
                hdrs.extend_from_slice(extra_headers);
                let (st, _, raw) =
                    unix_raw_call(Path::new(sock), method, api_path, &hdrs, payload, timeout)
                        .await?;
                if !st.is_success() {
                    return Err(anyhow!(
                        "HTTP {}: {}",
                        st.as_u16(),
                        String::from_utf8_lossy(&raw).trim()
                    ));
                }
                if raw.is_empty() {
                    return Ok(json!({"ok": true}));
                }
                return Ok(serde_json::from_slice(&raw).unwrap_or_else(|_| {
                    json!({ "text": String::from_utf8_lossy(&raw).into_owned() })
                }));
            }
            #[cfg(not(unix))]
            {
                let _ = sock;
                return Err(anyhow!("unix:// node URLs are only supported on Unix"));
            }
        }

        let base = node.url.trim_end_matches('/');
        let full_uri = format!("{base}{api_path}");
        let mut req_b = Request::builder()
            .method(method)
            .uri(&full_uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", node.token));
        if !payload.is_empty() {
            req_b = req_b.header(header::CONTENT_TYPE, "application/json");
        }
        for &(k, v) in extra_headers {
            req_b = req_b.header(k, v);
        }
        let req = req_b.body(Full::new(payload))?;
        let res = tokio::time::timeout(timeout, self.http.request(req))
            .await
            .map_err(|_| anyhow!("request timeout: {full_uri}"))??;
        let status = res.status();
        let bytes = res.into_body().collect().await?.to_bytes();
        if !status.is_success() {
            return Err(anyhow!(
                "HTTP {}: {}",
                status.as_u16(),
                String::from_utf8_lossy(&bytes).trim()
            ));
        }
        if bytes.is_empty() {
            return Ok(json!({"ok": true}));
        }
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            json!({ "text": String::from_utf8_lossy(&bytes).into_owned() })
        }))
    }

    pub async fn handle_line(&self, raw_line: &[u8], out_buf: &mut Vec<u8>) -> bool {
        self.handle_line_with_sink(raw_line, out_buf, None).await
    }

    async fn handle_line_with_sink(
        &self,
        raw_line: &[u8],
        out_buf: &mut Vec<u8>,
        notif_tx: Option<&mpsc::UnboundedSender<Vec<u8>>>,
    ) -> bool {
        let trimmed = trim_ascii(raw_line);
        if trimmed.is_empty() {
            return false;
        }
        let req: RpcRequest = match serde_json::from_slice(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") }
                });
                out_buf.clear();
                let _ = serde_json::to_writer(&mut *out_buf, &err_resp);
                out_buf.push(b'\n');
                return true;
            }
        };
        let Some(id_box) = req.id else {
            return false;
        };
        let id_str = id_box.get().trim();
        if id_str.is_empty() || id_str == "null" {
            return false;
        }

        match req.method.as_str() {
            "ping" => {
                format_fast_rpc_response(id_str, b"{}", out_buf);
                true
            }
            "tools/list" => {
                format_fast_rpc_response(id_str, static_tools_list_result(), out_buf);
                true
            }
            "initialize" => {
                let proto = req
                    .params
                    .as_ref()
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str())
                    .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18"))
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);
                // Only enable active Claude channel push if client is Claude Code running with
                // `--channels` (never hijack Antigravity's inbox/PTY wake-up!).
                if let Some(cname) = req
                    .params
                    .as_ref()
                    .and_then(|p| p.get("clientInfo"))
                    .and_then(|c| c.get("name"))
                    .and_then(Value::as_str)
                {
                    let low = cname.to_ascii_lowercase();
                    if low.contains("antigravity") || low.contains("jetski") || low.contains("gemini") {
                        self.channel_enabled.store(false, Ordering::Relaxed);
                    }
                }
                let result = json!({
                    "protocolVersion": proto,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "experimental": {
                            "claude/channel": {}
                        }
                    },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": MCP_INSTRUCTIONS,
                });
                let bytes = serde_json::to_vec(&result).unwrap();
                format_fast_rpc_response(id_str, &bytes, out_buf);
                true
            }
            "resources/list" => {
                let res = self.list_resources().await;
                let bytes = serde_json::to_vec(&res).unwrap();
                format_fast_rpc_response(id_str, &bytes, out_buf);
                true
            }
            "resources/templates/list" => {
                let res = json!({
                    "resourceTemplates": [
                        {
                            "uriTemplate": "srv://session/{host}/{session}/screen",
                            "name": "Session terminal screen",
                            "description": "Clean live terminal screen output for a session",
                            "mimeType": "text/plain"
                        },
                        {
                            "uriTemplate": "srv://session/{host}/{session}/transcript",
                            "name": "Session agent transcript",
                            "description": "Structured JSONL transcript turns & last reply for an AI agent session",
                            "mimeType": "application/json"
                        },
                        {
                            "uriTemplate": "srv://session/{host}/{session}/inspect",
                            "name": "Session deep inspection",
                            "description": "3-signal state, process tree, RSS, git status, and transcript metadata",
                            "mimeType": "application/json"
                        },
                        {
                            "uriTemplate": "srv://files/{host}/{path}",
                            "name": "Remote file preview",
                            "description": "Read a text file directly from an SRV host",
                            "mimeType": "text/plain"
                        }
                    ]
                });
                let bytes = serde_json::to_vec(&res).unwrap();
                format_fast_rpc_response(id_str, &bytes, out_buf);
                true
            }
            "resources/read" => {
                let uri = req
                    .params
                    .as_ref()
                    .and_then(|p| p.get("uri"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if uri.is_empty() {
                    write_rpc_error(id_str, -32602, "missing resource uri", out_buf);
                    return true;
                }
                match self.read_resource(uri).await {
                    Ok(res) => {
                        let bytes = serde_json::to_vec(&res).unwrap();
                        format_fast_rpc_response(id_str, &bytes, out_buf);
                    }
                    Err(e) => write_rpc_error(id_str, -32002, &e.to_string(), out_buf),
                }
                true
            }
            "tools/call" => {
                let Some(params) = req.params else {
                    write_rpc_error(id_str, -32602, "missing tools/call params", out_buf);
                    return true;
                };
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if name.is_empty() {
                    write_rpc_error(id_str, -32602, "missing tool name", out_buf);
                    return true;
                }
                let progress = params
                    .get("_meta")
                    .and_then(|m| m.get("progressToken"))
                    .cloned()
                    .filter(|t| !t.is_null())
                    .and_then(|tok| {
                        notif_tx.map(|tx| ProgressSink {
                            token: tok,
                            tx: tx.clone(),
                        })
                    });
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let mut res = self.call_tool_with_progress(name, args, progress).await;
                // Piggyback unread child events onto any srv_* response when native MCP channel isn't active
                if !matches!(name, "srv_inbox" | "srv_hosts")
                    && !self.channel_enabled.load(Ordering::Relaxed)
                    && res.get("isError").and_then(Value::as_bool) != Some(true)
                {
                    self.maybe_piggyback_child_events(&mut res).await;
                }
                let bytes = serde_json::to_vec(&res).unwrap();
                format_fast_rpc_response(id_str, &bytes, out_buf);
                true
            }
            other => {
                write_rpc_error(id_str, -32601, &format!("method not found: {other}"), out_buf);
                true
            }
        }
    }

    async fn list_resources(&self) -> Value {
        let mut resources = vec![
            json!({
                "uri": "srv://hosts",
                "name": "SRV Hosts",
                "description": "Configured SRV node servers",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "srv://sessions",
                "name": "SRV Active Sessions",
                "description": "Compact ground-truth list of all live sessions across configured hosts",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "srv://system/stats",
                "name": "SRV System Telemetry",
                "description": "Host CPU, RAM, disk, and uptime stats across configured nodes",
                "mimeType": "application/json"
            }),
        ];
        if let Ok(nodes) = self.load_nodes() {
            for n in nodes.iter().take(4) {
                if let Ok(val) = self
                    .node_call(n, Method::GET, "/api/sessions?compact=1", None)
                    .await
                {
                    if let Some(arr) = val.as_array() {
                        for r in arr.iter().take(16) {
                            let sid = r["id"].as_str().unwrap_or("");
                            if sid.is_empty() {
                                continue;
                            }
                            let label = r["name"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(&sid[..sid.len().min(8)]);
                            let agent = r["agent"].as_str().unwrap_or("shell");
                            resources.push(json!({
                                "uri": format!("srv://session/{}/{sid}/screen", n.host),
                                "name": format!("{label} ({agent}) screen"),
                                "description": format!("Live screen of {label} on {}", n.host),
                                "mimeType": "text/plain"
                            }));
                            if !agent.eq_ignore_ascii_case("shell") {
                                resources.push(json!({
                                    "uri": format!("srv://session/{}/{sid}/transcript", n.host),
                                    "name": format!("{label} ({agent}) transcript"),
                                    "description": format!("Structured transcript turns of {label} on {}", n.host),
                                    "mimeType": "application/json"
                                }));
                            }
                        }
                    }
                }
            }
        }
        json!({ "resources": resources })
    }

    async fn read_resource(&self, uri: &str) -> Result<Value> {
        let rest = uri
            .strip_prefix("srv://")
            .ok_or_else(|| anyhow!("unsupported resource URI: {uri}"))?;
        if rest == "hosts" {
            let nodes = self.load_nodes()?;
            let list: Vec<Value> = nodes
                .into_iter()
                .map(|n| json!({"host": n.host, "url": n.url, "dir": n.dir, "group": n.group}))
                .collect();
            return Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&json!({"hosts": list}))?
                }]
            }));
        }
        if rest == "sessions" {
            let nodes = self.load_nodes()?;
            let mut all = Vec::new();
            for n in nodes {
                if let Ok(Value::Array(arr)) = self
                    .node_call(&n, Method::GET, "/api/sessions?compact=1", None)
                    .await
                {
                    for mut r in arr {
                        if let Some(obj) = r.as_object_mut() {
                            obj.insert("host".into(), json!(n.host));
                        }
                        all.push(r);
                    }
                }
            }
            return Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&json!({"sessions": all}))?
                }]
            }));
        }
        if rest == "system/stats" {
            let nodes = self.load_nodes()?;
            let mut stats = Map::new();
            for n in nodes {
                if let Ok(v) = self
                    .node_call(&n, Method::GET, "/api/system/stats", None)
                    .await
                {
                    stats.insert(n.host, v);
                }
            }
            return Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&Value::Object(stats))?
                }]
            }));
        }
        if let Some(sub) = rest.strip_prefix("session/") {
            let parts: Vec<&str> = sub.split('/').collect();
            if parts.len() == 3 {
                let (host, sel, kind) = (parts[0], parts[1], parts[2]);
                let node = self.resolve_host(host, false)?;
                let sid = self.resolve_session_id(&node, sel).await?;
                match kind {
                    "screen" => {
                        let out = self
                            .node_call(&node, Method::GET, &format!("/api/sessions/{sid}/output?source=vt&lines=150"), None)
                            .await?;
                        let txt = out["text"].as_str().unwrap_or("").to_string();
                        return Ok(json!({
                            "contents": [{
                                "uri": uri,
                                "mimeType": "text/plain",
                                "text": txt
                            }]
                        }));
                    }
                    "transcript" => {
                        let out = self
                            .node_call(&node, Method::GET, &format!("/api/sessions/{sid}/output?source=transcript&messages=16"), None)
                            .await?;
                        return Ok(json!({
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": serde_json::to_string_pretty(&out)?
                            }]
                        }));
                    }
                    "inspect" => {
                        let out = match self
                            .node_call(&node, Method::GET, &format!("/api/sessions/{sid}/inspect"), None)
                            .await
                        {
                            Ok(v) => v,
                            Err(_) => {
                                self.node_call(&node, Method::GET, &format!("/api/sessions/{sid}/output"), None)
                                    .await?
                            }
                        };
                        return Ok(json!({
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": serde_json::to_string_pretty(&out)?
                            }]
                        }));
                    }
                    _ => {}
                }
            }
        }
        if let Some(sub) = rest.strip_prefix("files/") {
            if let Some((host, path)) = sub.split_once('/') {
                let node = self.resolve_host(host, false)?;
                let full_path = if path.starts_with('/') || path.starts_with('~') {
                    path.to_string()
                } else {
                    format!("/{path}")
                };
                let prev = self
                    .node_call(
                        &node,
                        Method::GET,
                        &format!("/api/files/preview?path={}", url_encode(&full_path)),
                        None,
                    )
                    .await?;
                return Ok(json!({
                    "contents": [{
                        "uri": uri,
                        "mimeType": "text/plain",
                        "text": prev["content"].as_str().unwrap_or("")
                    }]
                }));
            }
        }
        Err(anyhow!("resource not found: {uri}"))
    }

    #[cfg(test)]
    async fn call_tool(&self, name: &str, args: Value) -> Value {
        self.call_tool_with_progress(name, args, None).await
    }

    async fn call_tool_with_progress(
        &self,
        name: &str,
        args: Value,
        progress: Option<ProgressSink>,
    ) -> Value {
        let host = args.get("host").and_then(|v| v.as_str()).unwrap_or("");
        match name {
            "srv_hosts" => match self.load_nodes() {
                Ok(nodes) => {
                    let hint = self.active_hint();
                    let list: Vec<Value> = nodes
                        .into_iter()
                        .map(|n| {
                            let active = hint
                                .as_ref()
                                .map(|h| h.host.eq_ignore_ascii_case(&n.host))
                                .unwrap_or(false);
                            json!({
                                "host": n.host,
                                "url": n.url,
                                "dir": n.dir,
                                "group": n.group,
                                "pinned_dirs": n.pinned_dirs,
                                "active_desktop_host": active,
                            })
                        })
                        .collect();
                    tool_json(&json!({ "hosts": list, "active_session": hint }))
                }
                Err(e) => tool_error(&e.to_string()),
            },

            "srv_sessions" => {
                let compact = args.get("compact").and_then(Value::as_bool).unwrap_or(false);
                let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(true);
                let filter_low = args
                    .get("filter")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let state_low = args
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let agent_low = args
                    .get("agent")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();

                let nodes = if !host.trim().is_empty() && host.trim() != "*" {
                    match self.resolve_host(host, false) {
                        Ok(n) => vec![n],
                        Err(e) => return tool_error(&e.to_string()),
                    }
                } else {
                    match self.load_nodes() {
                        Ok(ns) => ns,
                        Err(e) => return tool_error(&e.to_string()),
                    }
                };
                let want_compact = compact || !state_low.is_empty();
                let path = if want_compact {
                    "/api/sessions?compact=1&preview=1"
                } else if preview {
                    "/api/sessions?preview=1"
                } else {
                    "/api/sessions"
                };
                let hint = self.active_hint();
                let multi_host = nodes.len() > 1;
                let mut rows = Vec::new();
                let mut errs = Vec::new();
                for n in nodes {
                    match self.node_call(&n, Method::GET, path, None).await {
                        Ok(val) => {
                            if let Some(arr) = val.as_array() {
                                for r in arr {
                                    if r.get("name").and_then(Value::as_str)
                                        == Some("__srv_exec_runner__")
                                    {
                                        continue;
                                    }
                                    if !state_low.is_empty() {
                                        let st = r
                                            .get("state")
                                            .and_then(Value::as_str)
                                            .unwrap_or("");
                                        if !st.eq_ignore_ascii_case(&state_low) {
                                            continue;
                                        }
                                    }
                                    if !agent_low.is_empty() {
                                        let ag = r
                                            .get("agent")
                                            .and_then(Value::as_str)
                                            .unwrap_or("");
                                        if !ag.eq_ignore_ascii_case(&agent_low) {
                                            continue;
                                        }
                                    }
                                    if !filter_low.is_empty() {
                                        let hay = format!(
                                            "{} {} {} {} {} {}",
                                            r.get("id").and_then(Value::as_str).unwrap_or(""),
                                            r.get("name").and_then(Value::as_str).unwrap_or(""),
                                            r.get("agent").and_then(Value::as_str).unwrap_or(""),
                                            r.get("dir").and_then(Value::as_str).unwrap_or(""),
                                            r.get("model").and_then(Value::as_str).unwrap_or(""),
                                            r.get("last_line").and_then(Value::as_str).unwrap_or("")
                                        )
                                        .to_ascii_lowercase();
                                        if !hay.contains(&filter_low) {
                                            continue;
                                        }
                                    }
                                    let mut obj = r.as_object().cloned().unwrap_or_default();
                                    if !want_compact || multi_host {
                                        obj.insert("host".into(), json!(n.host));
                                    }
                                    if !want_compact {
                                        let sid =
                                            r.get("id").and_then(Value::as_str).unwrap_or("");
                                        if let Some(ref h) = hint {
                                            if h.session_id == sid
                                                && (h.host.is_empty()
                                                    || h.host.eq_ignore_ascii_case(&n.host))
                                            {
                                                obj.insert("active_desktop_tab".into(), json!(true));
                                            }
                                        }
                                    }
                                    rows.push(Value::Object(obj));
                                }
                            }
                        }
                        Err(e) => errs.push(format!("{}: {e}", n.host)),
                    }
                }
                if rows.is_empty() && !errs.is_empty() {
                    return tool_error(&errs.join("; "));
                }
                let mut resp = Map::new();
                resp.insert("sessions".into(), Value::Array(rows));
                if !errs.is_empty() {
                    resp.insert("errors".into(), json!(errs));
                }
                tool_json(&Value::Object(resp))
            }

            "srv_exec" => {
                let hosts_arr = args.get("hosts").and_then(Value::as_array);
                let nodes = match self.resolve_target_hosts(host, hosts_arr) {
                    Ok(ns) => ns,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let timeout_sec = args
                    .get("timeout_sec")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                    .unwrap_or(180);
                // Strictly pick only ExecRequest fields (no "host" or "hosts"!)
                let body = Value::Object(pick_fields(
                    &args,
                    &[
                        "cmd",
                        "argv",
                        "dir",
                        "env",
                        "stdin",
                        "timeout_sec",
                        "max_output_bytes",
                        "parallel",
                        "commands",
                    ],
                ));
                if nodes.len() == 1 {
                    let node = &nodes[0];
                    return match self
                        .node_call_ex(
                            node,
                            Method::POST,
                            "/api/exec",
                            Some(body),
                            &[],
                            Duration::from_secs(timeout_sec + 25),
                        )
                        .await
                    {
                        Ok(v) => tool_json(&v),
                        Err(e) => tool_error(&e.to_string()),
                    };
                }
                // Multi-host fan-out!
                let mut results = Map::new();
                for n in nodes {
                    let r = match self
                        .node_call_ex(
                            &n,
                            Method::POST,
                            "/api/exec",
                            Some(body.clone()),
                            &[],
                            Duration::from_secs(timeout_sec + 25),
                        )
                        .await
                    {
                        Ok(v) => v,
                        Err(e) => json!({ "error": e.to_string() }),
                    };
                    results.insert(n.host, r);
                }
                tool_json(&json!({ "hosts": Value::Object(results) }))
            }

            "srv_edit" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let path_arg = args.get("path").and_then(Value::as_str).unwrap_or("").trim();
                if path_arg.is_empty() {
                    return tool_error("path is required");
                }
                let body = Value::Object(pick_fields(
                    &args,
                    &[
                        "path",
                        "target",
                        "replacement",
                        "allow_multiple",
                        "edits",
                        "expected_mod_time",
                    ],
                ));
                let api_path = format!("/api/files/edit?path={}", url_encode(path_arg));
                match self
                    .node_call(&node, Method::POST, &api_path, Some(body))
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_new_session" | "srv_fleet" => {
                let defaults = SessionDefaults {
                    agent: args
                        .get("agent")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("agy"),
                    dir: args.get("dir").and_then(Value::as_str).map(str::trim).unwrap_or(""),
                    model: args.get("model").and_then(Value::as_str).map(str::trim).unwrap_or(""),
                    effort: args.get("effort").and_then(Value::as_str).map(str::trim).unwrap_or(""),
                    yolo: args.get("yolo").and_then(Value::as_bool).unwrap_or(false),
                    auto_trust: args
                        .get("auto_trust")
                        .and_then(Value::as_bool)
                        .unwrap_or(name == "srv_fleet"),
                    auto_approve: args
                        .get("auto_approve")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or(""),
                    deliver_after_ready: args
                        .get("deliver_after_ready")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    feedback: args
                        .get("feedback")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or(""),
                    feedback_hint: args
                        .get("feedback_hint")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or(""),
                    stall_sec: args
                        .get("stall_sec")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cols: args.get("cols").and_then(Value::as_u64).unwrap_or(0) as usize,
                    rows: args.get("rows").and_then(Value::as_u64).unwrap_or(0) as usize,
                    shared_repo: args.get("repo").and_then(Value::as_str).map(str::trim).unwrap_or(""),
                    env: args.get("env").and_then(Value::as_object),
                };
                let wait_ready = args
                    .get("wait_ready")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let wait_timeout_sec = args
                    .get("wait_timeout_sec")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                    .unwrap_or(60);

                if name == "srv_fleet"
                    || args
                        .get("sessions")
                        .and_then(Value::as_array)
                        .map(|a| !a.is_empty())
                        .unwrap_or(false)
                {
                    let Some(specs) = args.get("sessions").and_then(Value::as_array) else {
                        return tool_error("sessions array must not be empty for srv_fleet");
                    };
                    if specs.is_empty() {
                        return tool_error("sessions array must not be empty for srv_fleet");
                    }
                    // Group fleet specs by host (supports per-session `host` or top-level `host`!)
                    let mut by_host: std::collections::BTreeMap<String, Vec<Value>> =
                        std::collections::BTreeMap::new();
                    for sp in specs {
                        let sp_host = sp
                            .get("host")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(host);
                        let node = match self.resolve_host(sp_host, false) {
                            Ok(n) => n,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        let payload = build_create_session_payload(sp, &defaults);
                        by_host.entry(node.host.clone()).or_default().push(payload);
                    }

                    let mut all_results = Vec::new();
                    let mut wait_results = Map::new();
                    let single_host = by_host.len() == 1;
                    let mut single_host_name = String::new();
                    let mut last_resp_obj = Map::new();

                    for (hname, reqs) in by_host {
                        single_host_name = hname.clone();
                        let node = match self.resolve_host(&hname, false) {
                            Ok(n) => n,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        let mut fleet_body = Map::new();
                        fleet_body.insert("sessions".into(), Value::Array(reqs));
                        if let Some(p) = args.get("parallel").and_then(Value::as_bool) {
                            fleet_body.insert("parallel".into(), json!(p));
                        }
                        let spawn_hdrs = self.spawn_context_headers();
                        let fleet_resp = match self
                            .node_call_ex(
                                &node,
                                Method::POST,
                                "/api/sessions/fleet",
                                Some(Value::Object(fleet_body)),
                                &spawn_hdrs,
                                Duration::from_secs(60),
                            )
                            .await
                        {
                            Ok(v) => v,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        last_resp_obj = fleet_resp.as_object().cloned().unwrap_or_default();
                        let mut ids = Vec::new();
                        if let Some(arr) = fleet_resp.get("results").and_then(Value::as_array) {
                            for item in arr {
                                let mut it = item.as_object().cloned().unwrap_or_default();
                                it.insert("host".into(), json!(node.host));
                                if let Some(sid) = it.get("session_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                    self.record_spawned_child(&node.host, sid);
                                    ids.push(sid.to_string());
                                }
                                all_results.push(Value::Object(it));
                            }
                        }
                        if wait_ready && !ids.is_empty() {
                            let wbody = json!({
                                "sessions": ids,
                                "mode": "all",
                                "states": ["ready", "waiting", "exited"],
                                "timeout_sec": wait_timeout_sec,
                            });
                            match self
                                .node_call_ex(
                                    &node,
                                    Method::POST,
                                    "/api/sessions/wait",
                                    Some(wbody),
                                    &[],
                                    Duration::from_secs(wait_timeout_sec + 20),
                                )
                                .await
                            {
                                Ok(wr) => {
                                    wait_results.insert(node.host.clone(), wr);
                                }
                                Err(e) => {
                                    wait_results.insert(node.host.clone(), json!({"error": e.to_string()}));
                                }
                            }
                        }
                    }

                    if single_host {
                        last_resp_obj.insert("host".into(), json!(single_host_name));
                        if let Some(wr) = wait_results.into_iter().next().map(|(_, v)| v) {
                            last_resp_obj.insert("wait_result".into(), wr);
                        }
                        return tool_json(&Value::Object(last_resp_obj));
                    }
                    let mut out = json!({ "results": all_results });
                    if !wait_results.is_empty() {
                        out["wait_results"] = Value::Object(wait_results);
                    }
                    return tool_json(&out);
                }

                // Single session path
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let body = build_create_session_payload(&args, &defaults);
                let spawn_hdrs = self.spawn_context_headers();
                let info = match self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        "/api/sessions",
                        Some(body),
                        &spawn_hdrs,
                        Duration::from_secs(60),
                    )
                    .await
                {
                    Ok(v) => v,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = info
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.record_spawned_child(&node.host, &sid);
                let mut out = json!({
                    "host": node.host,
                    "session_id": sid,
                    "name": info.get("name").cloned().unwrap_or(json!("")),
                    "agent": info.get("agent").cloned().unwrap_or(json!(defaults.agent)),
                    "dir": info.get("dir").cloned().unwrap_or(json!(defaults.dir)),
                    "model": info.get("model").cloned().unwrap_or(json!("")),
                    "effort": info.get("effort").cloned().unwrap_or(json!("")),
                    "yolo": defaults.yolo,
                    "auto_trusted": defaults.auto_trust,
                    "deliver_after_ready": defaults.deliver_after_ready,
                    "prompt_dispatched": args.get("prompt").and_then(Value::as_str).map(|s| !s.is_empty()).unwrap_or(false),
                });
                if wait_ready && !sid.is_empty() {
                    let wbody = json!({
                        "sessions": [sid],
                        "mode": "all",
                        "states": ["ready", "waiting", "exited"],
                        "timeout_sec": wait_timeout_sec,
                    });
                    if let Some(obj) = out.as_object_mut() {
                        match self
                            .node_call_ex(
                                &node,
                                Method::POST,
                                "/api/sessions/wait",
                                Some(wbody),
                                &[],
                                Duration::from_secs(wait_timeout_sec + 20),
                            )
                            .await
                        {
                            Ok(wr) => {
                                obj.insert("wait_result".into(), wr);
                            }
                            Err(e) => {
                                obj.insert("wait_error".into(), json!(e.to_string()));
                            }
                        }
                    }
                }
                tool_json(&out)
            }

            "srv_wait" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let timeout_sec = args
                    .get("timeout_sec")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                    .unwrap_or(120)
                    .min(600);
                let mut body = pick_fields(&args, &["sessions", "mode", "states", "marker"]);
                body.insert("timeout_sec".into(), json!(timeout_sec));
                let hb = progress.map(|p| spawn_progress_heartbeat(p, timeout_sec, "Waiting for SRV sessions..."));
                let res = self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        "/api/sessions/wait",
                        Some(Value::Object(body)),
                        &[],
                        Duration::from_secs(timeout_sec + 25),
                    )
                    .await;
                if let Some(h) = hb {
                    h.abort();
                }
                match res {
                    Ok(v) => {
                        let mut out = v.as_object().cloned().unwrap_or_default();
                        out.insert("host".into(), json!(node.host));
                        tool_json(&Value::Object(out))
                    }
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_read" => {
                let sel = args.get("session").and_then(Value::as_str).unwrap_or("");
                let inspect = args.get("inspect").and_then(Value::as_bool).unwrap_or(false);
                let use_hint = sel.is_empty() || sel.eq_ignore_ascii_case("active");
                let node = match self.resolve_host(host, use_hint) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = match self.resolve_session_id(&node, sel).await {
                    Ok(id) => id,
                    Err(e) => return tool_error(&e.to_string()),
                };
                if inspect {
                    match self
                        .node_call(&node, Method::GET, &format!("/api/sessions/{sid}/inspect"), None)
                        .await
                    {
                        Ok(v) => return tool_json(&json!({ "host": node.host, "inspect": v })),
                        Err(e) if is_http_404(&e) => {
                            // Graceful fallback for pre-v4 srv-personal daemon
                        }
                        Err(e) => return tool_error(&e.to_string()),
                    }
                }
                let mut qs = Vec::new();
                if let Some(lines) = args.get("lines").and_then(Value::as_u64).filter(|&v| v > 0) {
                    qs.push(format!("lines={lines}"));
                }
                if let Some(msgs) = args
                    .get("messages")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                {
                    qs.push(format!("messages={msgs}"));
                }
                if let Some(src) = args.get("source").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    qs.push(format!("source={}", url_encode(src)));
                }
                let path = if qs.is_empty() {
                    format!("/api/sessions/{sid}/output")
                } else {
                    format!("/api/sessions/{sid}/output?{}", qs.join("&"))
                };
                match self.node_call(&node, Method::GET, &path, None).await {
                    Ok(v) => tool_json(&json!({ "host": node.host, "output": v })),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_send" => {
                let sel = args.get("session").and_then(Value::as_str).unwrap_or("");
                let key = args.get("key").and_then(Value::as_str).unwrap_or("");
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let image_path = args.get("image_path").and_then(Value::as_str).unwrap_or("").trim();
                let paste_image = args.get("paste_image").and_then(Value::as_bool).unwrap_or(true);
                let raw_flag = args.get("raw").and_then(Value::as_bool).unwrap_or(false);
                let explicit_type = args
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();

                if key.is_empty() && text.is_empty() && image_path.is_empty() {
                    return tool_error("one of \"key\", \"text\", or \"image_path\" is required");
                }
                let use_hint = sel.is_empty() || sel.eq_ignore_ascii_case("active");
                let node = match self.resolve_host(host, use_hint) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = match self.resolve_session_id(&node, sel).await {
                    Ok(id) => id,
                    Err(e) => return tool_error(&e.to_string()),
                };

                if !image_path.is_empty() {
                    let raw = match std::fs::read(image_path) {
                        Ok(b) => b,
                        Err(e) => return tool_error(&format!("failed to read image_path {image_path:?}: {e}")),
                    };
                    let api_path = if paste_image {
                        format!("/api/sessions/{sid}/png?paste=1")
                    } else {
                        format!("/api/sessions/{sid}/png")
                    };
                    return match self
                        .node_raw_bytes(&node, Method::POST, &api_path, Bytes::from(raw))
                        .await
                    {
                        Ok(resp) => {
                            let parsed: Value = serde_json::from_slice(&resp)
                                .unwrap_or_else(|_| json!({"ok": true}));
                            tool_json(&json!({
                                "host": node.host,
                                "session_id": sid,
                                "image": parsed,
                            }))
                        }
                        Err(e) => tool_error(&e.to_string()),
                    };
                }

                let path = format!("/api/sessions/{sid}/input");

                if !key.is_empty() {
                    let Some(norm) = normalize_quick_key(key) else {
                        return tool_error(&format!(
                            "unsupported key {key:?} (supported: Enter, Esc, Ctrl+C, Ctrl+D, Ctrl+Z, Tab, Shift+Tab, Backspace, Space, Up, Down, Left, Right, y, n)"
                        ));
                    };
                    let payload = json!({ "type": "key", "text": norm });
                    return match self
                        .node_call_ex(
                            &node,
                            Method::POST,
                            &path,
                            Some(payload),
                            &[("X-Srv-Mcp", "1")],
                            Duration::from_secs(60),
                        )
                        .await
                    {
                        Ok(_) => tool_json(&json!({
                            "host": node.host,
                            "session_id": sid,
                            "sent_key": norm,
                        })),
                        Err(e) => tool_error(&e.to_string()),
                    };
                }

                let in_type = if !explicit_type.is_empty() {
                    explicit_type
                } else if raw_flag {
                    "raw"
                } else {
                    "paste"
                };
                let payload = json!({ "type": in_type, "text": text });
                match self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        &path,
                        Some(payload),
                        &[("X-Srv-Mcp", "1")],
                        Duration::from_secs(60),
                    )
                    .await
                {
                    Ok(_) => tool_json(&json!({
                        "host": node.host,
                        "session_id": sid,
                        "sent_type": in_type,
                        "bytes": text.len(),
                    })),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_inbox" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("list")
                    .trim()
                    .to_ascii_lowercase();
                let parent_sel = args
                    .get("parent_session")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| self.parent_session_id.clone());

                match action.as_str() {
                    "list" => {
                        if parent_sel.is_empty() {
                            return tool_error("parent_session is required when SRV_SESSION_ID is unset");
                        }
                        let undel = args
                            .get("undelivered")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let path = if undel {
                            format!("/api/sessions/{parent_sel}/inbox?undelivered=1")
                        } else {
                            format!("/api/sessions/{parent_sel}/inbox")
                        };
                        match self.node_call(&node, Method::GET, &path, None).await {
                            Ok(v) => tool_json(&json!({ "host": node.host, "inbox": v })),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "drain" => {
                        if parent_sel.is_empty() {
                            return tool_error("parent_session is required when SRV_SESSION_ID is unset");
                        }
                        match self
                            .node_call(
                                &node,
                                Method::POST,
                                &format!("/api/sessions/{parent_sel}/inbox/drain"),
                                Some(json!({})),
                            )
                            .await
                        {
                            Ok(v) => {
                                let events: Vec<ChildEvent> = v
                                    .get("events")
                                    .cloned()
                                    .and_then(|x| serde_json::from_value(x).ok())
                                    .unwrap_or_default();
                                let digest = format_events_digest(&events, false);
                                tool_json(&json!({
                                    "host": node.host,
                                    "inbox": v,
                                    "digest": digest,
                                }))
                            }
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "ack" => {
                        if parent_sel.is_empty() {
                            return tool_error("parent_session is required when SRV_SESSION_ID is unset");
                        }
                        let body = json!({
                            "up_to_seq": args.get("up_to_seq").and_then(Value::as_u64).unwrap_or(0),
                            "child_id": args.get("session").and_then(Value::as_str).unwrap_or(""),
                        });
                        match self
                            .node_call(
                                &node,
                                Method::POST,
                                &format!("/api/sessions/{parent_sel}/inbox/ack"),
                                Some(body),
                            )
                            .await
                        {
                            Ok(v) => tool_json(&json!({ "host": node.host, "ack": v })),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "wait" => {
                        let timeout_sec = args
                            .get("timeout_sec")
                            .and_then(Value::as_u64)
                            .filter(|&v| v > 0)
                            .unwrap_or(30)
                            .min(120);
                        let mut child_ids: Vec<String> = args
                            .get("child_ids")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if child_ids.is_empty() && parent_sel.is_empty() {
                            let g = self.spawned_children.lock().unwrap();
                            for (h, cid) in g.iter() {
                                if h.eq_ignore_ascii_case(&node.host) {
                                    child_ids.push(cid.clone());
                                }
                            }
                        }
                        let body = json!({
                            "parent_session": parent_sel,
                            "child_ids": child_ids,
                            "after_seq": args.get("after_seq").and_then(Value::as_u64).unwrap_or(0),
                            "timeout_sec": timeout_sec,
                            "mark_delivered": true,
                        });
                        let hb = progress.map(|p| {
                            spawn_progress_heartbeat(p, timeout_sec, "Waiting for child feedback events...")
                        });
                        let res = self
                            .node_call_ex(
                                &node,
                                Method::POST,
                                "/api/inbox/wait",
                                Some(body),
                                &[],
                                Duration::from_secs(timeout_sec + 15),
                            )
                            .await;
                        if let Some(h) = hb {
                            h.abort();
                        }
                        match res {
                            Ok(v) => {
                                let events: Vec<ChildEvent> = v
                                    .get("events")
                                    .cloned()
                                    .and_then(|x| serde_json::from_value(x).ok())
                                    .unwrap_or_default();
                                let digest = format_events_digest(&events, false);
                                tool_json(&json!({
                                    "host": node.host,
                                    "result": v,
                                    "digest": digest,
                                }))
                            }
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "emit" => {
                        let sid = args
                            .get("session")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| self.parent_session_id.clone());
                        if sid.is_empty() {
                            return tool_error("session is required for action=emit");
                        }
                        let target_parent = args
                            .get("parent_session")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                std::env::var("SRV_PARENT_SESSION_ID").unwrap_or_default()
                            });
                        let body = json!({
                            "kind": args.get("kind").and_then(Value::as_str).unwrap_or("turn_done"),
                            "source": "manual",
                            "summary": args.get("summary").and_then(Value::as_str).unwrap_or(""),
                            "detail": args.get("detail").and_then(Value::as_str).unwrap_or(""),
                            "options": args.get("options").cloned().unwrap_or_else(|| json!([])),
                            "parent_id": target_parent,
                        });
                        match self
                            .node_call(
                                &node,
                                Method::POST,
                                &format!("/api/sessions/{sid}/events"),
                                Some(body),
                            )
                            .await
                        {
                            Ok(v) => tool_json(&json!({ "host": node.host, "emitted": v })),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    other => tool_error(&format!("unsupported srv_inbox action: {other}")),
                }
            }

            "srv_ask" => {
                let max_hops = args
                    .get("max_hops")
                    .and_then(Value::as_i64)
                    .filter(|&v| v > 0)
                    .unwrap_or(self.max_hops)
                    .min(10);
                if self.base_hop >= max_hops {
                    return tool_error(&format!(
                        "agent hop limit reached locally (hop {} >= max_hops {})",
                        self.base_hop, max_hops
                    ));
                }
                let hop_str = self.base_hop.to_string();

                // Parallel batch prompts via POST /api/sessions/ask-batch
                if let Some(prompts_arr) = args.get("prompts").and_then(Value::as_array) {
                    if !prompts_arr.is_empty() {
                        let node = match self.resolve_host(host, false) {
                            Ok(n) => n,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        let need_resolve = prompts_arr.iter().any(|it| {
                            !is_exact_session_id(
                                it.get("session").and_then(Value::as_str).unwrap_or("").trim(),
                            )
                        });
                        let session_rows = if need_resolve {
                            self.node_call(&node, Method::GET, "/api/sessions", None)
                                .await
                                .ok()
                                .and_then(|v| v.as_array().cloned())
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };

                        let default_wait =
                            args.get("wait").and_then(Value::as_bool).unwrap_or(false);
                        let mut any_wait = default_wait;
                        let mut max_timeout = args
                            .get("timeout_sec")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let top_idle = args.get("idle_ms").and_then(Value::as_u64).unwrap_or(0);
                        let top_marker =
                            args.get("done_marker").and_then(Value::as_str).unwrap_or("");

                        let mut clean_items = Vec::with_capacity(prompts_arr.len());
                        for it in prompts_arr {
                            let mut item = pick_fields(
                                it,
                                &[
                                    "session",
                                    "prompt",
                                    "wait",
                                    "timeout_sec",
                                    "idle_ms",
                                    "done_marker",
                                    "idempotency_key",
                                ],
                            );
                            let raw_sel = item
                                .get("session")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            if !is_exact_session_id(&raw_sel) && !session_rows.is_empty() {
                                if let Ok(resolved) = match_session_in_rows(&session_rows, &raw_sel)
                                {
                                    item.insert("session".into(), json!(resolved));
                                }
                            }
                            if !item.contains_key("wait") {
                                if let Some(w) = args.get("wait").and_then(Value::as_bool) {
                                    item.insert("wait".into(), json!(w));
                                }
                            }
                            if item.get("wait").and_then(Value::as_bool) == Some(true) {
                                any_wait = true;
                            }
                            if let Some(ts) = item.get("timeout_sec").and_then(Value::as_u64) {
                                max_timeout = max_timeout.max(ts);
                            }
                            if !item.contains_key("idle_ms") && top_idle > 0 {
                                item.insert("idle_ms".into(), json!(top_idle));
                            }
                            if !item.contains_key("done_marker") && !top_marker.is_empty() {
                                item.insert("done_marker".into(), json!(top_marker));
                            }
                            clean_items.push(Value::Object(item));
                        }

                        let mut body = json!({
                            "prompts": clean_items,
                            "wait": default_wait,
                            "max_hops": max_hops,
                            "hop": self.base_hop,
                        });
                        if max_timeout > 0 {
                            body["timeout_sec"] = json!(max_timeout.min(600));
                        }
                        if top_idle > 0 {
                            body["idle_ms"] = json!(top_idle);
                        }
                        if !top_marker.is_empty() {
                            body["done_marker"] = json!(top_marker);
                        }
                        let wait_sec = max_timeout.clamp(120, 600);
                        let dur = if any_wait {
                            Duration::from_secs(wait_sec + 25)
                        } else {
                            Duration::from_secs(25)
                        };
                        let hb = if any_wait {
                            progress.map(|p| spawn_progress_heartbeat(p, wait_sec, "Waiting for batch SRV prompts..."))
                        } else {
                            None
                        };
                        let res = self
                            .node_call_ex(
                                &node,
                                Method::POST,
                                "/api/sessions/ask-batch",
                                Some(body),
                                &[("X-Srv-Hop", &hop_str)],
                                dur,
                            )
                            .await;
                        if let Some(h) = hb {
                            h.abort();
                        }
                        return match res {
                            Ok(v) => {
                                let mut out = v.as_object().cloned().unwrap_or_default();
                                out.insert("host".into(), json!(node.host));
                                tool_json(&Value::Object(out))
                            }
                            Err(e) => tool_error(&e.to_string()),
                        };
                    }
                }

                let prompt = args.get("prompt").and_then(Value::as_str).unwrap_or("");
                if prompt.trim().is_empty() {
                    return tool_error("prompt (or prompts array) is required");
                }
                let sel = args.get("session").and_then(Value::as_str).unwrap_or("");
                let use_hint = sel.is_empty() || sel.eq_ignore_ascii_case("active");
                let node = match self.resolve_host(host, use_hint) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = match self.resolve_session_id(&node, sel).await {
                    Ok(id) => id,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(true);
                let timeout_sec = args
                    .get("timeout_sec")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                    .unwrap_or(120)
                    .min(600);

                let mut body = pick_fields(
                    &args,
                    &[
                        "prompt",
                        "wait",
                        "timeout_sec",
                        "idle_ms",
                        "done_marker",
                        "idempotency_key",
                    ],
                );
                body.insert("timeout_sec".into(), json!(timeout_sec));
                body.insert("max_hops".into(), json!(max_hops));
                body.insert("hop".into(), json!(self.base_hop));

                let dur = if wait {
                    Duration::from_secs(timeout_sec + 25)
                } else {
                    Duration::from_secs(20)
                };
                let hb = if wait {
                    progress.map(|p| spawn_progress_heartbeat(p, timeout_sec, "Waiting for SRV agent reply..."))
                } else {
                    None
                };
                let path = format!("/api/sessions/{sid}/ask");
                let res = self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        &path,
                        Some(Value::Object(body)),
                        &[("X-Srv-Hop", &hop_str)],
                        dur,
                    )
                    .await;
                if let Some(h) = hb {
                    h.abort();
                }
                match res {
                    Ok(v) => {
                        let mut out = v.as_object().cloned().unwrap_or_default();
                        out.insert("host".into(), json!(node.host));
                        if !out.contains_key("session_id") {
                            out.insert("session_id".into(), json!(sid));
                        }
                        tool_json(&Value::Object(out))
                    }
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_session_ctl" => {
                let act = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };

                // Zero-copy handoff between two sessions
                if act == "handoff" {
                    let from_sel = args.get("session").and_then(Value::as_str).unwrap_or("").trim();
                    let to_sel = args.get("to_session").and_then(Value::as_str).unwrap_or("").trim();
                    if from_sel.is_empty() || to_sel.is_empty() {
                        return tool_error("handoff requires both \"session\" (source) and \"to_session\" (destination)");
                    }
                    let from_id = match self.resolve_session_id(&node, from_sel).await {
                        Ok(id) => id,
                        Err(e) => return tool_error(&e.to_string()),
                    };
                    let to_id = match self.resolve_session_id(&node, to_sel).await {
                        Ok(id) => id,
                        Err(e) => return tool_error(&e.to_string()),
                    };
                    let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(false);
                    let timeout_sec = args.get("timeout_sec").and_then(Value::as_u64).unwrap_or(120).min(600);
                    let body = json!({
                        "from_session": from_id,
                        "to_session": to_id,
                        "note": args.get("note").and_then(Value::as_str).unwrap_or(""),
                        "turns": args.get("turns").and_then(Value::as_u64).unwrap_or(4),
                        "include_diff": args.get("include_diff").and_then(Value::as_bool).unwrap_or(true),
                        "wait": wait,
                        "timeout_sec": timeout_sec,
                    });
                    let dur = if wait { Duration::from_secs(timeout_sec + 25) } else { Duration::from_secs(30) };
                    return match self.node_call_ex(&node, Method::POST, "/api/sessions/handoff", Some(body), &[], dur).await {
                        Ok(v) => tool_json(&json!({"host": node.host, "handoff": v})),
                        Err(e) if is_http_404(&e) => {
                            // Client-side fallback for pre-v4 srv-personal: read source output + ask target!
                            let src_out = self
                                .node_call(&node, Method::GET, &format!("/api/sessions/{from_id}/output?lines=60"), None)
                                .await
                                .unwrap_or_else(|_| json!({}));
                            let note = args.get("note").and_then(Value::as_str).unwrap_or("");
                            let brief = format!(
                                "[SRV HANDOFF from {from_id}]\n{note}\n\nRecent output:\n{}",
                                src_out["text"].as_str().unwrap_or("").trim()
                            );
                            match self
                                .node_call_ex(
                                    &node,
                                    Method::POST,
                                    &format!("/api/sessions/{to_id}/ask"),
                                    Some(json!({"prompt": brief, "wait": wait, "timeout_sec": timeout_sec})),
                                    &[],
                                    dur,
                                )
                                .await
                            {
                                Ok(ar) => tool_json(&json!({"host": node.host, "handoff": {"ok": true, "from_session": from_id, "to_session": to_id, "fallback": true, "ask": ar}})),
                                Err(e2) => tool_error(&e2.to_string()),
                            }
                        }
                        Err(e) => tool_error(&e.to_string()),
                    };
                }

                // Collect single or batch targets
                let mut targets: Vec<String> = Vec::new();
                if let Some(arr) = args.get("sessions").and_then(Value::as_array) {
                    for v in arr {
                        if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            targets.push(s.to_string());
                        }
                    }
                }
                if targets.is_empty() {
                    let sel = args.get("session").and_then(Value::as_str).unwrap_or("").trim();
                    if sel.is_empty() {
                        return tool_error("explicit \"session\" or \"sessions\" array is required");
                    }
                    targets.push(sel.to_string());
                }

                let is_batch = args.get("sessions").and_then(Value::as_array).is_some();
                let mut batch_out = Vec::with_capacity(targets.len());

                for sel in &targets {
                    if matches!(act.as_str(), "close" | "kill" | "restart" | "worktree_cleanup")
                        && (sel.eq_ignore_ascii_case("active") || sel.eq_ignore_ascii_case("latest"))
                    {
                        let msg = format!(
                            "refusing destructive {act} on implicit \"active\" selector; pass an explicit session ID or name"
                        );
                        if !is_batch {
                            return tool_error(&msg);
                        }
                        batch_out.push(json!({"session": sel, "ok": false, "error": msg}));
                        continue;
                    }
                    let sid = match self.resolve_session_id(&node, sel).await {
                        Ok(id) => id,
                        Err(e) => {
                            if !is_batch {
                                return tool_error(&e.to_string());
                            }
                            batch_out.push(json!({"session": sel, "ok": false, "error": e.to_string()}));
                            continue;
                        }
                    };
                    let res = self.exec_single_session_ctl(&node, &sid, &act, &args).await;
                    match res {
                        Ok(val) => {
                            if !is_batch {
                                return tool_json(&val);
                            }
                            batch_out.push(val);
                        }
                        Err(e) => {
                            if !is_batch {
                                return tool_error(&e.to_string());
                            }
                            batch_out.push(json!({"session": sel, "session_id": sid, "ok": false, "error": e.to_string()}));
                        }
                    }
                }
                tool_json(&json!({ "host": node.host, "action": act, "results": batch_out }))
            }

            "srv_browser" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let act = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                match act.as_str() {
                    "status" | "tabs" => match self.node_call(&node, Method::GET, "/api/browser/status", None).await {
                        Ok(v) => tool_json(&json!({"host": node.host, "browser": v})),
                        Err(e) => tool_error(&e.to_string()),
                    },
                    "start" => match self.node_call(&node, Method::POST, "/api/browser/start", Some(json!({}))).await {
                        Ok(v) => tool_json(&json!({"host": node.host, "browser": v})),
                        Err(e) => tool_error(&e.to_string()),
                    },
                    "navigate" => {
                        let url = args.get("url").and_then(Value::as_str).unwrap_or("");
                        let body = pick_fields(&args, &["url", "tab_id"]);
                        if url.trim().is_empty() {
                            return tool_error("url is required for navigate");
                        }
                        match self.node_call(&node, Method::POST, "/api/browser/navigate", Some(Value::Object(body))).await {
                            Ok(v) => tool_json(&json!({"host": node.host, "browser": v})),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "eval" => {
                        let expr = args.get("expression").and_then(Value::as_str).unwrap_or("");
                        if expr.trim().is_empty() {
                            return tool_error("expression is required for eval");
                        }
                        let body = pick_fields(&args, &["tab_id", "expression", "await_promise"]);
                        match self.node_call(&node, Method::POST, "/api/browser/eval", Some(Value::Object(body))).await {
                            Ok(v) => tool_json(&json!({"host": node.host, "eval": v})),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "text" => {
                        let body = pick_fields(&args, &["tab_id", "max_chars"]);
                        match self.node_call(&node, Method::POST, "/api/browser/text", Some(Value::Object(body))).await {
                            Ok(v) => tool_json(&json!({"host": node.host, "page": v})),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "screenshot" => {
                        let inline_image = args.get("inline_image").and_then(Value::as_bool).unwrap_or(false);
                        let body = pick_fields(&args, &["tab_id", "format", "full_page", "save_path"]);
                        match self.node_call(&node, Method::POST, "/api/browser/screenshot", Some(Value::Object(body))).await {
                            Ok(mut v) => {
                                let b64 = v.get("data_base64").and_then(Value::as_str).map(str::to_string);
                                let mime = v.get("mime_type").and_then(Value::as_str).unwrap_or("image/png").to_string();
                                if let Some(obj) = v.as_object_mut() {
                                    obj.remove("data_base64");
                                }
                                let meta_text = serde_json::to_string(&json!({"host": node.host, "screenshot": v})).unwrap_or_default();
                                if inline_image {
                                    if let Some(data) = b64 {
                                        return json!({
                                            "content": [
                                                { "type": "text", "text": meta_text },
                                                { "type": "image", "data": data, "mimeType": mime }
                                            ]
                                        });
                                    }
                                }
                                json!({ "content": [{ "type": "text", "text": meta_text }] })
                            }
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    "new_tab" | "activate_tab" | "close_tab" | "reload" | "click" | "type" | "key" | "wait_selector" => {
                        let mut body = pick_fields(
                            &args,
                            &["action", "tab_id", "url", "selector", "text", "key", "x", "y", "clear", "timeout_ms"],
                        );
                        body.insert("action".into(), json!(act));
                        match self.node_call(&node, Method::POST, "/api/browser/act", Some(Value::Object(body))).await {
                            Ok(v) => tool_json(&json!({"host": node.host, "result": v})),
                            Err(e) => tool_error(&e.to_string()),
                        }
                    }
                    other => tool_error(&format!("unsupported srv_browser action: {other}")),
                }
            }

            "srv_system" => {
                let act = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let nodes = match self.resolve_target_hosts(host, None) {
                    Ok(ns) => ns,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let mut results = Map::new();
                for n in &nodes {
                    let item = match act.as_str() {
                        "stats" => {
                            let sys = self.node_call(n, Method::GET, "/api/system/stats", None).await;
                            let sess = self.node_call(n, Method::GET, "/api/sessions?compact=1", None).await.ok();
                            match sys {
                                Ok(s) => json!({
                                    "stats": s,
                                    "session_count": sess.as_ref().and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
                                    "sessions": sess.unwrap_or_else(|| json!([])),
                                }),
                                Err(e) => json!({"error": e.to_string()}),
                            }
                        }
                        "catalog" => match self.node_call(n, Method::GET, "/api/catalog", None).await {
                            Ok(v) => v,
                            Err(e) => json!({"error": e.to_string()}),
                        },
                        "dirs" => {
                            let p = args.get("path").and_then(Value::as_str).unwrap_or("~");
                            match self.node_call(n, Method::GET, &format!("/api/dirs?path={}", url_encode(p)), None).await {
                                Ok(v) => v,
                                Err(e) => json!({"error": e.to_string()}),
                            }
                        }
                        "mkdir" => {
                            let p = args.get("path").and_then(Value::as_str).unwrap_or("").trim();
                            if p.is_empty() {
                                return tool_error("path is required for mkdir");
                            }
                            match self.node_call(n, Method::POST, "/api/dirs", Some(json!({"path": p}))).await {
                                Ok(v) => v,
                                Err(e) => json!({"error": e.to_string()}),
                            }
                        }
                        "health" => {
                            let t0 = std::time::Instant::now();
                            let stats_ok = self.node_call(n, Method::GET, "/api/system/stats", None).await.is_ok();
                            let sessions = self.node_call(n, Method::GET, "/api/sessions?compact=1", None).await;
                            let browser = self.node_call(n, Method::GET, "/api/browser/status", None).await.ok();
                            json!({
                                "ok": stats_ok && sessions.is_ok(),
                                "rtt_ms": t0.elapsed().as_millis() as u64,
                                "stats_ok": stats_ok,
                                "sessions_ok": sessions.is_ok(),
                                "session_count": sessions.ok().and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0),
                                "browser": browser,
                            })
                        }
                        other => return tool_error(&format!("unsupported srv_system action: {other}")),
                    };
                    results.insert(n.host.clone(), item);
                }
                if nodes.len() == 1 {
                    let h = &nodes[0].host;
                    let v = results.remove(h).unwrap_or(json!({}));
                    return tool_json(&json!({ "host": h, "data": v }));
                }
                tool_json(&json!({ "hosts": Value::Object(results) }))
            }

            "srv_access" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let act = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let gid = args.get("grant_id").and_then(Value::as_str).unwrap_or("").trim();
                let res = match act.as_str() {
                    "list_grants" => self.node_call(&node, Method::GET, "/api/admin/grants", None).await,
                    "create_grant" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for create_grant");
                        }
                        let mut body = pick_fields(
                            &args,
                            &[
                                "label",
                                "full_access",
                                "read_only",
                                "allow_desktop",
                                "allow_web",
                                "allow_shell",
                                "allowed_agents",
                                "allowed_dirs",
                                "max_sessions",
                                "memory_mb",
                                "cpu_percent",
                            ],
                        );
                        body.insert("id".into(), json!(gid));
                        self.node_call(&node, Method::POST, "/api/admin/grants", Some(Value::Object(body))).await
                    }
                    "update_grant" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for update_grant");
                        }
                        let body = pick_fields(
                            &args,
                            &[
                                "label",
                                "status",
                                "full_access",
                                "read_only",
                                "allow_desktop",
                                "allow_web",
                                "allow_shell",
                                "allowed_agents",
                                "allowed_dirs",
                                "max_sessions",
                                "memory_mb",
                                "cpu_percent",
                            ],
                        );
                        self.node_call(&node, Method::PATCH, &format!("/api/admin/grants/{}", url_encode(gid)), Some(Value::Object(body))).await
                    }
                    "delete_grant" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for delete_grant");
                        }
                        self.node_call(&node, Method::DELETE, &format!("/api/admin/grants/{}", url_encode(gid)), None).await
                    }
                    "invite" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for invite");
                        }
                        self.node_call(&node, Method::POST, &format!("/api/admin/grants/{}/invite", url_encode(gid)), None).await
                    }
                    "rotate" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for rotate");
                        }
                        self.node_call(&node, Method::POST, &format!("/api/admin/grants/{}/rotate", url_encode(gid)), None).await
                    }
                    "kick" => {
                        if gid.is_empty() {
                            return tool_error("grant_id is required for kick");
                        }
                        self.node_call(&node, Method::POST, &format!("/api/admin/grants/{}/kick", url_encode(gid)), None).await
                    }
                    "revoke_device" => {
                        let dev = args.get("device_id").and_then(Value::as_str).unwrap_or("").trim();
                        if gid.is_empty() || dev.is_empty() {
                            return tool_error("grant_id and device_id are required for revoke_device");
                        }
                        self.node_call(&node, Method::DELETE, &format!("/api/admin/grants/{}/devices/{}", url_encode(gid), url_encode(dev)), None).await
                    }
                    "list_shares" => {
                        let sel = args.get("session").and_then(Value::as_str).unwrap_or("");
                        let sid = match self.resolve_session_id(&node, sel).await {
                            Ok(id) => id,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        self.node_call(&node, Method::GET, &format!("/api/admin/sessions/{sid}/shares"), None).await
                    }
                    "set_share" => {
                        let sel = args.get("session").and_then(Value::as_str).unwrap_or("");
                        if gid.is_empty() {
                            return tool_error("grant_id is required for set_share");
                        }
                        let sid = match self.resolve_session_id(&node, sel).await {
                            Ok(id) => id,
                            Err(e) => return tool_error(&e.to_string()),
                        };
                        let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                        let read_only = args.get("read_only").and_then(Value::as_bool).unwrap_or(false);
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/admin/sessions/{sid}/shares"),
                            Some(json!({ "grant_id": gid, "enabled": enabled, "read_only": read_only })),
                        ).await
                    }
                    "list_requests" => self.node_call(&node, Method::GET, "/api/admin/access-requests", None).await,
                    "decide_request" => {
                        let rid = args.get("request_id").and_then(Value::as_str).unwrap_or("").trim();
                        let dec = args.get("decision").and_then(Value::as_str).unwrap_or("").trim();
                        if rid.is_empty() || dec.is_empty() {
                            return tool_error("request_id and decision are required");
                        }
                        let ttl = args.get("ttl_sec").and_then(Value::as_i64).unwrap_or(0);
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/admin/access-requests/{}/decide", url_encode(rid)),
                            Some(json!({ "decision": dec, "ttl_sec": ttl })),
                        ).await
                    }
                    "get_protected_paths" => self.node_call(&node, Method::GET, "/api/admin/protected-paths", None).await,
                    "set_protected_paths" => {
                        let paths = args.get("paths").cloned().unwrap_or_else(|| json!([]));
                        self.node_call(&node, Method::PUT, "/api/admin/protected-paths", Some(json!({"paths": paths}))).await
                    }
                    other => Err(anyhow!("unsupported srv_access action: {other}")),
                };
                match res {
                    Ok(v) => tool_json(&json!({ "host": node.host, "action": act, "data": v })),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_files" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let path_arg = args.get("path").and_then(Value::as_str).unwrap_or("").trim();
                if path_arg.is_empty() {
                    return tool_error("path is required");
                }
                let res = match action.as_str() {
                    "list" => {
                        let hidden = args.get("hidden").and_then(Value::as_bool).unwrap_or(false);
                        let mut p = format!("/api/files?path={}", url_encode(path_arg));
                        if hidden {
                            p.push_str("&hidden=1");
                        }
                        self.node_call(&node, Method::GET, &p, None).await
                    }
                    "read" => {
                        let mut p = format!("/api/files/preview?path={}", url_encode(path_arg));
                        if let Some(v) = args.get("offset").and_then(Value::as_i64).filter(|&x| x > 0) {
                            p.push_str(&format!("&offset={v}"));
                        }
                        if let Some(v) = args.get("limit").and_then(Value::as_i64).filter(|&x| x > 0) {
                            p.push_str(&format!("&limit={v}"));
                        }
                        if let Some(v) = args.get("start_line").and_then(Value::as_i64).filter(|&x| x > 0) {
                            p.push_str(&format!("&start_line={v}"));
                        }
                        if let Some(v) = args.get("end_line").and_then(Value::as_i64).filter(|&x| x > 0) {
                            p.push_str(&format!("&end_line={v}"));
                        }
                        self.node_call(&node, Method::GET, &p, None).await
                    }
                    "write" => {
                        let content = args.get("content").and_then(Value::as_str).unwrap_or("");
                        let mut body = Map::new();
                        body.insert("content".into(), json!(content));
                        if let Some(mt) = args
                            .get("expected_mod_time")
                            .and_then(Value::as_i64)
                            .filter(|&x| x > 0)
                        {
                            body.insert("expected_mod_time".into(), json!(mt));
                        }
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/files/write?path={}", url_encode(path_arg)),
                            Some(Value::Object(body)),
                        )
                        .await
                    }
                    "edit" => {
                        let body = Value::Object(pick_fields(
                            &args,
                            &[
                                "path",
                                "target",
                                "replacement",
                                "allow_multiple",
                                "edits",
                                "expected_mod_time",
                            ],
                        ));
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/files/edit?path={}", url_encode(path_arg)),
                            Some(body),
                        )
                        .await
                    }
                    "stat" | "hash" => {
                        self.node_call(
                            &node,
                            Method::GET,
                            &format!("/api/files/hash?path={}", url_encode(path_arg)),
                            None,
                        )
                        .await
                    }
                    "mkdir" => {
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/files/mkdir?path={}", url_encode(path_arg)),
                            Some(json!({ "path": path_arg })),
                        )
                        .await
                        .map(|_| json!({ "path": path_arg, "ok": true }))
                    }
                    "delete" => {
                        let recursive =
                            args.get("recursive").and_then(Value::as_bool).unwrap_or(false);
                        let mut p = format!("/api/files?path={}", url_encode(path_arg));
                        if recursive {
                            p.push_str("&recursive=1");
                        }
                        self.node_call(&node, Method::DELETE, &p, None)
                            .await
                            .map(|_| json!({ "path": path_arg, "deleted": true }))
                    }
                    "rename" => {
                        let to_path = args
                            .get("to_path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        if to_path.is_empty() {
                            return tool_error("to_path is required for rename");
                        }
                        self.node_call(
                            &node,
                            Method::POST,
                            "/api/files/rename",
                            Some(json!({ "from": path_arg, "to": to_path })),
                        )
                        .await
                        .map(|_| json!({ "from": path_arg, "to": to_path, "ok": true }))
                    }
                    "manifest" => {
                        let mut body = Map::new();
                        body.insert("root".into(), json!(path_arg));
                        if let Some(kd) = args.get("known_digest").and_then(Value::as_str) {
                            body.insert("known_digest".into(), json!(kd));
                        }
                        self.node_call(
                            &node,
                            Method::POST,
                            "/api/files/manifest",
                            Some(Value::Object(body)),
                        )
                        .await
                    }
                    "upload" | "download" => {
                        let local = args
                            .get("local_path")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let mode = args.get("mode").and_then(Value::as_str).unwrap_or("");
                        self.transfer_file(&node, &action, Path::new(local), path_arg, mode)
                            .await
                    }
                    "sync_push" | "sync_pull" => {
                        let local = args
                            .get("local_path")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let dir = if action == "sync_pull" { "pull" } else { "push" };
                        self.sync_dir(&node, dir, Path::new(local), path_arg).await
                    }
                    _ => Err(anyhow!("unsupported srv_files action: {action}")),
                };
                match res {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_transfer" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let dir = args.get("direction").and_then(Value::as_str).unwrap_or("");
                let local = args.get("local_path").and_then(Value::as_str).unwrap_or("");
                let remote = args.get("remote_path").and_then(Value::as_str).unwrap_or("");
                let mode = args.get("mode").and_then(Value::as_str).unwrap_or("");
                match self
                    .transfer_file(&node, dir, Path::new(local), remote, mode)
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            "srv_sync" => {
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let dir = args
                    .get("direction")
                    .and_then(Value::as_str)
                    .unwrap_or("push");
                let local_dir = args.get("local_dir").and_then(Value::as_str).unwrap_or("");
                let remote_dir = args.get("remote_dir").and_then(Value::as_str).unwrap_or("");
                match self
                    .sync_dir(&node, dir, Path::new(local_dir), remote_dir)
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }

            other => tool_error(&format!("unknown tool: {other}")),
        }
    }

    async fn exec_single_session_ctl(
        &self,
        node: &NodeServer,
        sid: &str,
        act: &str,
        args: &Value,
    ) -> Result<Value> {
        match act {
            "close" | "kill" => {
                self.node_call(node, Method::POST, &format!("/api/sessions/{sid}/close"), None)
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "ok": true }))
            }
            "restart" | "shell" | "redraw" => {
                self.node_call(node, Method::POST, &format!("/api/sessions/{sid}/{act}"), None)
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "ok": true }))
            }
            "share" | "unshare" => {
                let grant_id = args.get("grant_id").and_then(Value::as_str).unwrap_or("").trim();
                let read_only = args.get("read_only").and_then(Value::as_bool).unwrap_or(false);
                if !grant_id.is_empty() {
                    let v = self
                        .node_call(
                            node,
                            Method::POST,
                            &format!("/api/admin/sessions/{sid}/shares"),
                            Some(json!({
                                "grant_id": grant_id,
                                "enabled": act == "share",
                                "read_only": read_only,
                            })),
                        )
                        .await?;
                    return Ok(json!({ "host": node.host, "session_id": sid, "action": act, "ok": true, "shares": v }));
                }
                self.node_call(
                    node,
                    Method::POST,
                    &format!("/api/sessions/{sid}/visibility"),
                    Some(json!({ "shared": act == "share" })),
                )
                .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "ok": true }))
            }
            "rename" => {
                let new_name = args.get("name").and_then(Value::as_str).unwrap_or("");
                self.node_call(
                    node,
                    Method::POST,
                    &format!("/api/sessions/{sid}/name"),
                    Some(json!({ "name": new_name })),
                )
                .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "name": new_name, "ok": true }))
            }
            "resize" => {
                let cols = args.get("cols").and_then(Value::as_u64).unwrap_or(120).clamp(20, 240);
                let rows = args.get("rows").and_then(Value::as_u64).unwrap_or(40).clamp(6, 240);
                self.node_call(
                    node,
                    Method::POST,
                    &format!("/api/sessions/{sid}/resize"),
                    Some(json!({ "Cols": cols, "Rows": rows })),
                )
                .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "cols": cols, "rows": rows, "ok": true }))
            }
            "signal" => {
                let sig = args.get("signal").and_then(Value::as_str).unwrap_or("SIGINT");
                match self
                    .node_call(
                        node,
                        Method::POST,
                        &format!("/api/sessions/{sid}/signal"),
                        Some(json!({ "signal": sig })),
                    )
                    .await
                {
                    Ok(v) => Ok(json!({ "host": node.host, "session_id": sid, "action": act, "data": v, "ok": true })),
                    Err(e) if is_http_404(&e) && sig.eq_ignore_ascii_case("SIGINT") => {
                        self.node_call(
                            node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/input"),
                            Some(json!({ "type": "key", "text": "Ctrl+C" })),
                        )
                        .await?;
                        Ok(json!({ "host": node.host, "session_id": sid, "action": act, "signal": "SIGINT", "fallback": "Ctrl+C", "ok": true }))
                    }
                    Err(e) => Err(e),
                }
            }
            "auto_approve" => {
                let mode = args.get("mode").and_then(Value::as_str).unwrap_or("safe");
                let v = self
                    .node_call(
                        node,
                        Method::POST,
                        &format!("/api/sessions/{sid}/auto-approve"),
                        Some(json!({ "mode": mode })),
                    )
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "data": v, "ok": true }))
            }
            "feedback" => {
                let mut body = Map::new();
                if let Some(fb) = args.get("feedback").and_then(Value::as_str) {
                    body.insert("feedback".into(), json!(fb));
                }
                if let Some(hint) = args.get("feedback_hint").and_then(Value::as_str) {
                    body.insert("feedback_hint".into(), json!(hint));
                }
                if let Some(sec) = args.get("stall_sec").and_then(Value::as_u64) {
                    body.insert("stall_sec".into(), json!(sec));
                }
                let v = self
                    .node_call(
                        node,
                        Method::POST,
                        &format!("/api/sessions/{sid}/feedback"),
                        Some(Value::Object(body)),
                    )
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "data": v, "ok": true }))
            }
            "inspect" => match self
                .node_call(node, Method::GET, &format!("/api/sessions/{sid}/inspect"), None)
                .await
            {
                Ok(v) => Ok(json!({ "host": node.host, "session_id": sid, "action": act, "inspect": v, "ok": true })),
                Err(e) if is_http_404(&e) => {
                    let out = self
                        .node_call(node, Method::GET, &format!("/api/sessions/{sid}/output"), None)
                        .await?;
                    Ok(json!({ "host": node.host, "session_id": sid, "action": act, "fallback": true, "output": out, "ok": true }))
                }
                Err(e) => Err(e),
            },
            "worktree_diff" => {
                // Works on BOTH v4 and pre-v4 daemons via /inspect or /output + /api/exec!
                let dir = match self
                    .node_call(node, Method::GET, &format!("/api/sessions/{sid}/inspect"), None)
                    .await
                {
                    Ok(v) => {
                        if let Some(git) = v.get("git") {
                            let d = v["dir"].as_str().unwrap_or("");
                            let full_diff = if !d.is_empty() {
                                self.node_call(
                                    node,
                                    Method::POST,
                                    "/api/exec",
                                    Some(json!({"argv": ["git", "diff"], "dir": d, "max_output_bytes": 65536})),
                                )
                                .await
                                .ok()
                                .and_then(|x| x["stdout"].as_str().map(str::to_string))
                                .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            return Ok(json!({
                                "host": node.host,
                                "session_id": sid,
                                "dir": d,
                                "git": git,
                                "diff": full_diff,
                                "ok": true,
                            }));
                        }
                        v["dir"].as_str().unwrap_or("").to_string()
                    }
                    Err(_) => {
                        let out = self
                            .node_call(node, Method::GET, &format!("/api/sessions/{sid}/output"), None)
                            .await?;
                        out["dir"].as_str().unwrap_or("").to_string()
                    }
                };
                if dir.is_empty() {
                    return Err(anyhow!("could not resolve session working directory"));
                }
                let ex = self
                    .node_call(
                        node,
                        Method::POST,
                        "/api/exec",
                        Some(json!({
                            "cmd": "git rev-parse --abbrev-ref HEAD && echo '---STATUS---' && git status --porcelain && echo '---DIFF---' && git diff --stat && git diff",
                            "dir": dir,
                            "max_output_bytes": 65536
                        })),
                    )
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "dir": dir, "exec": ex, "ok": true }))
            }
            "worktree_cleanup" => {
                let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
                let close_session = args.get("close_session").and_then(Value::as_bool).unwrap_or(true);
                let v = self
                    .node_call(
                        node,
                        Method::POST,
                        &format!("/api/sessions/{sid}/worktree-cleanup"),
                        Some(json!({ "force": force, "close_session": close_session })),
                    )
                    .await?;
                Ok(json!({ "host": node.host, "session_id": sid, "action": act, "result": v, "ok": true }))
            }
            _ => Err(anyhow!("unsupported session action: {act}")),
        }
    }

    async fn node_raw_bytes(
        &self,
        node: &NodeServer,
        method: Method,
        api_path: &str,
        body: Bytes,
    ) -> Result<Bytes> {
        if let Some(sock) = node.url.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                let (st, _, raw) = unix_raw_call(
                    Path::new(sock),
                    method,
                    api_path,
                    &[("X-Srv-Role", "owner")],
                    body,
                    Duration::from_secs(60),
                )
                .await?;
                if !st.is_success() {
                    return Err(anyhow!("HTTP {}", st.as_u16()));
                }
                return Ok(raw);
            }
            #[cfg(not(unix))]
            {
                let _ = sock;
                return Err(anyhow!("unix:// node URLs are only supported on Unix"));
            }
        }
        let full_uri = format!("{}{api_path}", node.url.trim_end_matches('/'));
        let req = Request::builder()
            .method(method)
            .uri(&full_uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", node.token))
            .body(Full::new(body))?;
        let res = tokio::time::timeout(Duration::from_secs(60), self.http.request(req))
            .await
            .map_err(|_| anyhow!("timeout"))??;
        if !res.status().is_success() {
            return Err(anyhow!("HTTP {}", res.status().as_u16()));
        }
        Ok(res.into_body().collect().await?.to_bytes())
    }

    pub async fn transfer_file(
        &self,
        node: &NodeServer,
        direction: &str,
        local: &Path,
        remote: &str,
        mode: &str,
    ) -> Result<Value> {
        match direction.trim().to_ascii_lowercase().as_str() {
            "upload" | "push" => {
                let local_sha = hex::encode(sha256_file_uncached(local)?);
                if let Ok(rh) = self
                    .node_call(
                        node,
                        Method::GET,
                        &format!("/api/files/hash?path={}", url_encode(remote)),
                        None,
                    )
                    .await
                {
                    if rh["sha256"].as_str() == Some(local_sha.as_str()) {
                        return Ok(json!({
                            "direction": "upload",
                            "skipped": true,
                            "bytes": 0,
                            "sha256": local_sha,
                        }));
                    }
                }
                let data = std::fs::read(local)?;
                let remote_p = Path::new(remote);
                let dir = remote_p
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "~".into());
                let name = remote_p
                    .file_name()
                    .ok_or_else(|| anyhow!("missing remote filename"))?
                    .to_string_lossy()
                    .into_owned();
                let init = self
                    .node_call(
                        node,
                        Method::POST,
                        "/api/files/upload-init",
                        Some(json!({ "dir": dir, "name": name, "size": data.len() })),
                    )
                    .await?;
                let uid = init["upload_id"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing upload_id"))?;
                let chunk_sz = init["chunk_size"].as_u64().unwrap_or(2 * 1024 * 1024) as usize;
                let mut offset = 0usize;
                while offset < data.len() {
                    let end = (offset + chunk_sz).min(data.len());
                    self.node_raw_bytes(
                        node,
                        Method::PUT,
                        &format!("/api/files/upload-chunk?id={uid}&offset={offset}"),
                        Bytes::copy_from_slice(&data[offset..end]),
                    )
                    .await?;
                    offset = end;
                }
                let mut commit_body = json!({ "id": uid, "sha256": local_sha });
                if !mode.trim().is_empty() {
                    commit_body["mode"] = json!(mode);
                }
                let committed = self
                    .node_call(
                        node,
                        Method::POST,
                        "/api/files/upload-commit",
                        Some(commit_body),
                    )
                    .await?;
                Ok(json!({
                    "direction": "upload",
                    "skipped": false,
                    "bytes": data.len(),
                    "sha256": local_sha,
                    "path": committed["path"],
                }))
            }
            "download" | "pull" => {
                if local.is_file() {
                    if let Ok(local_sha) = sha256_file_uncached(local).map(hex::encode) {
                        if let Ok(rh) = self
                            .node_call(
                                node,
                                Method::GET,
                                &format!("/api/files/hash?path={}", url_encode(remote)),
                                None,
                            )
                            .await
                        {
                            if rh["sha256"].as_str() == Some(local_sha.as_str()) {
                                return Ok(json!({
                                    "direction": "download",
                                    "skipped": true,
                                    "bytes": 0,
                                    "sha256": local_sha,
                                }));
                            }
                        }
                    }
                }
                let raw = self
                    .node_raw_bytes(
                        node,
                        Method::GET,
                        &format!("/api/files/download?path={}", url_encode(remote)),
                        Bytes::new(),
                    )
                    .await?;
                if let Some(parent) = local.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(local, &raw)?;
                Ok(json!({
                    "direction": "download",
                    "skipped": false,
                    "bytes": raw.len(),
                }))
            }
            _ => Err(anyhow!("direction must be upload or download")),
        }
    }

    pub async fn sync_dir(
        &self,
        node: &NodeServer,
        direction: &str,
        local_dir: &Path,
        remote_dir: &str,
    ) -> Result<Value> {
        let cache = ShardedHashCache::new();
        let local_man = if local_dir.is_dir() {
            build_merkle_manifest(local_dir, &cache, None)?
        } else {
            std::fs::create_dir_all(local_dir)?;
            build_merkle_manifest(local_dir, &cache, None)?
        };
        let local_digest = hex::encode(local_man.merkle_root);
        let remote_man = self
            .node_call(
                node,
                Method::POST,
                "/api/files/manifest",
                Some(json!({
                    "root": remote_dir,
                    "known_digest": local_digest,
                })),
            )
            .await
            .unwrap_or_else(|_| json!({ "unchanged": false, "files": [] }));
        if remote_man["unchanged"].as_bool() == Some(true) {
            return Ok(json!({
                "direction": direction,
                "unchanged": true,
                "transferred": 0,
                "skipped": local_man.entries.len(),
            }));
        }
        let mut remote_hashes = std::collections::HashMap::new();
        for key in ["files", "entries"] {
            if let Some(arr) = remote_man.get(key).and_then(Value::as_array) {
                for e in arr {
                    let p = e
                        .get("path")
                        .or_else(|| e.get("rel_path"))
                        .and_then(Value::as_str);
                    let h = e.get("sha256").and_then(Value::as_str);
                    if let (Some(p), Some(h)) = (p, h) {
                        remote_hashes.insert(p.to_string(), h.to_string());
                    }
                }
            }
        }

        if direction == "push" {
            let mut uploaded = 0usize;
            let mut skipped = 0usize;
            for entry in &local_man.entries {
                let hex_h = hex::encode(entry.sha256);
                if remote_hashes.get(&entry.rel_path).map(String::as_str) == Some(hex_h.as_str()) {
                    skipped += 1;
                    continue;
                }
                let remote_target =
                    format!("{}/{}", remote_dir.trim_end_matches('/'), entry.rel_path);
                if let Some(parent) = Path::new(&remote_target).parent() {
                    let p_str = parent.to_string_lossy();
                    let _ = self
                        .node_call(
                            node,
                            Method::POST,
                            &format!("/api/files/mkdir?path={}", url_encode(&p_str)),
                            Some(json!({ "path": p_str })),
                        )
                        .await;
                }
                self.transfer_file(
                    node,
                    "upload",
                    &local_dir.join(&entry.rel_path),
                    &remote_target,
                    "",
                )
                .await?;
                uploaded += 1;
            }
            return Ok(json!({
                "direction": "push",
                "unchanged": false,
                "uploaded": uploaded,
                "skipped": skipped,
            }));
        } else if direction == "pull" {
            let local_map: std::collections::HashMap<String, String> = local_man
                .entries
                .iter()
                .map(|e| (e.rel_path.clone(), hex::encode(e.sha256)))
                .collect();
            let mut downloaded = 0usize;
            let mut skipped = 0usize;
            for (rel, rsha) in &remote_hashes {
                if local_map.get(rel).map(String::as_str) == Some(rsha.as_str()) {
                    skipped += 1;
                    continue;
                }
                let remote_src = format!("{}/{}", remote_dir.trim_end_matches('/'), rel);
                self.transfer_file(node, "download", &local_dir.join(rel), &remote_src, "")
                    .await?;
                downloaded += 1;
            }
            return Ok(json!({
                "direction": "pull",
                "unchanged": false,
                "downloaded": downloaded,
                "skipped": skipped,
            }));
        }
        Err(anyhow!("unsupported sync direction: {direction}"))
    }

    async fn maybe_piggyback_child_events(&self, tool_res: &mut Value) {
        let mut child_ids: Vec<String> = Vec::new();
        let mut target_host = self.default_host.clone();
        if self.parent_session_id.is_empty() {
            let g = self.spawned_children.lock().unwrap();
            if g.is_empty() {
                return;
            }
            if let Some((h, _)) = g.first() {
                target_host = h.clone();
            }
            for (h, cid) in g.iter() {
                if h.eq_ignore_ascii_case(&target_host) {
                    child_ids.push(cid.clone());
                }
            }
        }
        let Ok(node) = self.resolve_host(&target_host, false) else {
            return;
        };
        let events: Vec<ChildEvent> = if !self.parent_session_id.is_empty() {
            match self
                .node_call_ex(
                    &node,
                    Method::POST,
                    &format!("/api/sessions/{}/inbox/drain", self.parent_session_id),
                    Some(json!({})),
                    &[],
                    Duration::from_millis(300),
                )
                .await
            {
                Ok(v) => v
                    .get("events")
                    .cloned()
                    .and_then(|x| serde_json::from_value(x).ok())
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        } else if !child_ids.is_empty() {
            match self
                .node_call_ex(
                    &node,
                    Method::POST,
                    "/api/inbox/wait",
                    Some(json!({
                        "child_ids": child_ids,
                        "after_seq": 0,
                        "timeout_sec": 1,
                        "mark_delivered": true,
                    })),
                    &[],
                    Duration::from_millis(300),
                )
                .await
            {
                Ok(v) => v
                    .get("events")
                    .cloned()
                    .and_then(|x| serde_json::from_value(x).ok())
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        } else {
            Vec::new()
        };
        if events.is_empty() {
            return;
        }
        let digest = format_events_digest(&events, false);
        if let Some(txt) = tool_res
            .get("content")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            if let Ok(mut parsed) = serde_json::from_str::<Value>(&txt) {
                if let Some(obj) = parsed.as_object_mut() {
                    obj.insert("_child_events".into(), serde_json::to_value(&events).unwrap_or(json!([])));
                    obj.insert("_child_events_digest".into(), json!(digest));
                    if let Some(tmut) = tool_res["content"][0].get_mut("text") {
                        *tmut = json!(serde_json::to_string(&parsed).unwrap_or(txt));
                    }
                }
            }
        }
    }

    fn spawn_channel_forwarder(&self, notif_tx: mpsc::UnboundedSender<Vec<u8>>) -> tokio::task::JoinHandle<()> {
        let cfg_path = self.cfg_path.clone();
        let default_host = self.default_host.clone();
        let http = self.http.clone();
        let parent_id = self.parent_session_id.clone();
        let channel_enabled = self.channel_enabled.clone();
        let spawned_children = self.spawned_children.clone();
        let channel_wake = self.channel_wake.clone();

        tokio::spawn(async move {
            let poller = McpServer {
                cfg_path,
                default_host: default_host.clone(),
                http,
                base_hop: 0,
                max_hops: 4,
                parent_session_id: parent_id.clone(),
                session_owner: String::new(),
                channel_enabled: channel_enabled.clone(),
                spawned_children: spawned_children.clone(),
                channel_wake: channel_wake.clone(),
            };
            let mut after_seq: u64 = 0;

            loop {
                if !channel_enabled.load(Ordering::Relaxed) {
                    tokio::select! {
                        _ = channel_wake.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                    continue;
                }
                let child_snapshot: Vec<(String, String)> =
                    spawned_children.lock().unwrap().clone();
                if parent_id.is_empty() && child_snapshot.is_empty() {
                    tokio::select! {
                        _ = channel_wake.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                    continue;
                }

                let target_host = child_snapshot
                    .first()
                    .map(|(h, _)| h.clone())
                    .unwrap_or_else(|| default_host.clone());
                let Ok(node) = poller.resolve_host(&target_host, false) else {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                };
                let child_ids: Vec<String> = child_snapshot
                    .iter()
                    .filter(|(h, _)| h.eq_ignore_ascii_case(&node.host))
                    .map(|(_, id)| id.clone())
                    .collect();

                let body = json!({
                    "parent_session": parent_id,
                    "child_ids": child_ids,
                    "after_seq": after_seq,
                    "timeout_sec": 20,
                    "channel": true,
                    "mark_delivered": true,
                });
                match poller
                    .node_call_ex(
                        &node,
                        Method::POST,
                        "/api/inbox/wait",
                        Some(body),
                        &[],
                        Duration::from_secs(28),
                    )
                    .await
                {
                    Ok(v) => {
                        if let Ok(resp) = serde_json::from_value::<InboxWaitResponse>(v) {
                            if resp.last_seq > after_seq {
                                after_seq = resp.last_seq;
                            }
                            for ev in resp.events {
                                let content = format_events_digest(std::slice::from_ref(&ev), false);
                                let notif = json!({
                                    "jsonrpc": "2.0",
                                    "method": "notifications/claude/channel",
                                    "params": {
                                        "content": content,
                                        "meta": {
                                            "event": ev.kind,
                                            "child_id": ev.child_id,
                                            "child_name": ev.child_name,
                                            "agent": ev.child_agent,
                                            "host": node.host,
                                            "seq": ev.seq.to_string(),
                                            "source": ev.source,
                                        }
                                    }
                                });
                                if let Ok(mut bytes) = serde_json::to_vec(&notif) {
                                    bytes.push(b'\n');
                                    if notif_tx.send(bytes).is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        })
    }

    pub async fn serve_streams<R, W>(&self, reader: R, mut writer: W) -> Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = reader;
        let mut line_buf = Vec::with_capacity(4096);
        let mut out_buf = Vec::with_capacity(8192);
        let (notif_tx, mut notif_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let channel_task = self.spawn_channel_forwarder(notif_tx.clone());

        loop {
            while let Ok(notif) = notif_rx.try_recv() {
                writer.write_all(&notif).await?;
                writer.flush().await?;
            }
            line_buf.clear();
            // Concurrently flush server-pushed channel notifications EVEN WHILE IDLE waiting on stdin!
            let n = loop {
                tokio::select! {
                    res = lines.read_until(b'\n', &mut line_buf) => break res?,
                    Some(notif) = notif_rx.recv() => {
                        writer.write_all(&notif).await?;
                        writer.flush().await?;
                    }
                }
            };
            if n == 0 {
                break;
            }
            let emit = {
                let mut handle_fut = std::pin::pin!(self.handle_line_with_sink(
                    &line_buf,
                    &mut out_buf,
                    Some(&notif_tx),
                ));
                loop {
                    tokio::select! {
                        res = &mut handle_fut => break res,
                        Some(notif) = notif_rx.recv() => {
                            writer.write_all(&notif).await?;
                            writer.flush().await?;
                        }
                    }
                }
            };
            while let Ok(notif) = notif_rx.try_recv() {
                writer.write_all(&notif).await?;
            }
            if emit {
                writer.write_all(&out_buf).await?;
            }
            writer.flush().await?;
        }
        channel_task.abort();
        Ok(())
    }

    pub async fn serve_stdio(&self) -> Result<()> {
        let stdin = BufReader::with_capacity(256 * 1024, tokio::io::stdin());
        let stdout = tokio::io::stdout();
        self.serve_streams(stdin, stdout).await
    }
}

fn detect_claude_channel_parent() -> bool {
    if let Ok(v) = std::env::var("SRV_MCP_CHANNEL") {
        let low = v.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "1" | "true" | "on" | "yes") {
            return true;
        }
        if matches!(low.as_str(), "0" | "false" | "off" | "no") {
            return false;
        }
    }
    if std::env::var_os("ANTIGRAVITY_AGENT").is_some()
        || std::env::var_os("ANTIGRAVITY_CONVERSATION_ID").is_some()
    {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        let ppid = unsafe { libc::getppid() };
        if ppid > 1 {
            if let Ok(raw) = std::fs::read(format!("/proc/{ppid}/cmdline")) {
                let parts: Vec<String> = raw
                    .split(|&b| b == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8_lossy(s).into_owned())
                    .collect();
                let has_channels = parts.iter().any(|a| a == "--channels" || a.starts_with("--channels="));
                let has_srv = parts.iter().any(|a| a.contains("server:srv"));
                if has_channels && has_srv {
                    return true;
                }
            }
        }
    }
    false
}

fn spawn_progress_heartbeat(
    sink: ProgressSink,
    timeout_sec: u64,
    label: &'static str,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut elapsed = 0u64;
        sink.emit(0, Some(timeout_sec), label);
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        tick.tick().await;
        loop {
            tick.tick().await;
            elapsed = elapsed.saturating_add(5);
            sink.emit(
                elapsed.min(timeout_sec),
                Some(timeout_sec),
                &format!("{label} ({elapsed}s / {timeout_sec}s)"),
            );
            if elapsed >= timeout_sec {
                break;
            }
        }
    })
}

fn is_http_404(err: &anyhow::Error) -> bool {
    err.to_string().contains("HTTP 404")
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let Some(&first) = s.first() {
        if first.is_ascii_whitespace() {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = s.last() {
        if last.is_ascii_whitespace() {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn write_rpc_error(id_raw: &str, code: i32, msg: &str, out: &mut Vec<u8>) {
    let val = json!({
        "jsonrpc": "2.0",
        "id": serde_json::from_str::<Value>(id_raw).unwrap_or(Value::Null),
        "error": { "code": code, "message": msg }
    });
    out.clear();
    let _ = serde_json::to_writer(&mut *out, &val);
    out.push(b'\n');
}

fn tool_json(v: &Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string(v).unwrap_or_default() }]
    })
}

fn tool_error(msg: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": format!("Error: {msg}") }],
        "isError": true
    })
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Registers `srv mcp` cleanly in Antigravity (`~/.gemini/config/mcp_config.json`) AND
/// Claude Code (`~/.claude.json` + `MCP_TOOL_TIMEOUT` in `~/.claude/settings.json`).
pub fn install_mcp_config(home: &Path, binary_path: &Path) -> Result<Vec<PathBuf>> {
    let mut updated = Vec::new();
    let bin = binary_path.to_string_lossy().into_owned();

    // 1. Antigravity global MCP config
    let agy_primary = home.join(".gemini/config/mcp_config.json");
    if let Some(parent) = agy_primary.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut root: Value = std::fs::read(&agy_primary)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    if !root.is_object() {
        root = json!({});
    }
    if root.get("mcpServers").and_then(Value::as_object).is_none() {
        root["mcpServers"] = json!({});
    }
    root["mcpServers"]["srv"] = json!({
        "command": bin,
        "args": ["mcp"],
        "disabled": false,
        "timeoutSeconds": 600,
    });
    std::fs::write(&agy_primary, serde_json::to_vec_pretty(&root)?)?;
    updated.push(agy_primary);

    // 1b. Antigravity bidirectional child↔parent lifecycle hooks (`~/.gemini/config/hooks.json`)
    let agy_hooks = home.join(".gemini/config/hooks.json");
    let mut hroot: Value = std::fs::read(&agy_hooks)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    if !hroot.is_object() {
        hroot = json!({});
    }
    hroot["srv-feedback"] = json!({
        "PreToolUse": [
            {
                "matcher": "ask_question",
                "hooks": [
                    {
                        "type": "command",
                        "command": format!("\"{bin}\" hook-emit --harness agy --event PreToolUse"),
                        "timeout": 5
                    }
                ]
            }
        ],
        "PreInvocation": [
            {
                "type": "command",
                "command": format!("\"{bin}\" hook-drain --harness agy --event PreInvocation"),
                "timeout": 5
            }
        ],
        "Stop": [
            {
                "type": "command",
                "command": format!("\"{bin}\" hook-emit --harness agy --event Stop"),
                "timeout": 5
            },
            {
                "type": "command",
                "command": format!("\"{bin}\" hook-drain --harness agy --event Stop"),
                "timeout": 5
            }
        ]
    });
    std::fs::write(&agy_hooks, serde_json::to_vec_pretty(&hroot)?)?;
    updated.push(agy_hooks);

    // 2. Claude Code user-scoped MCP config (`~/.claude.json`)
    let claude_json = home.join(".claude.json");
    if claude_json.exists() || home.join(".claude").is_dir() {
        let mut croot: Value = std::fs::read(&claude_json)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}));
        if !croot.is_object() {
            croot = json!({});
        }
        if croot.get("mcpServers").and_then(Value::as_object).is_none() {
            croot["mcpServers"] = json!({});
        }
        croot["mcpServers"]["srv"] = json!({
            "type": "stdio",
            "command": bin,
            "args": ["mcp"],
            "env": {},
        });
        std::fs::write(&claude_json, serde_json::to_vec_pretty(&croot)?)?;
        updated.push(claude_json);

        // Ensure MCP_TOOL_TIMEOUT >= 600000 + idempotent srv-feedback hooks in ~/.claude/settings.json
        let settings_path = home.join(".claude/settings.json");
        if settings_path.is_file() {
            if let Ok(mut sroot) = std::fs::read(&settings_path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .ok_or_else(|| anyhow!("skip"))
            {
                if sroot.is_object() {
                    if sroot.get("env").and_then(Value::as_object).is_none() {
                        sroot["env"] = json!({});
                    }
                    if sroot["env"].get("MCP_TOOL_TIMEOUT").is_none() {
                        sroot["env"]["MCP_TOOL_TIMEOUT"] = json!("600000");
                    }
                    if sroot.get("hooks").and_then(Value::as_object).is_none() {
                        sroot["hooks"] = json!({});
                    }
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "PreToolUse",
                        Some("AskUserQuestion"),
                        &format!("\"{bin}\" hook-emit --harness claude --event PreToolUse"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "PermissionRequest",
                        Some(""),
                        &format!("\"{bin}\" hook-emit --harness claude --event PermissionRequest"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "Notification",
                        Some(""),
                        &format!("\"{bin}\" hook-emit --harness claude --event Notification"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "PostToolUse",
                        Some(""),
                        &format!("\"{bin}\" hook-drain --harness claude --event PostToolUse"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "UserPromptSubmit",
                        None,
                        &format!("\"{bin}\" hook-drain --harness claude --event UserPromptSubmit"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "Stop",
                        None,
                        &format!("\"{bin}\" hook-emit --harness claude --event Stop"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "Stop",
                        None,
                        &format!("\"{bin}\" hook-drain --harness claude --event Stop"),
                        5,
                    );
                    upsert_claude_hook(
                        &mut sroot["hooks"],
                        "SessionEnd",
                        None,
                        &format!("\"{bin}\" hook-emit --harness claude --event SessionEnd"),
                        5,
                    );
                    let _ = std::fs::write(&settings_path, serde_json::to_vec_pretty(&sroot)?);
                    updated.push(settings_path);
                }
            }
        }
    }

    Ok(updated)
}

fn upsert_claude_hook(
    hooks_obj: &mut Value,
    event_key: &str,
    matcher: Option<&str>,
    cmd: &str,
    timeout: u64,
) {
    if hooks_obj.get(event_key).and_then(Value::as_array).is_none() {
        hooks_obj[event_key] = json!([]);
    }
    let arr = hooks_obj[event_key].as_array_mut().unwrap();
    // Idempotent replace if already installed (match on `hook-emit`/`hook-drain` + event flag)
    let sig = if cmd.contains("hook-emit") {
        format!("hook-emit --harness claude --event {event_key}")
    } else {
        format!("hook-drain --harness claude --event {event_key}")
    };
    let mut entry = json!({
        "hooks": [{
            "type": "command",
            "command": cmd,
            "timeout": timeout,
        }]
    });
    if let Some(m) = matcher {
        if !m.is_empty() {
            entry["matcher"] = json!(m);
        }
    }
    for slot in arr.iter_mut() {
        let already = slot
            .get("hooks")
            .and_then(Value::as_array)
            .map(|hs| {
                hs.iter().any(|h| {
                    h.get("command")
                        .and_then(Value::as_str)
                        .map(|c| c.contains(&sig))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if already {
            *slot = entry;
            return;
        }
    }
    arr.push(entry);
}

/// Exports Antigravity lazy-MCP schema files (`<tool>.json` + `instructions.md`) into `dir`.
pub fn export_tool_schemas(dir: &Path) -> Result<usize> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("instructions.md"), format!("{MCP_INSTRUCTIONS}\n"))?;
    let tools = build_tools_schema_dynamic();
    let mut count = 0usize;
    if let Some(arr) = tools.as_array() {
        for td in arr {
            if let Some(name) = td.get("name").and_then(Value::as_str) {
                let doc = json!({
                    "name": name,
                    "description": td.get("description").cloned().unwrap_or_else(|| json!("")),
                    "parameters": td.get("inputSchema").cloned().unwrap_or_else(|| json!({"type":"object"})),
                });
                std::fs::write(dir.join(format!("{name}.json")), serde_json::to_vec(&doc)?)?;
                count += 1;
            }
        }
    }
    Ok(count)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pty_worker::{spawn_worker_unix, PtyHub};
    use http::{Response, StatusCode};
    use hyper::body::Incoming;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn rust_mcp_stdio_roundtrip_initialize_tools_resources_and_live_unix_ops() {
        let tmp = std::env::temp_dir().join(format!("srv-core-mcp-v4-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let worker_sock = tmp.join("worker.sock");
        let hub = PtyHub::new(tmp.clone());
        let wh = spawn_worker_unix(worker_sock.clone(), hub).await.unwrap();

        let cfg_path = tmp.join("config.yaml");
        std::fs::write(
            &cfg_path,
            format!(
                "servers:\n  - host: local-rs\n    url: unix://{}\n    token: dummy-tok\n",
                worker_sock.display()
            ),
        )
        .unwrap();

        let mcp = McpServer::new(cfg_path, "local-rs".into());
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"srv://hosts"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"srv_exec","arguments":{"host":"local-rs","argv":["/bin/echo","HELLO_RUST_MCP_V4"]}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"srv_system","arguments":{"host":"local-rs","action":"health"}}}"#,
            "\n"
        );
        let mut output = Vec::new();
        mcp.serve_streams(BufReader::new(input.as_bytes()), &mut output)
            .await
            .unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(lines[0]["result"]["serverInfo"]["version"], "4.0.0-rust");
        assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 18);
        assert!(lines[2]["result"]["resources"].as_array().unwrap().len() >= 3);
        assert!(lines[3]["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("local-rs"));
        let exec_text = lines[4]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(exec_text.contains("HELLO_RUST_MCP_V4"), "exec output: {exec_text}");
        let health_text = lines[5]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(health_text.contains("\"stats_ok\":true"), "health output: {health_text}");

        // Live session lifecycle: spawn with env + inspect + signal + handoff + batch close
        let s1 = mcp
            .call_tool(
                "srv_new_session",
                json!({
                    "host": "local-rs",
                    "agent": "shell",
                    "dir": tmp.to_string_lossy(),
                    "name": "worker-a",
                    "env": {"SRV_TEST_FLAG": "V4_OK"},
                }),
            )
            .await;
        let s1_v: Value = serde_json::from_str(s1["content"][0]["text"].as_str().unwrap()).unwrap();
        let sid1 = s1_v["session_id"].as_str().unwrap().to_string();

        let s2 = mcp
            .call_tool(
                "srv_new_session",
                json!({
                    "host": "local-rs",
                    "agent": "shell",
                    "dir": tmp.to_string_lossy(),
                    "name": "worker-b",
                }),
            )
            .await;
        let s2_v: Value = serde_json::from_str(s2["content"][0]["text"].as_str().unwrap()).unwrap();
        let sid2 = s2_v["session_id"].as_str().unwrap().to_string();

        // Confirm custom env var propagated into child PTY
        let ask1 = mcp
            .call_tool(
                "srv_ask",
                json!({
                    "host": "local-rs",
                    "session": sid1,
                    "prompt": "echo ENV=$SRV_TEST_FLAG",
                    "wait": true,
                    "done_marker": "ENV=V4_OK",
                    "timeout_sec": 10,
                }),
            )
            .await;
        assert!(ask1["content"][0]["text"].as_str().unwrap().contains("ENV=V4_OK"));

        // Confirm inspect returns real PID/RSS/state
        let insp = mcp
            .call_tool(
                "srv_read",
                json!({"host": "local-rs", "session": sid1, "inspect": true}),
            )
            .await;
        let insp_txt = insp["content"][0]["text"].as_str().unwrap();
        assert!(insp_txt.contains("\"proc_count\""), "inspect: {insp_txt}");

        // Confirm signal + auto_approve + handoff + batch close
        let sig = mcp
            .call_tool(
                "srv_session_ctl",
                json!({"host": "local-rs", "session": sid1, "action": "signal", "signal": "SIGINT"}),
            )
            .await;
        assert!(sig.get("isError").and_then(Value::as_bool) != Some(true));

        let ho = mcp
            .call_tool(
                "srv_session_ctl",
                json!({"host": "local-rs", "session": sid1, "to_session": sid2, "action": "handoff", "note": "take over", "include_diff": false}),
            )
            .await;
        assert!(ho.get("isError").and_then(Value::as_bool) != Some(true), "handoff: {ho}");

        let cl = mcp
            .call_tool(
                "srv_session_ctl",
                json!({"host": "local-rs", "sessions": [sid1, sid2], "action": "close"}),
            )
            .await;
        assert!(cl.get("isError").and_then(Value::as_bool) != Some(true), "batch close: {cl}");

        // Verify install_mcp_config writes both Antigravity and Claude Code configs cleanly
        let fake_home = tmp.join("fake_home");
        std::fs::create_dir_all(fake_home.join(".claude")).unwrap();
        std::fs::write(fake_home.join(".claude/settings.json"), r#"{"env":{}}"#).unwrap();
        let installed = install_mcp_config(&fake_home, Path::new("/usr/local/bin/srv")).unwrap();
        assert_eq!(installed.len(), 4);
        let agy_cfg: Value = serde_json::from_slice(&std::fs::read(fake_home.join(".gemini/config/mcp_config.json")).unwrap()).unwrap();
        assert_eq!(agy_cfg["mcpServers"]["srv"]["timeoutSeconds"], 600);
        let agy_hooks: Value = serde_json::from_slice(&std::fs::read(fake_home.join(".gemini/config/hooks.json")).unwrap()).unwrap();
        assert!(agy_hooks["srv-feedback"]["PreToolUse"].is_array());
        assert!(agy_hooks["srv-feedback"]["PreInvocation"].is_array());
        assert!(agy_hooks["srv-feedback"]["Stop"].is_array());
        let cc_cfg: Value = serde_json::from_slice(&std::fs::read(fake_home.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(cc_cfg["mcpServers"]["srv"]["command"], "/usr/local/bin/srv");
        let cc_set: Value = serde_json::from_slice(&std::fs::read(fake_home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(cc_set["env"]["MCP_TOOL_TIMEOUT"], "600000");
        assert!(cc_set["hooks"]["PreToolUse"].is_array());
        assert!(cc_set["hooks"]["PermissionRequest"].is_array());
        assert!(cc_set["hooks"]["Stop"].as_array().unwrap().len() == 2);
        // Re-running install_mcp_config must be strictly idempotent (no duplicate hooks!)
        let _ = install_mcp_config(&fake_home, Path::new("/usr/local/bin/srv")).unwrap();
        let cc_set2: Value = serde_json::from_slice(&std::fs::read(fake_home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(cc_set2["hooks"]["Stop"].as_array().unwrap().len(), 2);

        wh.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[allow(dead_code)]
    #[tokio::test]
    async fn strict_disallow_unknown_fields_compat_all_mcp_tools() {
        const SID: &str = "0123456789abcdef0123456789abcdef";

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictInput {
            #[serde(rename = "type")]
            _kind: String,
            text: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictAsk {
            prompt: String,
            #[serde(default)]
            wait: Option<bool>,
            #[serde(default)]
            timeout_sec: i64,
            #[serde(default)]
            idle_ms: i64,
            #[serde(default)]
            done_marker: String,
            #[serde(default)]
            idempotency_key: String,
            #[serde(default)]
            max_hops: i64,
            #[serde(default)]
            hop: i64,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictExec {
            #[serde(default)]
            cmd: String,
            #[serde(default)]
            argv: Vec<String>,
            #[serde(default)]
            dir: String,
            #[serde(default)]
            timeout_sec: i64,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictEdit {
            path: String,
            #[serde(default)]
            target: String,
            #[serde(default)]
            replacement: String,
            #[serde(default)]
            allow_multiple: bool,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictName {
            name: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictResize {
            #[serde(rename = "Cols")]
            cols: usize,
            #[serde(rename = "Rows")]
            rows: usize,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictVis {
            shared: bool,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictWrite {
            content: String,
            #[serde(default)]
            expected_mod_time: i64,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct StrictRenameFile {
            from: String,
            to: String,
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let builder =
                hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let b = builder.clone();
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let svc = service_fn(|req: Request<Incoming>| async move {
                        let method = req.method().clone();
                        let path = req.uri().path().to_string();
                        let body = req.into_body().collect().await.unwrap().to_bytes();
                        let ok = |v: Value| {
                            Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Full::new(Bytes::from(serde_json::to_vec(&v).unwrap())))
                                .unwrap()
                        };
                        let bad = |msg: &str| {
                            Response::builder()
                                .status(StatusCode::BAD_REQUEST)
                                .body(Full::new(Bytes::from(msg.to_string())))
                                .unwrap()
                        };

                        let resp = match (method, path.as_str()) {
                            (Method::GET, "/api/sessions") => ok(json!([{
                                "id": SID, "name": "worker-alpha", "agent": "agy", "dir": "/tmp", "updated": 100
                            }])),
                            (Method::POST, p) if p == format!("/api/sessions/{SID}/input") => {
                                match serde_json::from_slice::<StrictInput>(&body) {
                                    Ok(i) if !i.text.is_empty() => Response::builder()
                                        .status(StatusCode::NO_CONTENT)
                                        .body(Full::new(Bytes::new()))
                                        .unwrap(),
                                    _ => bad("Invalid JSON"),
                                }
                            }
                            (Method::POST, p) if p == format!("/api/sessions/{SID}/ask") => {
                                match serde_json::from_slice::<StrictAsk>(&body) {
                                    Ok(a) => ok(json!({
                                        "id": SID, "status": "ok", "reply": format!("echo:{}", a.prompt)
                                    })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, "/api/exec") => {
                                match serde_json::from_slice::<StrictExec>(&body) {
                                    Ok(x) => ok(json!({ "exit_code": 0, "stdout": x.cmd })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, "/api/files/edit") => {
                                match serde_json::from_slice::<StrictEdit>(&body) {
                                    Ok(x) => ok(json!({ "path": x.path, "replacements": 1 })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, p) if p == format!("/api/sessions/{SID}/name") => {
                                match serde_json::from_slice::<StrictName>(&body) {
                                    Ok(x) => ok(json!({ "id": SID, "name": x.name })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, p) if p == format!("/api/sessions/{SID}/resize") => {
                                match serde_json::from_slice::<StrictResize>(&body) {
                                    Ok(x) if x.cols == 140 && x.rows == 45 => Response::builder()
                                        .status(StatusCode::NO_CONTENT)
                                        .body(Full::new(Bytes::new()))
                                        .unwrap(),
                                    _ => bad("Invalid JSON"),
                                }
                            }
                            (Method::POST, p)
                                if p == format!("/api/sessions/{SID}/visibility") =>
                            {
                                match serde_json::from_slice::<StrictVis>(&body) {
                                    Ok(x) => ok(json!({ "shared": x.shared })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, "/api/files/write") => {
                                match serde_json::from_slice::<StrictWrite>(&body) {
                                    Ok(x) => ok(json!({ "size": x.content.len() })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            (Method::POST, "/api/files/rename") => {
                                match serde_json::from_slice::<StrictRenameFile>(&body) {
                                    Ok(x) => ok(json!({ "from": x.from, "to": x.to })),
                                    Err(e) => bad(&format!("Invalid JSON: {e}")),
                                }
                            }
                            _ => bad(&format!("unexpected route {path}")),
                        };
                        Ok::<_, std::convert::Infallible>(resp)
                    });
                    let _ = b.serve_connection(io, svc).await;
                });
            }
        });

        let tmp = std::env::temp_dir().join(format!("srv-mcp-strict-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg_path = tmp.join("config.yaml");
        std::fs::write(
            &cfg_path,
            format!("servers:\n  - host: srv1\n    url: http://{addr}\n    token: tok\n"),
        )
        .unwrap();
        let mcp = McpServer::new(cfg_path, "srv1".into());

        let cases = [
            ("srv_send", json!({"host":"srv1","session":"worker-alpha","key":"enter"})),
            ("srv_send", json!({"host":"srv1","session":SID,"text":"hello","raw":true})),
            ("srv_send", json!({"host":"srv1","session":SID,"type":"prompt","text":"ls"})),
            ("srv_ask", json!({"host":"srv1","session":"worker-alpha","prompt":"ping","wait":false})),
            ("srv_exec", json!({"host":"srv1","cmd":"uname -a","dir":"/tmp","timeout_sec":30})),
            ("srv_edit", json!({"host":"srv1","path":"/tmp/a.txt","target":"old","replacement":"new"})),
            ("srv_session_ctl", json!({"host":"srv1","session":"worker-alpha","action":"rename","name":"renamed"})),
            ("srv_session_ctl", json!({"host":"srv1","session":SID,"action":"resize","cols":140,"rows":45})),
            ("srv_session_ctl", json!({"host":"srv1","session":SID,"action":"share"})),
            ("srv_files", json!({"host":"srv1","action":"write","path":"/tmp/a.txt","content":"hi"})),
            ("srv_files", json!({"host":"srv1","action":"rename","path":"/tmp/a.txt","to_path":"/tmp/b.txt"})),
        ];

        for (tool, args) in cases {
            let res = mcp.call_tool(tool, args).await;
            assert!(
                res.get("isError").and_then(Value::as_bool) != Some(true),
                "tool {tool} failed against strict DisallowUnknownFields server: {res}"
            );
        }

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn bidirectional_child_feedback_channel_push_piggyback_and_safe_pty_wake() {
        let tmp = std::env::temp_dir().join(format!(
            "srv-core-feedback-e2e-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let worker_sock = tmp.join("worker.sock");
        let hub = PtyHub::new(tmp.clone());
        let wh = spawn_worker_unix(worker_sock.clone(), hub.clone())
            .await
            .unwrap();

        let cfg_path = tmp.join("config.yaml");
        std::fs::write(
            &cfg_path,
            format!(
                "servers:\n  - host: local-fb\n    url: unix://{}\n    token: dummy-tok\n",
                worker_sock.display()
            ),
        )
        .unwrap();

        // 1. Spawn a real parent shell session (interactive prompt)
        let parent_sess = hub
            .spawn_session(
                crate::pty_worker::LaunchSpec {
                    agent: "shell".into(),
                    name: "parent-lead".into(),
                    dir: tmp.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                String::new(),
            )
            .unwrap();
        let parent_id = parent_sess.id.clone();

        // Let the shell render its initial prompt (`$` / `#`)
        tokio::time::sleep(Duration::from_millis(350)).await;

        // 2. Test native `notifications/claude/channel` live push WHILE stdin is IDLE!
        let channel_mcp = McpServer::new(cfg_path.clone(), "local-fb".into())
            .with_parent_session(parent_id.clone())
            .with_channel_enabled(true);

        let (mut client_in, server_in) = tokio::io::duplex(16 * 1024);
        let (server_out, client_out) = tokio::io::duplex(16 * 1024);

        let srv_task = tokio::spawn(async move {
            let _ = channel_mcp
                .serve_streams(BufReader::new(server_in), server_out)
                .await;
        });
        let mut out_lines = BufReader::new(client_out).lines();

        // Send initialize & verify `claude/channel` capability
        client_in
            .write_all(
                br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","clientInfo":{"name":"claude-code"}}}"#,
            )
            .await
            .unwrap();
        client_in.write_all(b"\n").await.unwrap();
        client_in.flush().await.unwrap();

        let init_line = tokio::time::timeout(Duration::from_secs(3), out_lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let init_v: Value = serde_json::from_str(&init_line).unwrap();
        assert!(init_v["result"]["capabilities"]["experimental"]["claude/channel"].is_object());

        // Wait briefly so the channel poller registers with `PtyHub` (`channel: true`)
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(
            hub.feedback.is_channel_active(&parent_id),
            "Claude channel subscriber should mark parent active in FeedbackHub"
        );

        // Now emit a child `question` event while client stdin is COMPLETELY IDLE!
        let child_q_id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        hub.emit_child_event(crate::feedback::ChildEvent {
            child_id: child_q_id.into(),
            child_name: "agy-worker".into(),
            child_agent: "agy".into(),
            parent_id: parent_id.clone(),
            kind: "question".into(),
            source: "hook".into(),
            summary: "Use SQLite or Postgres?".into(),
            options: vec!["SQLite".into(), "Postgres".into()],
            feedback_hint: "Always pick SQLite for local dev".into(),
            ..Default::default()
        });

        let pushed_line = tokio::time::timeout(Duration::from_secs(4), out_lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let pushed_v: Value = serde_json::from_str(&pushed_line).unwrap();
        assert_eq!(pushed_v["method"], "notifications/claude/channel");
        assert_eq!(pushed_v["params"]["meta"]["event"], "question");
        assert_eq!(pushed_v["params"]["meta"]["child_id"], child_q_id);
        let content_txt = pushed_v["params"]["content"].as_str().unwrap();
        assert!(content_txt.contains("Use SQLite or Postgres?"));
        assert!(content_txt.contains("Routing policy: Always pick SQLite for local dev"));

        drop(client_in);
        let _ = tokio::time::timeout(Duration::from_secs(2), srv_task).await;

        // 3. Test non-channel MCP piggyback (`_child_events`) + `srv_inbox` + `srv_session_ctl(feedback)`
        let agy_mcp = McpServer::new(cfg_path.clone(), "local-fb".into())
            .with_parent_session(parent_id.clone())
            .with_channel_enabled(false);

        let spawned = agy_mcp
            .call_tool(
                "srv_new_session",
                json!({
                    "host": "local-fb",
                    "agent": "shell",
                    "name": "child-worker",
                    "dir": tmp.to_string_lossy(),
                    "feedback": "inbox",
                    "feedback_hint": "Answer build questions directly",
                }),
            )
            .await;
        let spawned_v: Value =
            serde_json::from_str(spawned["content"][0]["text"].as_str().unwrap()).unwrap();
        let child_id = spawned_v["session_id"].as_str().unwrap().to_string();

        // Update feedback policy via `srv_session_ctl(action="feedback")`
        let fb_ctl = agy_mcp
            .call_tool(
                "srv_session_ctl",
                json!({
                    "host": "local-fb",
                    "session": child_id,
                    "action": "feedback",
                    "feedback": "inbox",
                    "feedback_hint": "Updated routing hint",
                    "stall_sec": 90,
                }),
            )
            .await;
        assert!(fb_ctl.get("isError").and_then(Value::as_bool) != Some(true));
        assert!(fb_ctl["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Updated routing hint"));

        // Emit a manual event via `srv_inbox(action="emit")`
        let emitted = agy_mcp
            .call_tool(
                "srv_inbox",
                json!({
                    "host": "local-fb",
                    "action": "emit",
                    "session": child_id,
                    "parent_session": parent_id,
                    "kind": "question",
                    "summary": "Need API key?",
                }),
            )
            .await;
        assert!(emitted.get("isError").and_then(Value::as_bool) != Some(true));

        // Call normal `srv_sessions` over `handle_line_with_sink` -> MUST piggyback `_child_events`!
        let mut out_buf = Vec::new();
        let req_line = br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"srv_sessions","arguments":{"host":"local-fb","compact":true}}}"#;
        let ok = agy_mcp
            .handle_line_with_sink(req_line, &mut out_buf, None)
            .await;
        assert!(ok);
        let resp_v: Value = serde_json::from_slice(&out_buf).unwrap();
        let inner_txt = resp_v["result"]["content"][0]["text"].as_str().unwrap();
        let inner_v: Value = serde_json::from_str(inner_txt).unwrap();
        assert_eq!(inner_v["_child_events"].as_array().unwrap().len(), 1);
        assert_eq!(inner_v["_child_events"][0]["summary"], "Need API key?");
        assert!(inner_v["_child_events_digest"]
            .as_str()
            .unwrap()
            .contains("Updated routing hint"));

        // Confirm `srv_sessions` compact view also exposes `last_event_kind` on child!
        let child_row = inner_v["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"].as_str() == Some(child_id.as_str()))
            .expect("child row present");
        assert_eq!(child_row["parent_session"], parent_id);
        assert_eq!(child_row["last_event_kind"], "question");

        // 4. Real waitpid exit-code capture -> `error` event on non-zero child exit!
        let crash_child = hub
            .spawn_session(
                crate::pty_worker::LaunchSpec {
                    agent: "shell".into(),
                    name: "crash-worker".into(),
                    dir: tmp.to_string_lossy().into_owned(),
                    parent_session: parent_id.clone(),
                    feedback: "inbox".into(),
                    args: vec!["/bin/sh".into(), "-c".into(), "exit 42".into()],
                    ..Default::default()
                },
                String::new(),
            )
            .unwrap();
        let crash_id = crash_child.id.clone();

        let wait_res = agy_mcp
            .call_tool(
                "srv_inbox",
                json!({
                    "host": "local-fb",
                    "action": "wait",
                    "parent_session": parent_id,
                    "child_ids": [crash_id],
                    "after_seq": 0,
                    "timeout_sec": 5,
                }),
            )
            .await;
        let wait_txt = wait_res["content"][0]["text"].as_str().unwrap();
        assert!(
            wait_txt.contains("\"exit_code\":42") && wait_txt.contains("\"kind\":\"error\""),
            "expected waitpid exit_code 42 error event, got: {wait_txt}"
        );

        hub.close(&child_id);
        hub.close(&crash_id);
        hub.close(&parent_id);

        // 5. Real Safe PTY Wake-Up proof: idle parent receives `[SRV CHILD FEEDBACK]` in its PTY
        //    when no Claude channel subscriber is active!
        let wake_parent = hub
            .spawn_session(
                crate::pty_worker::LaunchSpec {
                    agent: "shell".into(),
                    name: "wake-parent".into(),
                    dir: tmp.to_string_lossy().into_owned(),
                    args: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf '$ '; IFS= read -r line; printf 'WOKE:%s\\n' \"$line\"; sleep 2"
                            .into(),
                    ],
                    ..Default::default()
                },
                String::new(),
            )
            .unwrap();
        let wp_id = wake_parent.id.clone();
        // Wait until shell prints `$ ` prompt
        tokio::time::sleep(Duration::from_millis(250)).await;
        let wake_child = hub
            .spawn_session(
                crate::pty_worker::LaunchSpec {
                    agent: "shell".into(),
                    name: "wake-child".into(),
                    dir: tmp.to_string_lossy().into_owned(),
                    parent_session: wp_id.clone(),
                    feedback: "auto".into(),
                    feedback_hint: "Auto-retry once".into(),
                    args: vec!["/bin/sh".into(), "-c".into(), "exit 7".into()],
                    ..Default::default()
                },
                String::new(),
            )
            .unwrap();
        let wc_id = wake_child.id.clone();

        // Wait up to 3.5s for 900ms debounce + safe PTY wake injection into wake_parent
        let mut woke_ok = false;
        for _ in 0..35 {
            let txt = wake_parent.output_text(40);
            if txt.contains("WOKE:[SRV CHILD FEEDBACK]") || txt.contains("[SRV CHILD FEEDBACK]") {
                woke_ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            woke_ok,
            "idle parent PTY should receive Safe PTY Wake-Up digest, got:\n{}",
            wake_parent.output_text(40)
        );

        hub.close(&wc_id);
        hub.close(&wp_id);
        wh.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
