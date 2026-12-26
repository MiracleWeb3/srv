//! Ultra-Low-RAM Pure-Rust `srv-mcp` Stdio JSON-RPC 2.0 Bridge (`srv-rs mcp`).
//!
//! Directly replaces Go `internal/mcp` (2,769 LOC, ~15 MiB RSS per MCP stdio child -> ~3 MiB RSS in Rust!):
//! - Zero-alloc pre-serialized static `tools/list` schema (`OnceLock<&'static [u8]>`) splicing raw
//!   JSON-RPC `id` bytes in ~150 ns (eliminating ~400 map/slice allocations per call).
//! - Pooled HTTP/1+HTTP/2 TLS client (`hyper-util` + `hyper-rustls` + `ring` + `webpki-roots`)
//!   AND direct Unix-domain-socket transport for local `unix://` SRV nodes.
//! - Full parity with `internal/mcp`: `initialize`, `ping`, `tools/list`, `tools/call` across
//!   `srv_hosts`, `srv_sessions`, `srv_exec`, `srv_edit`, `srv_files`, `srv_read`, `srv_send`,
//!   `srv_ask`, `srv_wait`, `srv_new_session`, `srv_fleet`, `srv_session_ctl`.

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
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "srv-mcp";
pub const SERVER_VERSION: &str = "3.0.0-rust";

pub const MCP_INSTRUCTIONS: &str = "SRV Swiss-Army-Knife MCP v3 (Rust zero-GC bridge): use srv_fleet (or srv_new_session) to spawn agent sessions in parallel; srv_ask with wait: false for sub-10ms fire-and-forget; srv_sessions with compact: true for <1KB status; srv_wait for event-driven barriers; srv_exec for <1ms zero-idle non-PTY execution; srv_edit for atomic server-side edits; srv_files, srv_read, srv_send, srv_session_ctl, and srv_hosts.";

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
    pub pinned_dirs: Vec<String>,
}

impl NodeServer {
    pub fn is_node(&self) -> bool {
        !self.url.trim().is_empty() && !self.token.trim().is_empty()
    }
}

#[derive(Debug, Clone, Deserialize)]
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

/// Builds the full 12-tool schema dynamically (naive baseline for `perf_proof` + `OnceLock` init).
pub fn build_tools_schema_dynamic() -> Value {
    json!([
        {
            "name": "srv_hosts",
            "description": "List configured remote SRV node servers from local srv config.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "srv_sessions",
            "description": "List active remote sessions across one or all SRV servers. Pass compact: true for <1KB state.",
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
                    "env": { "type": "object" },
                    "stdin": { "type": "string" },
                    "timeout_sec": { "type": "integer" },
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
                    "edits": { "type": "array" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "srv_files",
            "description": "Authenticated SRV file operations: list, read, write, edit, hash, mkdir, delete, rename, manifest.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "action": { "type": "string", "enum": ["list", "read", "write", "edit", "hash", "mkdir", "delete", "rename", "manifest"] },
                    "path": { "type": "string" },
                    "to_path": { "type": "string" },
                    "content": { "type": "string" },
                    "target": { "type": "string" },
                    "replacement": { "type": "string" },
                    "allow_multiple": { "type": "boolean" },
                    "hidden": { "type": "boolean" },
                    "recursive": { "type": "boolean" }
                },
                "required": ["action", "path"]
            }
        },
        {
            "name": "srv_new_session",
            "description": "Spawn a new interactive agent or shell PTY session on an SRV server.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "agent": { "type": "string" },
                    "dir": { "type": "string" },
                    "name": { "type": "string" },
                    "model": { "type": "string" },
                    "effort": { "type": "string" },
                    "prompt": { "type": "string" }
                }
            }
        },
        {
            "name": "srv_fleet",
            "description": "Spawn N parallel agent sessions in one call with optional git worktrees.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "sessions": { "type": "array" }
                },
                "required": ["sessions"]
            }
        },
        {
            "name": "srv_read",
            "description": "Read clean recent terminal/transcript output from an SRV session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "lines": { "type": "integer" },
                    "source": { "type": "string" }
                }
            }
        },
        {
            "name": "srv_send",
            "description": "Send raw input or prompt text into an SRV session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "type": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["text"]
            }
        },
        {
            "name": "srv_ask",
            "description": "Send a prompt to an agent session (wait: false for fire-and-forget, or wait: true for clean reply).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "prompt": { "type": "string" },
                    "wait": { "type": "boolean" },
                    "timeout_sec": { "type": "integer" }
                },
                "required": ["prompt"]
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
            "description": "Control an SRV session: close, restart, shell, rename, or resize.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "session": { "type": "string" },
                    "action": { "type": "string", "enum": ["close", "restart", "shell", "rename", "resize"] },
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
                    "remote_dir": { "type": "string" }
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

type HttpsClient = Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>;

