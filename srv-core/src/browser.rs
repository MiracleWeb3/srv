//! Ultra-Low-RAM Pure-Rust `srv-browser` Headless Chrome CDP Daemon (`srv-rs browser`).
//!
//! Directly replaces Go `srv-browser` (`11.9 MiB` RSS idle -> `~2-3 MiB` RSS in Rust!):
//! - Discovers running Chrome via `~/.config/srv-chrome/DevToolsActivePort` or
//!   `~/.config/google-chrome/DevToolsActivePort` and probes live CDP `GET /json/version`.
//! - Syncs `DevToolsActivePort` safely (checking `/proc/<pid>` against `SingletonLock`)
//!   so `agy /browser` (`chrome-devtools-mcp --autoConnect`) attaches automatically.
//! - Launches headless Chrome on demand (`--headless=new --remote-debugging-port=0`),
//!   serves `/api/browser/status`, `/api/browser/start`, `/api/browser/navigate`,
//!   AND live `/api/browser/stream` interactive CDP JPEG screencast + mouse/keyboard/tab control
//!   using our zero-dependency RFC 6455 WebSocket engine (`ws_frame.rs`).

use crate::ws_frame::{
    build_ws_upgrade_response, read_ws_frame, unmask_in_place, write_ws_frame, write_ws_text,
    WsMessage,
};
use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixListener};
use tokio::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub active: bool,
    #[serde(skip)]
    pub ws_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BrowserStatus {
    pub running: bool,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub port: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub active_tab_id: String,
    pub tabs: Vec<BrowserTab>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

/// Parses Chrome's `DevToolsActivePort` file (`<port>\n</devtools/browser/...>\n`).
pub fn parse_devtools_active_port(raw: &[u8]) -> Option<(u16, String)> {
    let text = String::from_utf8_lossy(raw);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let port: u16 = lines.next()?.parse().ok()?;
    let ws_path = lines.next()?;
    if port == 0 || !ws_path.starts_with('/') {
        return None;
    }
    Some((port, ws_path.to_string()))
}

pub fn normalize_browser_url(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return "about:blank".into();
    }
    if s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("about:")
        || s.starts_with("chrome://")
        || s.starts_with("file://")
        || s.starts_with("data:")
    {
        s.to_string()
    } else {
        format!("https://{s}")
    }
}

pub fn clamp_viewport(w: u32, h: u32) -> (u32, u32) {
    let nw = if w == 0 { 1280 } else { w.clamp(320, 2560) };
    let nh = if h == 0 { 800 } else { h.clamp(240, 1600) };
    (nw, nh)
}

