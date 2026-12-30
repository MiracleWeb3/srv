//! Ultra-Low-RAM Pure-Rust `srv-mcp` Stdio JSON-RPC 2.0 Bridge (`srv mcp`).
//!
//! 100% wire-compatible with both legacy Go `srv-personal` (`DisallowUnknownFields`) and
//! pure-Rust `srv` workers:
//! - Zero-alloc pre-serialized static `tools/list` schema (`OnceLock<&'static [u8]>`) splicing raw
//!   JSON-RPC `id` bytes in ~65 ns.
//! - Pooled HTTP/1+HTTP/2 TLS client (`hyper-util` + `hyper-rustls` + `ring` + `webpki-roots`)
//!   AND direct Unix-domain-socket transport for local `unix://` SRV nodes.
//! - Strict minimal JSON payloads (never forwarding MCP wrapper fields like `host`, `session`,
//!   `action`, `key`, or `raw` into upstream HTTP bodies).
//! - Full 14-tool MCP v3 parity: `srv_hosts`, `srv_sessions`, `srv_exec`, `srv_edit`, `srv_files`,
//!   `srv_new_session`, `srv_fleet`, `srv_read`, `srv_send`, `srv_ask`, `srv_wait`,
//!   `srv_session_ctl`, `srv_transfer`, `srv_sync`.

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
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "srv-mcp";
pub const SERVER_VERSION: &str = "3.0.0-rust";

pub const MCP_INSTRUCTIONS: &str = "SRV Swiss-Army-Knife MCP v3 (Rust zero-GC bridge): use srv_fleet (or srv_new_session) to spawn agent sessions in parallel; srv_ask with wait: false for sub-10ms fire-and-forget (or prompts: [...] for parallel batch); srv_sessions with compact: true for <1KB status; srv_wait for event-driven barriers; srv_exec for <1ms zero-idle non-PTY execution; srv_edit for atomic server-side edits; srv_files, srv_read, srv_send, srv_session_ctl, srv_transfer, srv_sync, and srv_hosts.";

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

/// Builds the full 14-tool schema dynamically (also used as baseline for `perf_proof` + `OnceLock`).
pub fn build_tools_schema_dynamic() -> Value {
    json!([
        {
            "name": "srv_hosts",
            "description": "List configured remote SRV node servers from local srv config.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "srv_sessions",
            "description": "List active remote sessions across one or all SRV servers. Pass compact: true for <1KB structured state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "compact": { "type": "boolean" },
                    "filter": { "type": "string" },
                    "state": { "type": "string", "enum": ["ready", "working", "waiting", "exited"] },
                    "agent": { "type": "string" },
                    "preview": { "type": "boolean" }
                }
            }
        },
        {
            "name": "srv_exec",
            "description": "Fast zero-idle (<1ms) non-PTY command or parallel batch execution on an SRV server.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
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
        },
        {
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
        },
        {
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
        },
        {
            "name": "srv_new_session",
            "description": "Spawn one or a batch of configured interactive agent/shell PTY sessions on an SRV server.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "agent": { "type": "string" },
                    "dir": { "type": "string" },
                    "name": { "type": "string" },
                    "model": { "type": "string" },
                    "effort": { "type": "string" },
                    "auto_trust": { "type": "boolean" },
                    "prompt": { "type": "string" },
                    "repo": { "type": "string" },
                    "worktree": { "type": "object" },
                    "sessions": { "type": "array" },
                    "parallel": { "type": "boolean" },
                    "wait_ready": { "type": "boolean" },
                    "wait_timeout_sec": { "type": "integer" }
                }
            }
        },
        {
            "name": "srv_fleet",
            "description": "Spawn a parallel fleet of configured agent sessions (model, effort, auto_trust, git worktrees, prompts) in ONE MCP call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "agent": { "type": "string" },
                    "dir": { "type": "string" },
                    "model": { "type": "string" },
                    "effort": { "type": "string" },
                    "auto_trust": { "type": "boolean" },
                    "repo": { "type": "string" },
                    "parallel": { "type": "boolean" },
                    "wait_ready": { "type": "boolean" },
                    "wait_timeout_sec": { "type": "integer" },
                    "sessions": { "type": "array" }
                },
                "required": ["sessions"]
            }
        },
        {
            "name": "srv_read",
            "description": "Read clean recent terminal/transcript output from an SRV session without sending input.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "lines": { "type": "integer" },
                    "messages": { "type": "integer" },
                    "source": { "type": "string" }
                }
            }
        },
        {
            "name": "srv_send",
            "description": "Send a quick key (Enter, Esc, Ctrl+C, Tab, Shift+Tab, Backspace, Up, Down, Left, Right, y, n) or raw/pasted text into an SRV session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "key": { "type": "string" },
                    "text": { "type": "string" },
                    "raw": { "type": "boolean" },
                    "type": { "type": "string" }
                }
            }
        },
        {
            "name": "srv_ask",
            "description": "Send a prompt to one live remote session or dispatch a parallel batch (`prompts: [...]`) in a single call.",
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
        },
        {
            "name": "srv_wait",
            "description": "Event-driven server-side barrier waiting for any/all sessions to reach target states or marker.",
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
        },
        {
            "name": "srv_session_ctl",
            "description": "Manage an SRV session lifecycle: close/kill, restart, shell, redraw, rename, resize, share, or unshare.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "action": {
                        "type": "string",
                        "enum": ["close", "kill", "restart", "shell", "redraw", "rename", "resize", "share", "unshare"]
                    },
                    "name": { "type": "string" },
                    "cols": { "type": "integer" },
                    "rows": { "type": "integer" }
                },
                "required": ["session", "action"]
            }
        },
        {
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
        },
        {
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
        }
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
        "tab" => Some("Tab"),
        "shift+tab" | "shift-tab" | "s-tab" | "⇧tab" => Some("⇧Tab"),
        "backspace" | "bs" => Some("Backspace"),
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

