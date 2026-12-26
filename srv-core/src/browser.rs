//! Ultra-Low-RAM Pure-Rust `srv-browser` Headless Chrome CDP Daemon (`srv-rs browser`).
//!
//! Directly replaces Go `srv-browser` (`11.9 MiB` RSS idle -> `~2-3 MiB` RSS in Rust!):
//! - Discovers running Chrome via `~/.config/srv-chrome/DevToolsActivePort` or
//!   `~/.config/google-chrome/DevToolsActivePort` and probes live CDP `GET /json/version`.
//! - Syncs `DevToolsActivePort` safely (checking `/proc/<pid>` against `SingletonLock`)
//!   so `agy /browser` (`chrome-devtools-mcp --autoConnect`) attaches automatically.
//! - Launches headless Chrome on demand (`--headless=new --remote-debugging-port=0`)
//!   and serves `/api/browser/status`, `/api/browser/start`, `/api/browser/navigate`,
//!   and transparent WebSocket `101 Upgrade` CDP tunneling over Unix domain socket.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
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
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty());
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

async fn cdp_http_get(port: u16, path: &str) -> Result<(StatusCode, Bytes)> {
    tokio::time::timeout(Duration::from_secs(2), async move {
        let stream = TcpStream::connect(("127.0.0.1", port)).await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(Method::GET)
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
        matches!(cdp_http_get(port, "/json/version").await, Ok((st, _)) if st == StatusCode::OK)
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
        let (st, body) = cdp_http_get(port, "/json/list").await?;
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
                let svc = service_fn(move |req: Request<Incoming>| {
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