pub fn find_chrome_binary() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("SRV_CHROME_BIN") {
        let p = PathBuf::from(env.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    for path in [
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ] {
        let p = Path::new(path);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

/// Mirrors `DevToolsActivePort` into `~/.config/google-chrome` if no unrelated Chrome PID holds `SingletonLock`.
pub fn sync_chrome_auto_connect(home: &Path, port: u16, ws_path: &str) {
    if port == 0 || ws_path.is_empty() {
        return;
    }
    let chrome_dir = home.join(".config/google-chrome");
    if std::fs::create_dir_all(&chrome_dir).is_err() {
        return;
    }
    let lock_path = chrome_dir.join("SingletonLock");
    if let Ok(target) = std::fs::read_link(&lock_path) {
        let target_s = target.to_string_lossy();
        if let Some((_, pid_str)) = target_s.rsplit_once('-') {
            if let Ok(pid) = pid_str.trim().parse::<u32>() {
                if pid > 0 && Path::new(&format!("/proc/{pid}")).exists() {
                    if let Ok(existing) = std::fs::read(chrome_dir.join("DevToolsActivePort")) {
                        if let Some((ep, _)) = parse_devtools_active_port(&existing) {
                            if ep != port {
                                return;
                            }
                        }
                    }
                } else {
                    let _ = std::fs::remove_file(&lock_path);
                }
            }
        }
    }
    let payload = format!("{port}\n{ws_path}\n");
    let tmp = chrome_dir.join(".DevToolsActivePort.srv.tmp");
    if std::fs::write(&tmp, payload.as_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, chrome_dir.join("DevToolsActivePort"));
    }
}

async fn cdp_http_req(port: u16, method: Method, path: &str) -> Result<(StatusCode, Bytes)> {
    tokio::time::timeout(Duration::from_secs(2), async move {
        let stream = TcpStream::connect(("127.0.0.1", port)).await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, format!("127.0.0.1:{port}"))
            .body(Full::new(Bytes::new()))?;
        let res = sender.send_request(req).await?;
        let st = res.status();
        let body = res.into_body().collect().await?.to_bytes();
        Ok((st, body))
    })
    .await
    .map_err(|_| anyhow!("cdp timeout"))?
}

/// Zero-dependency RFC 6455 WebSocket client handshake to localhost Chrome DevTools (`ws://127.0.0.1:port/devtools/page/...`).
async fn connect_cdp_ws(ws_url: &str) -> Result<TcpStream> {
    let rest = ws_url
        .strip_prefix("ws://")
        .ok_or_else(|| anyhow!("expected ws:// CDP URL"))?;
    let (host_port, path) = rest
        .split_once('/')
        .map(|(h, p)| (h, format!("/{p}")))
        .unwrap_or((rest, "/".into()));
    let mut stream = TcpStream::connect(host_port).await?;
    let _ = stream.set_nodelay(true);
    let mut key_raw = [0u8; 16];
    let _ = getrandom::getrandom(&mut key_raw);
    let key = STANDARD.encode(key_raw);
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await?;

    // Read until `\r\n\r\n`
    let mut hdr = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while hdr.len() < 4096 {
        let n = stream.read(&mut byte).await?;
        if n == 0 {
            return Err(anyhow!("CDP WS closed during handshake"));
        }
        hdr.push(byte[0]);
        if hdr.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    if !hdr.starts_with(b"HTTP/1.1 101") {
        return Err(anyhow!("CDP WS handshake rejected"));
    }
    Ok(stream)
}

/// Writes a client-masked RFC 6455 text frame to Chrome DevTools.
async fn write_cdp_ws_text<W: AsyncWrite + Unpin>(writer: &mut W, text: &[u8]) -> std::io::Result<()> {
    let mut mask = [0u8; 4];
    let _ = getrandom::getrandom(&mut mask);
    let mut hdr = [0u8; 14];
    hdr[0] = 0x81; // FIN + text
    let hdr_len = if text.len() <= 125 {
        hdr[1] = 0x80 | (text.len() as u8);
        hdr[2..6].copy_from_slice(&mask);
        6
    } else if text.len() <= 65535 {
        hdr[1] = 0x80 | 126;
        hdr[2..4].copy_from_slice(&(text.len() as u16).to_be_bytes());
        hdr[4..8].copy_from_slice(&mask);
        8
    } else {
        hdr[1] = 0x80 | 127;
        hdr[2..10].copy_from_slice(&(text.len() as u64).to_be_bytes());
        hdr[10..14].copy_from_slice(&mask);
        14
    };
    let mut masked = text.to_vec();
    unmask_in_place(&mut masked, mask);
    writer.write_all(&hdr[..hdr_len]).await?;
    writer.write_all(&masked).await?;
    writer.flush().await
}

struct BrowserInner {
    port: u16,
    ws_path: String,
    _child: Option<tokio::process::Child>,
}

pub struct BrowserManager {
    home: PathBuf,
    inner: Mutex<BrowserInner>,
}

impl BrowserManager {
    pub fn new(home: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            inner: Mutex::new(BrowserInner {
                port: 0,
                ws_path: String::new(),
                _child: None,
            }),
        })
    }

    async fn probe_cdp(port: u16) -> bool {
        if port == 0 {
            return false;
        }
        matches!(cdp_http_req(port, Method::GET, "/json/version").await, Ok((st, _)) if st == StatusCode::OK)
    }

    async fn discover_locked(&self, st: &mut BrowserInner) -> Option<(u16, String)> {
        if st.port > 0 && Self::probe_cdp(st.port).await {
            return Some((st.port, st.ws_path.clone()));
        }
        for rel in [
            ".config/srv-chrome/DevToolsActivePort",
            ".config/google-chrome/DevToolsActivePort",
        ] {
            let p = self.home.join(rel);
            if let Ok(raw) = std::fs::read(&p) {
                if let Some((port, ws_path)) = parse_devtools_active_port(&raw) {
                    if Self::probe_cdp(port).await {
                        st.port = port;
                        st.ws_path = ws_path.clone();
                        return Some((port, ws_path));
                    }
                }
            }
        }
        None
    }

    pub async fn ensure_running(&self) -> Result<u16> {
        let mut st = self.inner.lock().await;
        if let Some((port, ws)) = self.discover_locked(&mut st).await {
            sync_chrome_auto_connect(&self.home, port, &ws);
            return Ok(port);
        }
        let Some(bin) = find_chrome_binary() else {
            return Err(anyhow!("Google Chrome / Chromium is not installed on this server"));
        };
        let data_dir = self.home.join(".config/srv-chrome");
        std::fs::create_dir_all(&data_dir)?;
        let port_file = data_dir.join("DevToolsActivePort");
        let _ = std::fs::remove_file(&port_file);

        let mut cmd = tokio::process::Command::new(&bin);
        cmd.args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            &format!("--user-data-dir={}", data_dir.display()),
            "--no-first-run",
            "--no-default-browser-check",
            "--password-store=basic",
            "--disable-dev-shm-usage",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "--window-size=1440,900",
        ]);
        #[cfg(unix)]
        if unsafe { libc::geteuid() } == 0 {
            cmd.arg("--no-sandbox");
        }
        cmd.arg("about:blank")
            .env("HOME", &self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = cmd.spawn()?;
        st._child = Some(child);

        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Ok(raw) = std::fs::read(&port_file) {
                if let Some((port, ws)) = parse_devtools_active_port(&raw) {
                    if Self::probe_cdp(port).await {
                        st.port = port;
                        st.ws_path = ws.clone();
                        sync_chrome_auto_connect(&self.home, port, &ws);
                        return Ok(port);
                    }
                }
            }
        }
        Err(anyhow!("Chrome did not expose DevToolsActivePort within 5s"))
    }

    pub async fn list_tabs(&self, port: u16) -> Result<Vec<BrowserTab>> {
        let (st, body) = cdp_http_req(port, Method::GET, "/json/list").await?;
        if !st.is_success() {
            return Err(anyhow!("CDP /json/list returned HTTP {}", st.as_u16()));
        }
        #[derive(Deserialize)]
        struct RawTarget {
            #[serde(default)]
            id: String,
            #[serde(default, rename = "type")]
            kind: String,
            #[serde(default)]
            title: String,
            #[serde(default)]
            url: String,
            #[serde(default, rename = "webSocketDebuggerUrl")]
            ws_url: String,
        }
        let rows: Vec<RawTarget> = serde_json::from_slice(&body)?;
        let mut tabs = Vec::new();
        for r in rows {
            if r.kind == "page" && !r.id.is_empty() {
                tabs.push(BrowserTab {
                    id: r.id,
                    title: r.title,
                    url: r.url,
                    active: tabs.is_empty(),
                    ws_url: r.ws_url,
                });
            }
        }
        Ok(tabs)
    }

    pub async fn new_tab(&self, port: u16, target_url: &str) -> Result<BrowserTab> {
        let u = normalize_browser_url(target_url);
        let path = format!("/json/new?{}", u.replace(' ', "%20"));
        let (st, body) = cdp_http_req(port, Method::PUT, &path).await?;
        if !st.is_success() {
            return Err(anyhow!("CDP /json/new failed HTTP {}", st.as_u16()));
        }
        let v: Value = serde_json::from_slice(&body)?;
        Ok(BrowserTab {
            id: v["id"].as_str().unwrap_or("").to_string(),
            title: v["title"].as_str().unwrap_or("").to_string(),
            url: v["url"].as_str().unwrap_or(&u).to_string(),
            active: true,
            ws_url: v["webSocketDebuggerUrl"].as_str().unwrap_or("").to_string(),
        })
    }

    pub async fn close_tab(&self, port: u16, tab_id: &str) {
        let _ = cdp_http_req(port, Method::GET, &format!("/json/close/{tab_id}")).await;
    }

    pub async fn activate_tab(&self, port: u16, tab_id: &str) {
        let _ = cdp_http_req(port, Method::GET, &format!("/json/activate/{tab_id}")).await;
    }

    async fn resolve_tab(&self, port: u16, tab_id: &str) -> Result<BrowserTab> {
        let mut tabs = self.list_tabs(port).await?;
        if tabs.is_empty() {
            let t = self.new_tab(port, "about:blank").await?;
            tabs.push(t);
        }
        let target = if !tab_id.trim().is_empty() {
            tabs.into_iter()
                .find(|t| t.id == tab_id.trim())
                .ok_or_else(|| anyhow!("tab {:?} not found", tab_id))?
        } else {
            tabs.into_iter()
                .next()
                .ok_or_else(|| anyhow!("no active browser tab"))?
        };
        if target.ws_url.is_empty() {
            return Err(anyhow!("browser tab missing webSocketDebuggerUrl"));
        }
        Ok(target)
    }

    /// Runs a single request/response CDP command against a tab with a bounded timeout.
    pub async fn cdp_call(
        &self,
        tab_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<(BrowserTab, Value)> {
        let port = self.ensure_running().await?;
        let tab = self.resolve_tab(port, tab_id).await?;
        let mut stream = tokio::time::timeout(timeout, connect_cdp_ws(&tab.ws_url))
            .await
            .map_err(|_| anyhow!("CDP WS connect timeout"))??;
        let call_id = 42u64;
        let payload = serde_json::to_vec(&json!({
            "id": call_id,
            "method": method,
            "params": params,
        }))?;
        write_cdp_ws_text(&mut stream, &payload).await?;

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
            if rem.is_zero() {
                return Err(anyhow!("CDP command {method} timed out"));
            }
            let msg = tokio::time::timeout(rem, read_ws_frame(&mut stream, 32 * 1024 * 1024))
                .await
                .map_err(|_| anyhow!("CDP command {method} timed out"))??;
            if let WsMessage::Text(txt) = msg {
                if let Ok(env) = serde_json::from_str::<Value>(&txt) {
                    if env["id"].as_u64() == Some(call_id) {
                        if let Some(err) = env.get("error") {
                            return Err(anyhow!("CDP error: {err}"));
                        }
                        return Ok((tab, env.get("result").cloned().unwrap_or(json!({}))));
                    }
                }
            } else if matches!(msg, WsMessage::Close) {
                return Err(anyhow!("CDP socket closed before response"));
            }
        }
    }

    /// Evaluates a JavaScript expression in the active (or selected) tab and returns its JSON value.
    pub async fn eval_js(&self, tab_id: &str, expression: &str, await_promise: bool) -> Result<Value> {
        let (tab, res) = self
            .cdp_call(
                tab_id,
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": await_promise,
                }),
                Duration::from_secs(20),
            )
            .await?;
        if let Some(exc) = res.get("exceptionDetails") {
            let msg = exc["exception"]["description"]
                .as_str()
                .or_else(|| exc["text"].as_str())
                .unwrap_or("JS exception");
            return Err(anyhow!("{msg}"));
        }
        Ok(json!({
            "tab_id": tab.id,
            "url": tab.url,
            "title": tab.title,
            "type": res["result"]["type"],
            "value": res["result"]["value"],
        }))
    }

    /// Captures a PNG/JPEG screenshot from Chrome via CDP and optionally saves it to disk.
    pub async fn capture_screenshot(
        &self,
        tab_id: &str,
        format: &str,
        full_page: bool,
        save_path: &str,
    ) -> Result<Value> {
        let fmt = if format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg") {
            "jpeg"
        } else {
            "png"
        };
        let mut params = json!({ "format": fmt });
        if fmt == "jpeg" {
            params["quality"] = json!(85);
        }
        if full_page {
            params["captureBeyondViewport"] = json!(true);
        }
        let (tab, res) = self
            .cdp_call(tab_id, "Page.captureScreenshot", params, Duration::from_secs(20))
            .await?;
        let b64 = res["data"]
            .as_str()
            .ok_or_else(|| anyhow!("CDP screenshot returned no data"))?;
        let raw = STANDARD.decode(b64)?;
        let saved = if !save_path.trim().is_empty() {
            let p = PathBuf::from(save_path.trim());
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&p, &raw)?;
            p.to_string_lossy().into_owned()
        } else {
            let ext = if fmt == "jpeg" { "jpg" } else { "png" };
            let p = format!(
                "/tmp/srv_browser_{}.{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                ext
            );
            std::fs::write(&p, &raw)?;
            p
        };
        Ok(json!({
            "tab_id": tab.id,
            "url": tab.url,
            "title": tab.title,
            "format": fmt,
            "mime_type": if fmt == "jpeg" { "image/jpeg" } else { "image/png" },
            "bytes": raw.len(),
            "path": saved,
            "data_base64": b64,
        }))
    }

    /// Extracts visible page text, title, URL, and interactive elements summary.
    pub async fn extract_text(&self, tab_id: &str, max_chars: usize) -> Result<Value> {
        let cap = if max_chars == 0 { 24_000 } else { max_chars.min(200_000) };
        let js = format!(
            "(() => {{\
                const text = (document.body ? document.body.innerText : '').slice(0, {cap});\
                const links = Array.from(document.querySelectorAll('a[href],button,input,textarea,select')).slice(0, 60).map(el => ({{\
                    tag: el.tagName.toLowerCase(),\
                    text: (el.innerText || el.value || el.placeholder || el.getAttribute('aria-label') || '').trim().slice(0, 80),\
                    href: el.getAttribute('href') || '',\
                    id: el.id || '',\
                    name: el.getAttribute('name') || '',\
                    type: el.getAttribute('type') || ''\
                }}));\
                return {{ title: document.title, url: location.href, text, interactive: links }};\
            }})()"
        );
        self.eval_js(tab_id, &js, false).await
    }

    /// Performs high-level DOM / browser actions (`navigate`, `click`, `type`, `key`, `wait_selector`, `reload`, `new_tab`, `activate_tab`, `close_tab`).
    pub async fn act(&self, req: &Value) -> Result<Value> {
        let action = req["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
        let tab_id = req["tab_id"].as_str().unwrap_or("");
        let port = self.ensure_running().await?;
        match action.as_str() {
            "new_tab" => {
                let u = req["url"].as_str().unwrap_or("about:blank");
                let tab = self.new_tab(port, u).await?;
                Ok(json!({ "ok": true, "tab": tab }))
            }
            "activate_tab" => {
                if tab_id.trim().is_empty() {
                    return Err(anyhow!("tab_id is required"));
                }
                self.activate_tab(port, tab_id.trim()).await;
                Ok(json!({ "ok": true, "tab_id": tab_id }))
            }
            "close_tab" => {
                if tab_id.trim().is_empty() {
                    return Err(anyhow!("tab_id is required"));
                }
                self.close_tab(port, tab_id.trim()).await;
                Ok(json!({ "ok": true, "closed": tab_id }))
            }
            "navigate" => {
                let url = normalize_browser_url(req["url"].as_str().unwrap_or(""));
                let (tab, res) = self
                    .cdp_call(tab_id, "Page.navigate", json!({ "url": url }), Duration::from_secs(20))
                    .await?;
                tokio::time::sleep(Duration::from_millis(600)).await;
                Ok(json!({ "ok": true, "tab_id": tab.id, "url": url, "frame_id": res["frameId"] }))
            }
            "reload" => {
                let (tab, _) = self
                    .cdp_call(tab_id, "Page.reload", json!({}), Duration::from_secs(20))
                    .await?;
                Ok(json!({ "ok": true, "tab_id": tab.id, "reloaded": true }))
            }
            "click" => {
                if let Some(sel) = req["selector"].as_str().filter(|s| !s.trim().is_empty()) {
                    let sel_json = serde_json::to_string(sel)?;
                    let js = format!(
                        "(() => {{ const el = document.querySelector({sel_json}); if (!el) return {{ ok: false, error: 'selector not found' }}; el.scrollIntoView({{block:'center'}}); el.click(); return {{ ok: true, tag: el.tagName, text: (el.innerText||'').trim().slice(0,80) }}; }})()"
                    );
                    return self.eval_js(tab_id, &js, false).await;
                }
                let x = req["x"].as_f64().unwrap_or(0.0);
                let y = req["y"].as_f64().unwrap_or(0.0);
                self.cdp_call(tab_id, "Input.dispatchMouseEvent", json!({"type":"mousePressed","x":x,"y":y,"button":"left","clickCount":1}), Duration::from_secs(10)).await?;
                let (tab, _) = self.cdp_call(tab_id, "Input.dispatchMouseEvent", json!({"type":"mouseReleased","x":x,"y":y,"button":"left","clickCount":1}), Duration::from_secs(10)).await?;
                Ok(json!({ "ok": true, "tab_id": tab.id, "clicked": [x, y] }))
            }
            "type" | "fill" => {
                let text = req["text"].as_str().unwrap_or("");
                if let Some(sel) = req["selector"].as_str().filter(|s| !s.trim().is_empty()) {
                    let sel_json = serde_json::to_string(sel)?;
                    let txt_json = serde_json::to_string(text)?;
                    let clear = req["clear"].as_bool().unwrap_or(true);
                    let js = format!(
                        "(() => {{ const el = document.querySelector({sel_json}); if (!el) return {{ ok: false, error: 'selector not found' }}; el.focus(); if ({clear} && 'value' in el) el.value = ''; if ('value' in el) {{ el.value = el.value + {txt_json}; el.dispatchEvent(new Event('input', {{bubbles:true}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); }} else {{ el.textContent = {txt_json}; }} return {{ ok: true, tag: el.tagName }}; }})()"
                    );
                    return self.eval_js(tab_id, &js, false).await;
                }
                let (tab, _) = self
                    .cdp_call(tab_id, "Input.insertText", json!({ "text": text }), Duration::from_secs(10))
                    .await?;
                Ok(json!({ "ok": true, "tab_id": tab.id, "typed": text.len() }))
            }
            "key" => {
                let key = req["key"].as_str().unwrap_or("Enter");
                let text = if key == "Enter" { "\r" } else { "" };
                self.cdp_call(tab_id, "Input.dispatchKeyEvent", json!({"type":"keyDown","key":key,"text":text}), Duration::from_secs(10)).await?;
                let (tab, _) = self.cdp_call(tab_id, "Input.dispatchKeyEvent", json!({"type":"keyUp","key":key}), Duration::from_secs(10)).await?;
                Ok(json!({ "ok": true, "tab_id": tab.id, "key": key }))
            }
            "wait_selector" => {
                let sel = req["selector"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| anyhow!("selector is required"))?;
                let timeout_ms = req["timeout_ms"].as_u64().unwrap_or(10_000).min(30_000);
                let sel_json = serde_json::to_string(sel)?;
                let js = format!(
                    "new Promise((resolve) => {{ const t0 = Date.now(); const check = () => {{ const el = document.querySelector({sel_json}); if (el) return resolve({{ found: true, tag: el.tagName, text: (el.innerText||'').trim().slice(0,120) }}); if (Date.now() - t0 >= {timeout_ms}) return resolve({{ found: false, timeout: true }}); setTimeout(check, 150); }}; check(); }})"
                );
                self.eval_js(tab_id, &js, true).await
            }
            other => Err(anyhow!("unsupported browser action: {other}")),
        }
    }

    pub async fn status(&self) -> BrowserStatus {
        let mut st = self.inner.lock().await;
        let port = match self.discover_locked(&mut st).await {
            Some((p, _)) => p,
            None => {
                return BrowserStatus {
                    running: false,
                    tabs: Vec::new(),
                    ..Default::default()
                };
            }
        };
        drop(st);
        match self.list_tabs(port).await {
            Ok(tabs) => {
                let active_tab_id = tabs.first().map(|t| t.id.clone()).unwrap_or_default();
                BrowserStatus {
                    running: true,
                    port,
                    active_tab_id,
                    tabs,
                    error: String::new(),
                }
            }
            Err(e) => BrowserStatus {
                running: true,
                port,
                tabs: Vec::new(),
                error: e.to_string(),
                ..Default::default()
            },
        }
    }

    /// Runs an interactive CDP live screencast + mouse/keyboard/tab control session over a client WS.
    pub async fn run_stream_session<IO>(self: Arc<Self>, client_io: IO, initial_url: String)
    where
        IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let (mut c_read, c_write) = tokio::io::split(client_io);
        let c_write = Arc::new(Mutex::new(c_write));

        let port = match self.ensure_running().await {
            Ok(p) => p,
            Err(e) => {
                let msg = serde_json::to_vec(&json!({"type": "state", "tabs": [], "error": e.to_string()})).unwrap();
                let mut w = c_write.lock().await;
                let _ = write_ws_text(&mut *w, &msg).await;
                return;
            }
        };

        let mut tabs = self.list_tabs(port).await.unwrap_or_default();
        if tabs.is_empty() {
            if let Ok(t) = self.new_tab(port, &initial_url).await {
                tabs.push(t);
            }
        }
        let Some(active) = tabs.first().cloned() else {
            return;
        };
        self.activate_tab(port, &active.id).await;
        let Ok(cdp_tcp) = connect_cdp_ws(&active.ws_url).await else {
            return;
        };
        let (mut cdp_read, cdp_write) = tokio::io::split(cdp_tcp);
        let cdp_write = Arc::new(Mutex::new(cdp_write));
        let next_id = Arc::new(AtomicU64::new(1));

        let send_cdp = {
            let cw = cdp_write.clone();
            let nid = next_id.clone();
            move |method: &'static str, params: Value| {
                let cw = cw.clone();
                let id = nid.fetch_add(1, Ordering::Relaxed);
                let payload = serde_json::to_vec(&json!({
                    "id": id,
                    "method": method,
                    "params": params,
                }))
                .unwrap();
                async move {
                    let mut w = cw.lock().await;
                    let _ = write_cdp_ws_text(&mut *w, &payload).await;
                }
            }
        };

        let (mut vw, mut vh) = clamp_viewport(1280, 800);
        send_cdp("Page.enable", json!({})).await;
        send_cdp(
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": 75, "maxWidth": vw, "maxHeight": vh, "everyNthFrame": 1 }),
        )
        .await;
        if !initial_url.is_empty() {
            send_cdp("Page.navigate", json!({ "url": normalize_browser_url(&initial_url) })).await;
        }

        // Send initial state message
        {
            let st_msg = serde_json::to_vec(&json!({
                "type": "state",
                "tabs": tabs,
                "active_tab_id": active.id,
                "url": active.url,
                "title": active.title,
                "width": vw,
                "height": vh,
            }))
            .unwrap();
            let mut w = c_write.lock().await;
            let _ = write_ws_text(&mut *w, &st_msg).await;
        }

        // CDP -> Client frame pump (decodes base64 JPEG screencast frames -> binary WS frames + sends Ack!)
        let cw_pump = c_write.clone();
        let cdp_w_pump = cdp_write.clone();
        let nid_pump = next_id.clone();
        let pump_task = tokio::spawn(async move {
            while let Ok(msg) = read_ws_frame(&mut cdp_read, 16 * 1024 * 1024).await {
                if let WsMessage::Text(txt) = msg {
                    if let Ok(env) = serde_json::from_str::<Value>(&txt) {
                        if env["method"].as_str() == Some("Page.screencastFrame") {
                            let sid = env["params"]["sessionId"].as_i64().unwrap_or(0);
                            let ack = serde_json::to_vec(&json!({
                                "id": nid_pump.fetch_add(1, Ordering::Relaxed),
                                "method": "Page.screencastFrameAck",
                                "params": { "sessionId": sid },
                            }))
                            .unwrap();
                            {
                                let mut w = cdp_w_pump.lock().await;
                                let _ = write_cdp_ws_text(&mut *w, &ack).await;
                            }
                            if let Some(b64) = env["params"]["data"].as_str() {
                                if let Ok(jpeg) = STANDARD.decode(b64) {
                                    let mut w = cw_pump.lock().await;
                                    if write_ws_frame(&mut *w, 0x02, &jpeg).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });

        // Client -> CDP interactive control loop (navigate, reload, resize, mouse, key, paste, tab_new/close)
        while let Ok(msg) = read_ws_frame(&mut c_read, 1024 * 1024).await {
            let WsMessage::Text(txt) = msg else {
                if matches!(msg, WsMessage::Close) {
                    break;
                }
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&txt) else {
                continue;
            };
            match v["type"].as_str().unwrap_or("") {
                "ping" => {
                    let mut w = c_write.lock().await;
                    let _ = write_ws_text(&mut *w, br#"{"type":"pong"}"#).await;
                }
                "navigate" => {
                    if let Some(u) = v["url"].as_str().filter(|s| !s.trim().is_empty()) {
                        send_cdp("Page.navigate", json!({ "url": normalize_browser_url(u) })).await;
                    }
                }
                "reload" => send_cdp("Page.reload", json!({})).await,
                "resize" => {
                    let (nw, nh) = clamp_viewport(
                        v["width"].as_u64().unwrap_or(1280) as u32,
                        v["height"].as_u64().unwrap_or(800) as u32,
                    );
                    if nw != vw || nh != vh {
                        vw = nw;
                        vh = nh;
                        send_cdp(
                            "Page.startScreencast",
                            json!({ "format": "jpeg", "quality": 75, "maxWidth": vw, "maxHeight": vh, "everyNthFrame": 1 }),
                        )
                        .await;
                    }
                }
                "mouse" => {
                    let mut p = json!({
                        "type": v["event"].as_str().unwrap_or("mouseMoved"),
                        "x": v["x"].as_f64().unwrap_or(0.0),
                        "y": v["y"].as_f64().unwrap_or(0.0),
                        "modifiers": v["modifiers"].as_i64().unwrap_or(0),
                    });
                    if let Some(b) = v["button"].as_str().filter(|s| !s.is_empty()) {
                        p["button"] = json!(b);
                    }
                    if let Some(cc) = v["clickCount"].as_i64().filter(|&n| n > 0) {
                        p["clickCount"] = json!(cc);
                    }
                    if v["event"].as_str() == Some("mouseWheel") {
                        p["deltaX"] = json!(v["deltaX"].as_f64().unwrap_or(0.0));
                        p["deltaY"] = json!(v["deltaY"].as_f64().unwrap_or(0.0));
                    }
                    send_cdp("Input.dispatchMouseEvent", p).await;
                }
                "key" => {
                    let mut p = json!({
                        "type": v["event"].as_str().filter(|s| !s.is_empty()).unwrap_or("keyDown"),
                        "modifiers": v["modifiers"].as_i64().unwrap_or(0),
                    });
                    if let Some(k) = v["key"].as_str().filter(|s| !s.is_empty()) { p["key"] = json!(k); }
                    if let Some(c) = v["code"].as_str().filter(|s| !s.is_empty()) { p["code"] = json!(c); }
                    if let Some(t) = v["text"].as_str().filter(|s| !s.is_empty()) {
                        p["text"] = json!(t);
                        p["unmodifiedText"] = json!(t);
                    }
                    if let Some(vk) = v["vk"].as_i64().filter(|&n| n != 0) {
                        p["windowsVirtualKeyCode"] = json!(vk);
                        p["nativeVirtualKeyCode"] = json!(vk);
                    }
                    send_cdp("Input.dispatchKeyEvent", p).await;
                }
                "paste" => {
                    if let Some(t) = v["text"].as_str().filter(|s| !s.is_empty()) {
                        send_cdp("Input.insertText", json!({ "text": t })).await;
                    }
                }
                "tab_new" => {
                    let u = v["url"].as_str().unwrap_or("about:blank");
                    let _ = self.new_tab(port, u).await;
                }
                "tab_close" => {
                    if let Some(tid) = v["tab_id"].as_str().filter(|s| !s.is_empty()) {
                        self.close_tab(port, tid).await;
                    }
                }
                _ => {}
            }
        }
        pump_task.abort();
    }
}

fn json_resp<T: Serialize>(status: StatusCode, val: &T) -> Response<Full<Bytes>> {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap()
}

pub async fn spawn_browser_unix(
    sock_path: PathBuf,
    mgr: Arc<BrowserManager>,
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
            let io = TokioIo::new(stream);
            let m = mgr.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |mut req: Request<Incoming>| {
                    let mgr = m.clone();
                    async move {
                        let method = req.method().clone();
                        let path = req.uri().path().to_string();
                        let resp = match (method, path.as_str()) {
                            (Method::GET, "/api/browser" | "/api/browser/status") => {
                                json_resp(StatusCode::OK, &mgr.status().await)
                            }
                            (Method::POST, "/api/browser/start") => {
                                match mgr.ensure_running().await {
                                    Ok(_) => json_resp(StatusCode::OK, &mgr.status().await),
                                    Err(e) => json_resp(
                                        StatusCode::SERVICE_UNAVAILABLE,
                                        &BrowserStatus {
                                            running: false,
                                            error: e.to_string(),
                                            ..Default::default()
                                        },
                                    ),
                                }
                            }
                            (Method::POST, "/api/browser/navigate") => {
                                let body = req
                                    .into_body()
                                    .collect()
                                    .await
                                    .map(|b| b.to_bytes())
                                    .unwrap_or_default();
                                let v = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
                                let url = v["url"].as_str().unwrap_or("").to_string();
                                let tab_id = v["tab_id"].as_str().unwrap_or("");
                                if !tab_id.is_empty() {
                                    match mgr.act(&json!({"action": "navigate", "tab_id": tab_id, "url": url})).await {
                                        Ok(res) => json_resp(StatusCode::OK, &res),
                                        Err(e) => json_resp(StatusCode::BAD_REQUEST, &json!({"error": e.to_string()})),
                                    }
                                } else {
                                    match mgr.ensure_running().await {
                                        Ok(port) => {
                                            let _ = mgr.new_tab(port, &url).await;
                                            json_resp(StatusCode::OK, &mgr.status().await)
                                        }
                                        Err(e) => json_resp(
                                            StatusCode::SERVICE_UNAVAILABLE,
                                            &BrowserStatus {
                                                running: false,
                                                error: e.to_string(),
                                                ..Default::default()
                                            },
                                        ),
                                    }
                                }
                            }
                            (Method::POST, "/api/browser/eval") => {
                                let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                                let v = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
                                let tab_id = v["tab_id"].as_str().unwrap_or("");
                                let expr = v["expression"].as_str().or_else(|| v["js"].as_str()).unwrap_or("");
                                let await_p = v["await_promise"].as_bool().unwrap_or(true);
                                match mgr.eval_js(tab_id, expr, await_p).await {
                                    Ok(res) => json_resp(StatusCode::OK, &res),
                                    Err(e) => json_resp(StatusCode::BAD_REQUEST, &json!({"error": e.to_string()})),
                                }
                            }
                            (Method::POST, "/api/browser/screenshot") => {
                                let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                                let v = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
                                let tab_id = v["tab_id"].as_str().unwrap_or("");
                                let fmt = v["format"].as_str().unwrap_or("png");
                                let full_page = v["full_page"].as_bool().unwrap_or(false);
                                let save_path = v["save_path"].as_str().unwrap_or("");
                                match mgr.capture_screenshot(tab_id, fmt, full_page, save_path).await {
                                    Ok(res) => json_resp(StatusCode::OK, &res),
                                    Err(e) => json_resp(StatusCode::BAD_REQUEST, &json!({"error": e.to_string()})),
                                }
                            }
                            (Method::POST, "/api/browser/text") | (Method::GET, "/api/browser/text") => {
                                let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                                let v = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
                                let tab_id = v["tab_id"].as_str().unwrap_or("");
                                let max_chars = v["max_chars"].as_u64().unwrap_or(24_000) as usize;
                                match mgr.extract_text(tab_id, max_chars).await {
                                    Ok(res) => json_resp(StatusCode::OK, &res),
                                    Err(e) => json_resp(StatusCode::BAD_REQUEST, &json!({"error": e.to_string()})),
                                }
                            }
                            (Method::POST, "/api/browser/act") => {
                                let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                                let v = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
                                match mgr.act(&v).await {
                                    Ok(res) => json_resp(StatusCode::OK, &res),
                                    Err(e) => json_resp(StatusCode::BAD_REQUEST, &json!({"error": e.to_string()})),
                                }
                            }
                            (Method::GET, "/api/browser/stream") => {
                                if let Some(up_resp) = build_ws_upgrade_response(&req) {
                                    let up_fut = hyper::upgrade::on(&mut req);
                                    let mgr_c = mgr.clone();
                                    tokio::spawn(async move {
                                        if let Ok(upgraded) = up_fut.await {
                                            mgr_c
                                                .run_stream_session(TokioIo::new(upgraded), String::new())
                                                .await;
                                        }
                                    });
                                    up_resp
                                } else {
                                    Response::builder()
                                        .status(StatusCode::BAD_REQUEST)
                                        .body(Full::new(Bytes::from_static(b"websocket upgrade required")))
                                        .unwrap()
                                }
                            }
                            _ => Response::builder()
                                .status(StatusCode::NOT_FOUND)
                                .body(Full::new(Bytes::from_static(b"not found")))
                                .unwrap(),
                        };
                        Ok::<_, std::convert::Infallible>(resp)
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unix_proxy::unix_json_call;

    #[test]
    fn parses_devtools_active_port_and_normalizes_urls() {
        let (p, ws) = parse_devtools_active_port(b"41234\n/devtools/browser/abc-123\n").unwrap();
        assert_eq!(p, 41234);
        assert_eq!(ws, "/devtools/browser/abc-123");
        assert!(parse_devtools_active_port(b"bad\n").is_none());
        assert_eq!(normalize_browser_url("example.com"), "https://example.com");
        assert_eq!(normalize_browser_url("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
        assert_eq!(normalize_browser_url(""), "about:blank");
    }

    #[tokio::test]
    async fn browser_unix_socket_reports_status() {
        let tmp = std::env::temp_dir().join(format!("srv-core-browser-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let sock = tmp.join("browser.sock");
        let mgr = BrowserManager::new(tmp.clone());
        let h = spawn_browser_unix(sock.clone(), mgr).await.unwrap();

        let (st, parsed): (StatusCode, Option<BrowserStatus>) = unix_json_call(
            &sock,
            Method::GET,
            "/api/browser/status",
            &[],
            None,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(st, StatusCode::OK);
        assert!(!parsed.unwrap().running);

        h.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