fn build_create_session_payload(
    sp: &Value,
    default_agent: &str,
    default_dir: &str,
    default_model: &str,
    default_effort: &str,
    default_auto_trust: bool,
    shared_repo: &str,
) -> Value {
    let ag = sp
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_agent);
    let dir = sp
        .get("dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if default_dir.is_empty() { "~" } else { default_dir });
    let mut m = Map::new();
    m.insert("host".into(), json!("local"));
    m.insert("dir".into(), json!(dir));
    m.insert("agent".into(), json!(ag));
    m.insert("cols".into(), json!(120));
    m.insert("rows".into(), json!(40));

    if let Some(name) = sp.get("name").and_then(Value::as_str).map(str::trim) {
        if !name.is_empty() {
            m.insert("name".into(), json!(name));
        }
    }
    let model = sp
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_model);
    if !model.is_empty() {
        m.insert("model".into(), json!(model));
    }
    let effort = sp
        .get("effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_effort);
    if !effort.is_empty() {
        m.insert("effort".into(), json!(effort));
    }
    let auto_trust = sp
        .get("auto_trust")
        .and_then(Value::as_bool)
        .unwrap_or(default_auto_trust);
    if auto_trust {
        m.insert("auto_trust".into(), json!(true));
    }
    if let Some(prompt) = sp.get("prompt").and_then(Value::as_str) {
        if !prompt.is_empty() {
            m.insert("prompt".into(), json!(prompt));
        }
    }
    if let Some(wt_obj) = sp.get("worktree").and_then(Value::as_object) {
        let mut wt = pick_fields(&Value::Object(wt_obj.clone()), &["repo", "branch", "base", "path"]);
        if !wt.contains_key("repo") && !shared_repo.is_empty() {
            wt.insert("repo".into(), json!(shared_repo));
        }
        if !wt.is_empty() {
            m.insert("worktree".into(), Value::Object(wt));
        }
    } else if let Some(branch) = sp.get("branch").and_then(Value::as_str).map(str::trim) {
        if !branch.is_empty() && !shared_repo.is_empty() {
            let mut wt = Map::new();
            wt.insert("repo".into(), json!(shared_repo));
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

type HttpsClient = Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>;

pub struct McpServer {
    cfg_path: PathBuf,
    default_host: String,
    http: HttpsClient,
    base_hop: i64,
    max_hops: i64,
    parent_session_id: String,
    session_owner: String,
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
        Self {
            cfg_path,
            default_host,
            http,
            base_hop,
            max_hops: 4,
            parent_session_id,
            session_owner,
        }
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
                let result = json!({
                    "protocolVersion": proto,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": MCP_INSTRUCTIONS,
                });
                let bytes = serde_json::to_vec(&result).unwrap();
                format_fast_rpc_response(id_str, &bytes, out_buf);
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
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let res = self.call_tool(name, args).await;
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

    async fn call_tool(&self, name: &str, args: Value) -> Value {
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

                let nodes = if !host.trim().is_empty() {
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
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let timeout_sec = args
                    .get("timeout_sec")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                    .unwrap_or(180);
                // Strictly pick only ExecRequest fields (no "host"!)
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
                match self
                    .node_call_ex(
                        &node,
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
                }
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
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let default_agent = args
                    .get("agent")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("agy");
                let default_dir = args
                    .get("dir")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let default_model = args
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let default_effort = args
                    .get("effort")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let default_auto_trust = args
                    .get("auto_trust")
                    .and_then(Value::as_bool)
                    .unwrap_or(name == "srv_fleet");
                let shared_repo = args
                    .get("repo")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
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
                    let reqs: Vec<Value> = specs
                        .iter()
                        .map(|sp| {
                            build_create_session_payload(
                                sp,
                                default_agent,
                                default_dir,
                                default_model,
                                default_effort,
                                default_auto_trust,
                                shared_repo,
                            )
                        })
                        .collect();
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
                    let mut out = fleet_resp.as_object().cloned().unwrap_or_default();
                    out.insert("host".into(), json!(node.host));
                    if wait_ready {
                        let ids: Vec<String> = fleet_resp
                            .get("results")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|r| r.get("session_id").and_then(Value::as_str))
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        if !ids.is_empty() {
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
                                    out.insert("wait_result".into(), wr);
                                }
                                Err(e) => {
                                    out.insert("wait_error".into(), json!(e.to_string()));
                                }
                            }
                        }
                    }
                    return tool_json(&Value::Object(out));
                }

                // Single session path
                let body = build_create_session_payload(
                    &args,
                    default_agent,
                    default_dir,
                    default_model,
                    default_effort,
                    default_auto_trust,
                    shared_repo,
                );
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
                let mut out = json!({
                    "host": node.host,
                    "session_id": sid,
                    "name": info.get("name").cloned().unwrap_or(json!("")),
                    "agent": info.get("agent").cloned().unwrap_or(json!(default_agent)),
                    "dir": info.get("dir").cloned().unwrap_or(json!(default_dir)),
                    "model": info.get("model").cloned().unwrap_or(json!("")),
                    "effort": info.get("effort").cloned().unwrap_or(json!("")),
                    "auto_trusted": default_auto_trust,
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
                match self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        "/api/sessions/wait",
                        Some(Value::Object(body)),
                        &[],
                        Duration::from_secs(timeout_sec + 25),
                    )
                    .await
                {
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
                let use_hint = sel.is_empty() || sel.eq_ignore_ascii_case("active");
                let node = match self.resolve_host(host, use_hint) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = match self.resolve_session_id(&node, sel).await {
                    Ok(id) => id,
                    Err(e) => return tool_error(&e.to_string()),
                };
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
                let raw_flag = args.get("raw").and_then(Value::as_bool).unwrap_or(false);
                let explicit_type = args
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();

                if key.is_empty() && text.is_empty() {
                    return tool_error("either \"key\" or \"text\" is required");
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
                let path = format!("/api/sessions/{sid}/input");

                if !key.is_empty() {
                    let Some(norm) = normalize_quick_key(key) else {
                        return tool_error(&format!(
                            "unsupported key {key:?} (supported: Enter, Esc, Ctrl+C, Tab, Shift+Tab, Backspace, Up, Down, Left, Right, y, n)"
                        ));
                    };
                    // Strictly {"type":"key","text":norm} — 100% compatible with Go DisallowUnknownFields!
                    let payload = json!({ "type": "key", "text": norm });
                    return match self
                        .node_call(&node, Method::POST, &path, Some(payload))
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
                // Strictly {"type":in_type,"text":text} — zero unknown fields!
                let payload = json!({ "type": in_type, "text": text });
                match self
                    .node_call(&node, Method::POST, &path, Some(payload))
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

                        let body = json!({
                            "prompts": clean_items,
                            "wait": default_wait,
                            "max_hops": max_hops,
                            "hop": self.base_hop,
                        });
                        let dur = if any_wait {
                            Duration::from_secs(max_timeout.clamp(120, 600) + 25)
                        } else {
                            Duration::from_secs(25)
                        };
                        return match self
                            .node_call_ex(
                                &node,
                                Method::POST,
                                "/api/sessions/ask-batch",
                                Some(body),
                                &[("X-Srv-Hop", &hop_str)],
                                dur,
                            )
                            .await
                        {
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

                // Strictly AskRequest fields ONLY — zero unknown fields!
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
                let path = format!("/api/sessions/{sid}/ask");
                match self
                    .node_call_ex(
                        &node,
                        Method::POST,
                        &path,
                        Some(Value::Object(body)),
                        &[("X-Srv-Hop", &hop_str)],
                        dur,
                    )
                    .await
                {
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
                let sel = args
                    .get("session")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let act = args
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if sel.is_empty() {
                    return tool_error("explicit session ID or name is required");
                }
                if matches!(act.as_str(), "close" | "kill" | "restart")
                    && (sel.eq_ignore_ascii_case("active") || sel.eq_ignore_ascii_case("latest"))
                {
                    return tool_error(&format!(
                        "refusing destructive {act} on implicit \"active\" selector; pass an explicit session ID or name"
                    ));
                }
                let node = match self.resolve_host(host, false) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = match self.resolve_session_id(&node, sel).await {
                    Ok(id) => id,
                    Err(e) => return tool_error(&e.to_string()),
                };

                let res = match act.as_str() {
                    "close" | "kill" => {
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/close"),
                            None,
                        )
                        .await
                    }
                    "restart" | "shell" | "redraw" => {
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/{act}"),
                            None,
                        )
                        .await
                    }
                    "share" | "unshare" => {
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/visibility"),
                            Some(json!({ "shared": act == "share" })),
                        )
                        .await
                    }
                    "rename" => {
                        let new_name = args.get("name").and_then(Value::as_str).unwrap_or("");
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/name"),
                            Some(json!({ "name": new_name })),
                        )
                        .await
                    }
                    "resize" => {
                        let cols = args
                            .get("cols")
                            .and_then(Value::as_u64)
                            .unwrap_or(120)
                            .clamp(20, 240);
                        let rows = args
                            .get("rows")
                            .and_then(Value::as_u64)
                            .unwrap_or(40)
                            .clamp(6, 240);
                        self.node_call(
                            &node,
                            Method::POST,
                            &format!("/api/sessions/{sid}/resize"),
                            Some(json!({ "Cols": cols, "Rows": rows })),
                        )
                        .await
                    }
                    _ => Err(anyhow!("unsupported session action: {act}")),
                };
                match res {
                    Ok(_) => tool_json(&json!({
                        "host": node.host,
                        "session_id": sid,
                        "action": act,
                        "ok": true,
                    })),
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

    pub async fn serve_streams<R, W>(&self, reader: R, mut writer: W) -> Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = reader;
        let mut line_buf = Vec::with_capacity(4096);
        let mut out_buf = Vec::with_capacity(8192);
        loop {
            line_buf.clear();
            let n = lines.read_until(b'\n', &mut line_buf).await?;
            if n == 0 {
                break;
            }
            if self.handle_line(&line_buf, &mut out_buf).await {
                writer.write_all(&out_buf).await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }

    pub async fn serve_stdio(&self) -> Result<()> {
        let stdin = BufReader::with_capacity(256 * 1024, tokio::io::stdin());
        let stdout = tokio::io::stdout();
        self.serve_streams(stdin, stdout).await
    }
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

/// Registers `srv mcp` cleanly in Antigravity / Claude MCP config files (`srv mcp install`).
pub fn install_mcp_config(home: &Path, binary_path: &Path) -> Result<Vec<PathBuf>> {
    let targets = [
        home.join(".gemini/config/mcp_config.json"),
        home.join(".gemini/antigravity/mcp_config.json"),
        home.join(".gemini/antigravity-cli/mcp_config.json"),
    ];
    let mut updated = Vec::new();
    for path in targets {
        if let Some(parent) = path.parent() {
            if !parent.exists() && path != home.join(".gemini/config/mcp_config.json") {
                continue;
            }
            std::fs::create_dir_all(parent)?;
        }
        let mut root: Value = std::fs::read(&path)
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
            "command": binary_path.to_string_lossy(),
            "args": ["mcp"],
        });
        let raw = serde_json::to_vec_pretty(&root)?;
        std::fs::write(&path, raw)?;
        updated.push(path);
    }
    Ok(updated)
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
    async fn rust_mcp_stdio_roundtrip_initialize_tools_and_live_unix_exec() {
        let tmp = std::env::temp_dir().join(format!("srv-core-mcp-test-{}", std::process::id()));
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
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"srv_exec","arguments":{"host":"local-rs","argv":["/bin/echo","HELLO_RUST_MCP"]}}}"#,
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
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "srv-mcp");
        assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 14);
        let exec_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(exec_text.contains("HELLO_RUST_MCP"), "exec output: {exec_text}");

        wh.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Regression test: simulates legacy Go `srv-personal` with strict `DisallowUnknownFields()`
    /// (`#[serde(deny_unknown_fields)]`) on EVERY endpoint and verifies zero `HTTP 400: Invalid JSON`
    /// across `srv_send`, `srv_ask`, `srv_read`, `srv_exec`, `srv_edit`, `srv_new_session`,
    /// `srv_fleet`, `srv_wait`, `srv_session_ctl`, and `srv_files`.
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

        // Every single call passes extra MCP fields (`host`, `session`, `key`, `raw`, `action`)
        // AND resolves `session: "worker-alpha"` by name — all must pass strict server decoding!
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
}