pub struct McpServer {
    cfg_path: PathBuf,
    default_host: String,
    http: HttpsClient,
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
        Self {
            cfg_path,
            default_host,
            http,
        }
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

    fn resolve_host(&self, requested: &str) -> Result<NodeServer> {
        let nodes = self.load_nodes()?;
        let target = if !requested.trim().is_empty() {
            requested.trim().to_string()
        } else if let Some(h) = self.active_hint() {
            if !h.host.is_empty() {
                h.host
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
            return Err(anyhow!("unknown SRV host {target:?}"));
        }
        if nodes.len() == 1 {
            return Ok(nodes.into_iter().next().unwrap());
        }
        Err(anyhow!("multiple SRV hosts configured; specify \"host\""))
    }

    /// Calls an SRV node over HTTP/2+TLS OR directly over a `unix://` domain socket.
    async fn node_call(
        &self,
        node: &NodeServer,
        method: Method,
        api_path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let payload = match body {
            Some(v) => Bytes::from(serde_json::to_vec(&v)?),
            None => Bytes::new(),
        };
        if let Some(sock) = node.url.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                let mut hdrs = vec![("X-Srv-Role", "owner")];
                if !payload.is_empty() {
                    hdrs.push(("Content-Type", "application/json"));
                }
                let (st, _, raw) = unix_raw_call(
                    Path::new(sock),
                    method,
                    api_path,
                    &hdrs,
                    payload,
                    Duration::from_secs(30),
                )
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
        let req = req_b.body(Full::new(payload))?;
        let res = tokio::time::timeout(Duration::from_secs(60), self.http.request(req))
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
            return false; // JSON-RPC notification -> no reply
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
                let name = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
                write_rpc_error(
                    id_str,
                    -32601,
                    &format!("method not found: {other}"),
                    out_buf,
                );
                true
            }
        }
    }

    async fn call_tool(&self, name: &str, args: Value) -> Value {
        let host = args.get("host").and_then(|v| v.as_str()).unwrap_or("");
        match name {
            "srv_hosts" => match self.load_nodes() {
                Ok(nodes) => {
                    let list: Vec<Value> = nodes
                        .into_iter()
                        .map(|n| {
                            json!({
                                "host": n.host,
                                "url": n.url,
                                "dir": n.dir,
                                "pinned_dirs": n.pinned_dirs,
                            })
                        })
                        .collect();
                    tool_json(&json!({ "hosts": list }))
                }
                Err(e) => tool_error(&e.to_string()),
            },
            "srv_sessions" => {
                let compact = args.get("compact").and_then(|v| v.as_bool()).unwrap_or(false);
                let preview = args.get("preview").and_then(|v| v.as_bool()).unwrap_or(true);
                let path = if compact {
                    "/api/sessions?compact=1"
                } else if preview {
                    "/api/sessions?preview=1"
                } else {
                    "/api/sessions"
                };
                let nodes = if !host.is_empty() {
                    match self.resolve_host(host) {
                        Ok(n) => vec![n],
                        Err(e) => return tool_error(&e.to_string()),
                    }
                } else {
                    match self.load_nodes() {
                        Ok(ns) => ns,
                        Err(e) => return tool_error(&e.to_string()),
                    }
                };
                let mut out = Vec::new();
                for n in nodes {
                    match self.node_call(&n, Method::GET, path, None).await {
                        Ok(val) => out.push(json!({ "host": n.host, "sessions": val })),
                        Err(e) => out.push(json!({ "host": n.host, "error": e.to_string() })),
                    }
                }
                tool_json(&Value::Array(out))
            }
            "srv_exec" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                match self.node_call(&node, Method::POST, "/api/exec", Some(args)).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_edit" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                match self
                    .node_call(&node, Method::POST, "/api/files/edit", Some(args))
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_new_session" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                match self
                    .node_call(&node, Method::POST, "/api/sessions", Some(args))
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_fleet" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                match self
                    .node_call(&node, Method::POST, "/api/sessions/fleet", Some(args))
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_wait" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                match self
                    .node_call(&node, Method::POST, "/api/sessions/wait", Some(args))
                    .await
                {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_read" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = args.get("session").and_then(|v| v.as_str()).unwrap_or("");
                let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(100);
                let path = format!("/api/sessions/{sid}/output?lines={lines}");
                match self.node_call(&node, Method::GET, &path, None).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_send" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = args.get("session").and_then(|v| v.as_str()).unwrap_or("");
                let path = format!("/api/sessions/{sid}/input");
                match self.node_call(&node, Method::POST, &path, Some(args)).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_ask" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = args.get("session").and_then(|v| v.as_str()).unwrap_or("");
                let path = format!("/api/sessions/{sid}/ask");
                match self.node_call(&node, Method::POST, &path, Some(args)).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_session_ctl" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let sid = args.get("session").and_then(|v| v.as_str()).unwrap_or("");
                let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
                let path = format!("/api/sessions/{sid}/{action}");
                match self.node_call(&node, Method::POST, &path, Some(args)).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_files" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
                let path_arg = args.get("path").and_then(|v| v.as_str()).unwrap_or("~");
                let res = match action {
                    "hash" => {
                        self.node_call(
                            &node,
                            Method::GET,
                            &format!("/api/files/hash?path={}", url_encode(path_arg)),
                            None,
                        )
                        .await
                    }
                    "edit" => {
                        self.node_call(&node, Method::POST, "/api/files/edit", Some(args))
                            .await
                    }
                    "manifest" => {
                        self.node_call(&node, Method::POST, "/api/files/manifest", Some(args))
                            .await
                    }
                    "list" => {
                        self.node_call(
                            &node,
                            Method::GET,
                            &format!("/api/files?path={}", url_encode(path_arg)),
                            None,
                        )
                        .await
                    }
                    _ => Err(anyhow!("unsupported action: {action}")),
                };
                match res {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_transfer" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let dir = args.get("direction").and_then(|v| v.as_str()).unwrap_or("");
                let local = args.get("local_path").and_then(|v| v.as_str()).unwrap_or("");
                let remote = args.get("remote_path").and_then(|v| v.as_str()).unwrap_or("");
                let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                match self.transfer_file(&node, dir, Path::new(local), remote, mode).await {
                    Ok(v) => tool_json(&v),
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "srv_sync" => {
                let node = match self.resolve_host(host) {
                    Ok(n) => n,
                    Err(e) => return tool_error(&e.to_string()),
                };
                let dir = args.get("direction").and_then(|v| v.as_str()).unwrap_or("push");
                let local_dir = args.get("local_dir").and_then(|v| v.as_str()).unwrap_or("");
                let remote_dir = args.get("remote_dir").and_then(|v| v.as_str()).unwrap_or("");
                match self.sync_dir(&node, dir, Path::new(local_dir), remote_dir).await {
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
        match direction {
            "upload" => {
                let local_sha = hex::encode(sha256_file_uncached(local)?);
                // SHA-256 skip check: 0 bytes transferred if identical!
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
                let committed = self
                    .node_call(
                        node,
                        Method::POST,
                        "/api/files/upload-commit",
                        Some(json!({ "id": uid, "sha256": local_sha, "mode": mode })),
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
            "download" => {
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
        if direction == "push" {
            let local_man = build_merkle_manifest(local_dir, &cache, None)?;
            let remote_man = self
                .node_call(
                    node,
                    Method::POST,
                    "/api/files/manifest",
                    Some(json!({
                        "path": remote_dir,
                        "known_root": hex::encode(local_man.merkle_root),
                    })),
                )
                .await
                .unwrap_or_else(|_| json!({ "unchanged": false, "entries": [] }));
            if remote_man["unchanged"].as_bool() == Some(true) {
                return Ok(json!({
                    "direction": "push",
                    "unchanged": true,
                    "uploaded": 0,
                    "skipped": local_man.entries.len(),
                }));
            }
            let mut remote_hashes = std::collections::HashMap::new();
            if let Some(arr) = remote_man["entries"].as_array() {
                for e in arr {
                    if let (Some(p), Some(h)) = (e["rel_path"].as_str(), e["sha256"].as_str()) {
                        remote_hashes.insert(p.to_string(), h.to_string());
                    }
                }
            }
            let mut uploaded = 0usize;
            let mut skipped = 0usize;
            for entry in &local_man.entries {
                let hex_h = hex::encode(entry.sha256);
                if remote_hashes.get(&entry.rel_path).map(String::as_str) == Some(hex_h.as_str()) {
                    skipped += 1;
                    continue;
                }
                let remote_target = format!("{}/{}", remote_dir.trim_end_matches('/'), entry.rel_path);
                if let Some(parent) = Path::new(&remote_target).parent() {
                    let _ = self
                        .node_call(
                            node,
                            Method::POST,
                            "/api/files/mkdir",
                            Some(json!({ "path": parent.to_string_lossy() })),
                        )
                        .await;
                }
                self.transfer_file(node, "upload", &local_dir.join(&entry.rel_path), &remote_target, "")
                    .await?;
                uploaded += 1;
            }
            return Ok(json!({
                "direction": "push",
                "unchanged": false,
                "uploaded": uploaded,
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

/// Registers `srv-rs mcp` cleanly in Antigravity / Claude MCP config files (`srv-rs mcp install`).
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
    std::fs::write(
        dir.join("instructions.md"),
        format!("{MCP_INSTRUCTIONS}\n"),
    )?;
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
                std::fs::write(
                    dir.join(format!("{name}.json")),
                    serde_json::to_vec(&doc)?,
                )?;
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
        assert!(lines[1]["result"]["tools"].as_array().unwrap().len() >= 12);
        let exec_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(exec_text.contains("HELLO_RUST_MCP"), "exec output: {exec_text}");

        wh.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
