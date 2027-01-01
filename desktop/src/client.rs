use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

use crate::config::Server;

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub installed: Option<bool>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize, Default)]
pub struct CatalogResponse {
    #[serde(default)]
    pub hosts: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub agents: Vec<AgentInfo>,
    #[serde(default)]
    pub personal: bool,
    #[serde(default, rename = "canInvite")]
    pub can_invite: bool,
    #[serde(default)]
    pub role: String,
    #[serde(default, rename = "isAdmin")]
    pub is_admin: bool,
    #[serde(default, rename = "fullAccess")]
    pub full_access: bool,
}

fn de_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SessionShareEntry {
    pub grant_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub read_only: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub host: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dir: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub agent: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cols: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub rows: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub worker: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub started: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub exited: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub shell: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub shared: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub shared_with: Vec<SessionShareEntry>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub read_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub can_share: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub share_read_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub preview: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub waiting: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub revision: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub parent_session: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_event_kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_event_summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_event_ts: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub unread_child_events: usize,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub exit_signal: Option<i32>,
}

impl SessionInfo {
    pub fn display_title(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_string();
        }
        let folder = self.short_dir();
        if !folder.is_empty() && folder != "~" {
            return folder;
        }
        if !self.agent.is_empty() {
            return self.agent.clone();
        }
        self.id.chars().take(8).collect()
    }

    pub fn short_dir(&self) -> String {
        let d = self.dir.trim().trim_end_matches('/');
        if d.is_empty() || d == "/" {
            return if d == "/" { "/".into() } else { "~".into() };
        }
        d.rsplit('/').next().unwrap_or(d).to_string()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateSessionReq {
    pub host: String,
    pub dir: String,
    pub agent: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub cols: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub rows: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub create_dir: bool,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub mod_time: i64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FileListing {
    pub path: String,
    pub parent: String,
    #[serde(default)]
    pub entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FilePreview {
    #[allow(dead_code)]
    pub path: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub mod_time: i64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FileWriteResp {
    #[allow(dead_code)]
    pub path: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub mod_time: i64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct UploadInitResp {
    pub upload_id: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub chunk_size: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct P2PTicketResp {
    pub udp_port: u16,
    pub cert_sha256: String,
    pub ticket: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub size: u64,
    #[serde(default)]
    #[allow(dead_code)]
    pub mod_time: i64,
}

#[derive(Debug, Clone)]
pub enum FileWatchEvent {
    Connected { live_ws: bool },
    Change(FilePreview),
    Deleted(#[allow(dead_code)] String),
    Error(String),
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize, Default)]
pub struct FileUploadResp {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize, Default)]
pub struct FolderListing {
    pub path: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub missing: bool,
    #[serde(default)]
    pub suggestion: String,
    #[serde(default)]
    pub can_create: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SystemStats {
    #[serde(default)]
    pub load1: f64,
    #[serde(default)]
    pub cpu_cores: i32,
    #[serde(default)]
    pub mem_used_mb: u64,
    #[serde(default)]
    pub mem_total_mb: u64,
    #[serde(default)]
    pub disk_used_gb: f64,
    #[serde(default)]
    pub disk_total_gb: f64,
    #[serde(default)]
    pub uptime_sec: i64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct WorkerStats {
    #[serde(default)]
    pub memory_bytes: u64,
    #[serde(default)]
    pub cpu_usec: u64,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub uid: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct PathGrant {
    pub path: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub granted_at: i64,
    #[serde(default)]
    pub expires_at: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct AccessRequest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub grant_id: String,
    #[serde(default)]
    pub grant_label: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub protected_root: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub requested_mode: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub resolved_at: i64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AccessRequestsResp {
    #[serde(default)]
    pub requests: Vec<AccessRequest>,
    #[serde(default)]
    pub protected_paths: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct SuperrootApprovalNotice {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub protected_root: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub requested_mode: String,
    #[serde(default)]
    pub status: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub message: String,
}

pub fn extract_superroot_approval_notice(err_msg: &str) -> Option<SuperrootApprovalNotice> {
    let start = err_msg.find('{')?;
    let end = err_msg.rfind('}')?;
    if end <= start {
        return None;
    }
    let parsed = serde_json::from_str::<SuperrootApprovalNotice>(&err_msg[start..=end]).ok()?;
    if parsed.code == "superroot_approval_required" {
        Some(parsed)
    } else {
        None
    }
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct GrantDeviceView {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_seen: i64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct GrantView {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub token_version: i32,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub full_access: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_desktop: bool,
    #[serde(default)]
    pub allow_web: bool,
    #[serde(default)]
    pub allow_shell: bool,
    #[serde(default)]
    pub allowed_agents: Option<Vec<String>>,
    #[serde(default)]
    pub isolated_agents: Vec<String>,
    #[serde(default)]
    pub allowed_dirs: Vec<String>,
    #[serde(default)]
    pub max_sessions: i32,
    #[serde(default)]
    pub memory_mb: i32,
    #[serde(default)]
    pub cpu_percent: i32,
    #[serde(default)]
    pub invite_code: String,
    #[serde(default)]
    pub invite_url: String,
    #[serde(default)]
    pub invite_expires_at: i64,
    #[serde(default)]
    pub deep_link: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub devices: Vec<GrantDeviceView>,
    #[serde(default)]
    pub path_grants: Vec<PathGrant>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub web_url: String,
    #[serde(default)]
    pub join_cmd: String,
    #[serde(default)]
    pub install_cmd: String,
    #[serde(default)]
    pub install_win_cmd: String,
    #[serde(default)]
    pub sessions: i32,
    #[serde(default)]
    pub stats: Option<WorkerStats>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateGrantReq {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_access: bool,
    pub read_only: bool,
    pub allow_desktop: bool,
    pub allow_web: bool,
    pub allow_shell: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_agents: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub isolated_agents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allowed_dirs: Vec<String>,
    pub max_sessions: i32,
    pub memory_mb: i32,
    pub cpu_percent: i32,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PatchGrantReq {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_desktop: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_web: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_shell: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_agents: Option<Option<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolated_agents: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_dirs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct StreamFrame {
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub snapshot: bool,
    #[serde(default)]
    pub history: Vec<String>,
    #[serde(default)]
    pub data: String,
    #[serde(default)]
    pub clipboard: String,
    #[serde(default)]
    pub cols: usize,
    #[serde(default)]
    pub rows: usize,
    #[serde(default)]
    pub exited: bool,
}

#[derive(Debug, Clone)]
pub enum TerminalStreamEvent {
    Connected,
    Frame(StreamFrame),
    LatencyMs(u32),
    Disconnected(String),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum TerminalOutbound {
    RawBytes(Vec<u8>),
    TextJson(String),
    Close,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum NodeEvent {
    Connected,
    Heartbeat,
    Sessions(Vec<SessionInfo>),
    Grants(Vec<GrantView>),
    AccessRequests {
        requests: Vec<AccessRequest>,
        protected_paths: Vec<String>,
    },
    MyAccessRequests(Vec<AccessRequest>),
    Disconnected(String),
}

#[derive(Debug, Clone)]
pub struct UploadedImage {
    pub path: String,
    pub pasted: bool,
}

#[derive(Clone)]
pub struct NodeClient {
    http: reqwest::Client,
    base_url: Arc<String>,
    ws_base: Arc<String>,
    token: Arc<String>,
    #[allow(dead_code)]
    host: Arc<String>,
}

impl NodeClient {
    pub fn new(server: &Server) -> Result<Self> {
        if !server.is_node() {
            return Err(anyhow!("server {} is not an HTTPS node", server.host));
        }
        let http = reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .tcp_keepalive(Duration::from_secs(10))
            .tcp_nodelay(true)
            .http2_adaptive_window(true)
            .http2_initial_stream_window_size(Some(4 * 1024 * 1024))
            .http2_initial_connection_window_size(Some(8 * 1024 * 1024))
            .http2_keep_alive_interval(Some(Duration::from_secs(8)))
            .http2_keep_alive_timeout(Duration::from_secs(4))
            .http2_keep_alive_while_idle(true)
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(30))
            .build()
            .context("failed to build HTTP/2 client")?;
        Ok(Self {
            http,
            base_url: Arc::new(server.base_url()),
            ws_base: Arc::new(server.ws_base_url()),
            token: Arc::new(server.token.trim().to_string()),
            host: Arc::new(server.host.clone()),
        })
    }

    #[allow(dead_code)]
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn bearer_header(&self) -> String {
        self.auth_header()
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn ws_url(&self, path: &str) -> String {
        format!("{}{}", self.ws_base, path)
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.token)
    }

    async fn check_error(resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.text().await.unwrap_or_default();
        let trimmed = body.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty()
            || lower.starts_with("<!doctype")
            || lower.starts_with("<html")
            || lower.contains("<body")
        {
            let reason = status.canonical_reason().unwrap_or("Request failed");
            return Err(anyhow!("HTTP {} {}", status.as_u16(), reason));
        }
        let single_line = trimmed
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" — ");
        let clean: String = single_line.chars().take(180).collect();
        Err(anyhow!("HTTP {}: {}", status.as_u16(), clean))
    }

    pub async fn catalog(&self) -> Result<CatalogResponse> {
        let resp = self
            .http
            .get(self.url("/api/catalog"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    #[allow(dead_code)]
    pub async fn list_sessions(&self) -> Result<Vec<SessionInfo>> {
        let resp = self
            .http
            .get(self.url("/api/sessions?preview=1"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn create_session(&self, req: &CreateSessionReq) -> Result<SessionInfo> {
        let resp = self
            .http
            .post(self.url("/api/sessions"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .header("X-Srv-No-Fallback-Shell", "1")
            .json(req)
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn rename_session(&self, id: &str, name: &str) -> Result<SessionInfo> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/sessions/{id}/name")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { name })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn close_session(&self, id: &str) -> Result<()> {
        let resp = self
            .http
            .post(self.url(&format!("/api/sessions/{id}/close")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn resize_session(&self, id: &str, cols: usize, rows: usize) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            #[serde(rename = "Cols")]
            cols: usize,
            #[serde(rename = "Rows")]
            rows: usize,
        }
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let resp = self
            .http
            .post(self.url(&format!("/api/sessions/{id}/resize")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { cols, rows })
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn upload_image(&self, id: &str, bytes: Vec<u8>, content_type: &str) -> Result<String> {
        let out = self
            .upload_image_with_paste(id, bytes, content_type, false)
            .await?;
        Ok(out.path)
    }

    pub async fn upload_image_with_paste(
        &self,
        id: &str,
        bytes: Vec<u8>,
        content_type: &str,
        auto_paste: bool,
    ) -> Result<UploadedImage> {
        #[derive(Deserialize)]
        struct Resp {
            path: String,
            #[serde(default)]
            pasted: bool,
        }
        let endpoint = if auto_paste {
            self.url(&format!("/api/sessions/{id}/png?paste=1"))
        } else {
            self.url(&format!("/api/sessions/{id}/png"))
        };
        let auth = self.auth_header();
        let mut last_err: Option<anyhow::Error> = None;

        // Attempt 0: hot warm HTTP/2 pool with a tight failover timeout so a half-dead VPN/NAT
        // socket or congested H2 mux never stalls for 15–30s.
        // Attempt 1: genuinely fresh non-pooled HTTP/1.1 TCP+TLS connection (never send forbidden
        // `Connection: close` over the same pooled HTTP/2 connection!).
        let fast_timeout = Duration::from_secs((5 + (bytes.len() as u64) / (128 * 1024)).clamp(5, 10));
        let fallback_timeout =
            Duration::from_secs((10 + (bytes.len() as u64) / (96 * 1024)).clamp(10, 16));

        for attempt in 0..2 {
            let send_res = if attempt == 0 {
                self.http
                    .post(&endpoint)
                    .header(reqwest::header::AUTHORIZATION, &auth)
                    .header(reqwest::header::CONTENT_TYPE, content_type)
                    .timeout(fast_timeout)
                    .body(bytes.clone())
                    .send()
                    .await
            } else {
                let fresh = reqwest::Client::builder()
                    .http1_only()
                    .pool_max_idle_per_host(0)
                    .tcp_nodelay(true)
                    .connect_timeout(Duration::from_secs(5))
                    .timeout(fallback_timeout)
                    .build()
                    .context("failed to build fresh upload client")?;
                fresh
                    .post(&endpoint)
                    .header(reqwest::header::AUTHORIZATION, &auth)
                    .header(reqwest::header::CONTENT_TYPE, content_type)
                    .timeout(fallback_timeout)
                    .body(bytes.clone())
                    .send()
                    .await
            };
            match send_res {
                Ok(resp) => {
                    let resp = Self::check_error(resp).await?;
                    let out: Resp = resp.json().await?;
                    return Ok(UploadedImage {
                        path: out.path,
                        pasted: out.pasted,
                    });
                }
                Err(e) => {
                    let retryable = e.is_connect() || e.is_request() || e.is_body() || e.is_timeout();
                    last_err = Some(e.into());
                    if !retryable || attempt == 1 {
                        break;
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("image upload failed")))
    }

    pub async fn fetch_sound_pack_bundle(&self, pack_id: &str) -> Result<reqwest::Response> {
        let resp = self
            .http
            .get(self.url(&format!("/api/sound-packs/bundle/{pack_id}")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .timeout(Duration::from_secs(45))
            .send()
            .await?;
        Self::check_error(resp).await
    }

    pub async fn list_files(&self, path: &str, hidden: bool) -> Result<FileListing> {
        let mut url = Url::parse(&self.url("/api/files"))?;
        {
            let mut q = url.query_pairs_mut();
            if !path.is_empty() {
                q.append_pair("path", path);
            }
            if hidden {
                q.append_pair("hidden", "1");
            }
        }
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn preview_file(&self, path: &str) -> Result<FilePreview> {
        let mut url = Url::parse(&self.url("/api/files/preview"))?;
        url.query_pairs_mut().append_pair("path", path);
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn write_file(
        &self,
        path: &str,
        content: &str,
        expected_mod_time: i64,
    ) -> Result<FileWriteResp> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a str,
            #[serde(skip_serializing_if = "is_zero_i64")]
            expected_mod_time: i64,
        }
        let mut url = Url::parse(&self.url("/api/files/write"))?;
        url.query_pairs_mut().append_pair("path", path);
        let resp = self
            .http
            .post(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body {
                content,
                expected_mod_time,
            })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    /// Watches a remote file in real time via WebSocket `/api/files/watch?path=...`
    /// with automatic WS reconnection, and falls back to HTTP preview polling when
    /// connected to an older daemon without `/api/files/watch`.
    pub fn spawn_file_watch(
        &self,
        rt: &tokio::runtime::Handle,
        path: String,
    ) -> (
        mpsc::UnboundedSender<()>,
        mpsc::UnboundedReceiver<FileWatchEvent>,
    ) {
        let (stop_tx, mut stop_rx) = mpsc::unbounded_channel::<()>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<FileWatchEvent>();
        let client = self.clone();

        rt.spawn(async move {
            let mut ws_url = match Url::parse(&client.ws_url("/api/files/watch")) {
                Ok(u) => u,
                Err(e) => {
                    let _ = ev_tx.send(FileWatchEvent::Error(e.to_string()));
                    return;
                }
            };
            ws_url.query_pairs_mut().append_pair("path", &path);
            let auth = client.auth_header();
            let mut backoff_ms = 350u64;

            'ws_loop: loop {
                if stop_rx.try_recv().is_ok() {
                    return;
                }
                let mut req = match ws_url.as_str().into_client_request() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = ev_tx.send(FileWatchEvent::Error(e.to_string()));
                        return;
                    }
                };
                if let Ok(hv) = HeaderValue::from_str(&auth) {
                    req.headers_mut().insert("Authorization", hv);
                }

                match tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio_tungstenite::connect_async_with_config(req, None, true),
                )
                .await
                {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_ms = 350;
                        let _ = ev_tx.send(FileWatchEvent::Connected { live_ws: true });
                        let (mut write, mut read) = ws_stream.split();
                        let mut last_rx = Instant::now();
                        let mut ping_iv = tokio::time::interval_at(
                            tokio::time::Instant::now() + Duration::from_secs(15),
                            Duration::from_secs(15),
                        );
                        ping_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        loop {
                            tokio::select! {
                                _ = stop_rx.recv() => {
                                    let _ = tokio::time::timeout(Duration::from_secs(2), write.send(Message::Close(None))).await;
                                    return;
                                }
                                _ = ping_iv.tick() => {
                                    if last_rx.elapsed() >= Duration::from_secs(40) {
                                        break;
                                    }
                                    if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Ping(b"srv-fw".to_vec().into())))
                                        .await
                                        .map_or(true, |r| r.is_err())
                                    {
                                        break;
                                    }
                                }
                                msg = read.next() => {
                                    match msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            last_rx = Instant::now();
                                            #[derive(Deserialize)]
                                            struct RawEv {
                                                #[serde(default)]
                                                r#type: String,
                                                #[serde(default)]
                                                path: String,
                                                #[serde(default)]
                                                size: i64,
                                                #[serde(default)]
                                                mod_time: i64,
                                                #[serde(default)]
                                                truncated: bool,
                                                #[serde(default)]
                                                binary: bool,
                                                #[serde(default)]
                                                content: String,
                                            }
                                            if let Ok(ev) = serde_json::from_str::<RawEv>(&txt) {
                                                if ev.r#type == "deleted" {
                                                    if ev_tx.send(FileWatchEvent::Deleted(ev.path)).is_err() {
                                                        return;
                                                    }
                                                } else if ev_tx.send(FileWatchEvent::Change(FilePreview {
                                                    path: if ev.path.is_empty() { path.clone() } else { ev.path },
                                                    size: ev.size,
                                                    mod_time: ev.mod_time,
                                                    truncated: ev.truncated,
                                                    binary: ev.binary,
                                                    content: ev.content,
                                                })).is_err() {
                                                    return;
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Ping(p))) => {
                                            last_rx = Instant::now();
                                            if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Pong(p)))
                                                .await
                                                .map_or(true, |r| r.is_err())
                                            {
                                                break;
                                            }
                                        }
                                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                                            last_rx = Instant::now();
                                        }
                                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
                        if resp.status().as_u16() == 404 =>
                    {
                        break 'ws_loop;
                    }
                    Ok(Err(_)) | Err(_) => {}
                }

                let _ = ev_tx.send(FileWatchEvent::Connected { live_ws: false });
                if let Ok(prev) = client.preview_file(&path).await {
                    let _ = ev_tx.send(FileWatchEvent::Change(prev));
                }
                tokio::select! {
                    _ = stop_rx.recv() => return,
                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                }
                backoff_ms = (backoff_ms * 2).min(2500);
            }

            // Fallback polling mode (for older servers without `/api/files/watch`).
            let _ = ev_tx.send(FileWatchEvent::Connected { live_ws: false });
            let mut last_content: Option<String> = None;
            let mut last_size: i64 = -1;
            let mut interval = tokio::time::interval(Duration::from_millis(700));
            loop {
                tokio::select! {
                    _ = stop_rx.recv() => return,
                    _ = interval.tick() => {
                        match client.preview_file(&path).await {
                            Ok(prev) => {
                                let changed = last_content.as_deref() != Some(prev.content.as_str())
                                    || prev.size != last_size;
                                if changed {
                                    last_size = prev.size;
                                    last_content = Some(prev.content.clone());
                                    if ev_tx.send(FileWatchEvent::Change(prev)).is_err() {
                                        return;
                                    }
                                }
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                if msg.contains("HTTP 404") {
                                    let _ = ev_tx.send(FileWatchEvent::Deleted(path.clone()));
                                } else {
                                    let _ = ev_tx.send(FileWatchEvent::Error(msg));
                                }
                            }
                        }
                    }
                }
            }
        });

        (stop_tx, ev_rx)
    }

    /// Watches a project directory via `/api/files/activity?dir=...` for live external
    /// file edits (e.g., an AI agent modifying files) and streams touched paths.
    pub fn spawn_dir_activity_watch(
        &self,
        rt: &tokio::runtime::Handle,
        dir: String,
    ) -> (
        mpsc::UnboundedSender<()>,
        mpsc::UnboundedReceiver<String>,
    ) {
        let (stop_tx, mut stop_rx) = mpsc::unbounded_channel::<()>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<String>();
        let client = self.clone();

        rt.spawn(async move {
            let mut ws_url = match Url::parse(&client.ws_url("/api/files/activity")) {
                Ok(u) => u,
                Err(_) => return,
            };
            ws_url.query_pairs_mut().append_pair("dir", &dir);
            let auth = client.auth_header();
            let mut backoff_ms = 500u64;

            loop {
                if stop_rx.try_recv().is_ok() {
                    return;
                }
                let mut req = match ws_url.as_str().into_client_request() {
                    Ok(r) => r,
                    Err(_) => return,
                };
                if let Ok(hv) = HeaderValue::from_str(&auth) {
                    req.headers_mut().insert("Authorization", hv);
                }
                match tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio_tungstenite::connect_async_with_config(req, None, true),
                )
                .await
                {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_ms = 500;
                        let (mut write, mut read) = ws_stream.split();
                        let mut last_rx = Instant::now();
                        let mut ping_iv = tokio::time::interval_at(
                            tokio::time::Instant::now() + Duration::from_secs(15),
                            Duration::from_secs(15),
                        );
                        ping_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        loop {
                            tokio::select! {
                                _ = stop_rx.recv() => {
                                    let _ = tokio::time::timeout(Duration::from_secs(2), write.send(Message::Close(None))).await;
                                    return;
                                }
                                _ = ping_iv.tick() => {
                                    if last_rx.elapsed() >= Duration::from_secs(40) {
                                        break;
                                    }
                                    if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Ping(b"srv-dw".to_vec().into())))
                                        .await
                                        .map_or(true, |r| r.is_err())
                                    {
                                        break;
                                    }
                                }
                                msg = read.next() => {
                                    match msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            last_rx = Instant::now();
                                            #[derive(Deserialize)]
                                            struct ActEv {
                                                #[serde(default)]
                                                r#type: String,
                                                #[serde(default)]
                                                path: String,
                                            }
                                            if let Ok(ev) = serde_json::from_str::<ActEv>(&txt) {
                                                if ev.r#type == "touch" && !ev.path.is_empty() && ev_tx.send(ev.path).is_err() {
                                                    return;
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Ping(p))) => {
                                            last_rx = Instant::now();
                                            if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Pong(p)))
                                                .await
                                                .map_or(true, |r| r.is_err())
                                            {
                                                break;
                                            }
                                        }
                                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                                            last_rx = Instant::now();
                                        }
                                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
                        if resp.status().as_u16() == 404 =>
                    {
                        return;
                    }
                    Ok(Err(_)) | Err(_) => {}
                }
                tokio::select! {
                    _ = stop_rx.recv() => return,
                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                }
                backoff_ms = (backoff_ms * 2).min(5000);
            }
        });

        (stop_tx, ev_rx)
    }

    pub async fn upload_file(&self, dir: &str, name: &str, data: Vec<u8>) -> Result<FileUploadResp> {
        let mut url = Url::parse(&self.url("/api/files/upload"))?;
        url.query_pairs_mut()
            .append_pair("dir", dir)
            .append_pair("name", name);
        let resp = self
            .http
            .post(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .body(data)
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn rename_file(&self, from: &str, to: &str) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            from: &'a str,
            to: &'a str,
        }
        let resp = self
            .http
            .post(self.url("/api/files/rename"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { from, to })
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn create_dir(&self, host: &str, path: &str) -> Result<FolderListing> {
        #[derive(Serialize)]
        struct Body<'a> {
            host: &'a str,
            path: &'a str,
        }
        let resp = self
            .http
            .post(self.url("/api/dirs"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body {
                host: if host.is_empty() { "local" } else { host },
                path,
            })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn delete_file(&self, path: &str, recursive: bool) -> Result<()> {
        let mut url = Url::parse(&self.url("/api/files"))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("path", path);
            if recursive {
                pairs.append_pair("recursive", "1");
            }
        }
        let resp = self
            .http
            .delete(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn head_download(&self, path: &str) -> Result<(u64, i64)> {
        let mut url = Url::parse(&self.url("/api/files/download"))?;
        url.query_pairs_mut().append_pair("path", path);
        let resp = self
            .http
            .head(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        let size = resp
            .headers()
            .get("x-srv-file-size")
            .or_else(|| resp.headers().get(reqwest::header::CONTENT_LENGTH))
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| anyhow!("missing Content-Length on download HEAD"))?;
        let mod_time = resp
            .headers()
            .get("x-srv-mod-time")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        Ok((size, mod_time))
    }

    /// Reads a remote file directly into memory for in-app File View previews (images, SVGs)
    /// without writing temporary downloads to the user's PC.
    pub async fn read_file_bytes(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let mut url = Url::parse(&self.url("/api/files/download"))?;
        url.query_pairs_mut().append_pair("path", path);
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        if let Some(len) = resp.content_length() {
            if len > max_bytes {
                return Err(anyhow!(
                    "File too large for inline preview ({:.1} MB > {:.0} MB limit)",
                    len as f64 / (1024.0 * 1024.0),
                    max_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
        }
        let bytes = resp.bytes().await?;
        if bytes.len() as u64 > max_bytes {
            return Err(anyhow!("File too large for inline preview"));
        }
        Ok(bytes.to_vec())
    }

    pub async fn upload_init(&self, dir: &str, name: &str, size: u64) -> Result<UploadInitResp> {
        #[derive(Serialize)]
        struct Body<'a> {
            dir: &'a str,
            name: &'a str,
            size: u64,
        }
        let resp = self
            .http
            .post(self.url("/api/files/upload-init"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { dir, name, size })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn upload_commit(&self, upload_id: &str, sha256: &str) -> Result<FileUploadResp> {
        #[derive(Serialize)]
        struct Body<'a> {
            id: &'a str,
            #[serde(skip_serializing_if = "str::is_empty")]
            sha256: &'a str,
        }
        let resp = self
            .http
            .post(self.url("/api/files/upload-commit"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body {
                id: upload_id,
                sha256,
            })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn upload_abort(&self, upload_id: &str) -> Result<()> {
        let mut url = Url::parse(&self.url("/api/files/upload-abort"))?;
        url.query_pairs_mut().append_pair("id", upload_id);
        let resp = self
            .http
            .delete(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn request_p2p_ticket(
        &self,
        direction: &str,
        path: &str,
        upload_id: &str,
    ) -> Result<P2PTicketResp> {
        #[derive(Serialize)]
        struct Body<'a> {
            direction: &'a str,
            path: &'a str,
            #[serde(skip_serializing_if = "str::is_empty")]
            upload_id: &'a str,
        }
        let resp = self
            .http
            .post(self.url("/api/files/p2p-ticket"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body {
                direction,
                path,
                upload_id,
            })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn list_dirs(&self, host: &str, path: &str) -> Result<FolderListing> {
        let mut url = Url::parse(&self.url("/api/dirs"))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("host", if host.is_empty() { "local" } else { host });
            if !path.is_empty() {
                q.append_pair("path", path);
            }
        }
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn system_stats(&self) -> Result<SystemStats> {
        let resp = self
            .http
            .get(self.url("/api/system/stats"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn list_grants(&self) -> Result<Vec<GrantView>> {
        let resp = self
            .http
            .get(self.url("/api/admin/grants"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn create_grant(&self, req: &CreateGrantReq) -> Result<GrantView> {
        let resp = self
            .http
            .post(self.url("/api/admin/grants"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(req)
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn update_grant(&self, id: &str, req: &PatchGrantReq) -> Result<GrantView> {
        let resp = self
            .http
            .patch(self.url(&format!("/api/admin/grants/{id}")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(req)
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn toggle_session_share(
        &self,
        session_id: &str,
        grant_id: &str,
        enabled: bool,
        read_only: bool,
    ) -> Result<Vec<SessionShareEntry>> {
        #[derive(Deserialize)]
        struct SharesResp {
            #[serde(default)]
            shares: Vec<SessionShareEntry>,
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/admin/sessions/{session_id}/shares")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&serde_json::json!({
                "grant_id": grant_id,
                "enabled": enabled,
                "read_only": read_only,
            }))
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        let parsed: SharesResp = resp.json().await?;
        Ok(parsed.shares)
    }

    pub async fn set_session_shares(
        &self,
        session_id: &str,
        shares: &[SessionShareEntry],
    ) -> Result<Vec<SessionShareEntry>> {
        #[derive(Deserialize)]
        struct SharesResp {
            #[serde(default)]
            shares: Vec<SessionShareEntry>,
        }
        let resp = self
            .http
            .put(self.url(&format!("/api/admin/sessions/{session_id}/shares")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&serde_json::json!({ "shares": shares }))
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        let parsed: SharesResp = resp.json().await?;
        Ok(parsed.shares)
    }

    pub async fn rotate_grant(&self, id: &str) -> Result<GrantView> {
        let resp = self
            .http
            .post(self.url(&format!("/api/admin/grants/{id}/rotate")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn issue_invite(&self, id: &str) -> Result<GrantView> {
        let resp = self
            .http
            .post(self.url(&format!("/api/admin/grants/{id}/invite")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn revoke_device(&self, id: &str, device_id: &str) -> Result<GrantView> {
        let resp = self
            .http
            .delete(self.url(&format!("/api/admin/grants/{id}/devices/{device_id}")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn list_access_requests(&self) -> Result<AccessRequestsResp> {
        let resp = self
            .http
            .get(self.url("/api/admin/access-requests"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn decide_access_request(&self, id: &str, decision: &str) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            decision: &'a str,
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/admin/access-requests/{id}/decide")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { decision })
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn revoke_grant_path(&self, id: &str, path: &str) -> Result<GrantView> {
        let mut url = Url::parse(&self.url(&format!("/api/admin/grants/{id}/paths")))?;
        url.query_pairs_mut().append_pair("path", path);
        let resp = self
            .http
            .delete(url)
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        Ok(resp.json().await?)
    }

    pub async fn set_protected_paths(&self, paths: &[String]) -> Result<Vec<String>> {
        #[derive(Serialize)]
        struct Body<'a> {
            paths: &'a [String],
        }
        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            protected_paths: Vec<String>,
        }
        let resp = self
            .http
            .put(self.url("/api/admin/protected-paths"))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .json(&Body { paths })
            .send()
            .await?;
        let resp = Self::check_error(resp).await?;
        let parsed: Resp = resp.json().await?;
        Ok(parsed.protected_paths)
    }

    pub async fn kick_grant(&self, id: &str) -> Result<()> {
        let resp = self
            .http
            .post(self.url(&format!("/api/admin/grants/{id}/kick")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    pub async fn delete_grant(&self, id: &str) -> Result<()> {
        let resp = self
            .http
            .delete(self.url(&format!("/api/admin/grants/{id}")))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await?;
        Self::check_error(resp).await?;
        Ok(())
    }

    /// Opens a direct WebSocket stream to `/api/sessions/{id}/stream?v=2&client=desktop&fps=60`.
    /// Keystrokes are sent as binary WS frames (`Message::Binary`), and flow-control
    /// acks are emitted automatically for every received `seq`.
    pub fn spawn_terminal_stream(
        &self,
        rt: &tokio::runtime::Handle,
        session_id: String,
    ) -> (
        mpsc::UnboundedSender<TerminalOutbound>,
        mpsc::UnboundedReceiver<TerminalStreamEvent>,
    ) {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<TerminalOutbound>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<TerminalStreamEvent>();
        let ws_url = self.ws_url(&format!(
            "/api/sessions/{session_id}/stream?v=2&client=desktop&fps=60"
        ));
        let auth = self.auth_header();

        rt.spawn(async move {
            let mut backoff_ms = 500u64;
            let mut pending_input: std::collections::VecDeque<(Instant, Vec<u8>)> =
                std::collections::VecDeque::new();
            const PENDING_INPUT_MAX: usize = 64;
            const PENDING_INPUT_TTL: Duration = Duration::from_secs(6);
            loop {
                let mut req = match ws_url.clone().into_client_request() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = ev_tx.send(TerminalStreamEvent::Disconnected(e.to_string()));
                        return;
                    }
                };
                if let Ok(hv) = HeaderValue::from_str(&auth) {
                    req.headers_mut().insert("Authorization", hv);
                }

                // Bound handshake to 8s and allow instant abort on Retry/Close while preserving
                // user keystrokes typed during brief reconnects.
                let connect_fut = tokio::time::timeout(
                    Duration::from_secs(8),
                    tokio_tungstenite::connect_async_with_config(req, None, true),
                );
                tokio::pin!(connect_fut);
                let connect_res = loop {
                    tokio::select! {
                        res = &mut connect_fut => break Some(res),
                        outbound = out_rx.recv() => {
                            match outbound {
                                Some(TerminalOutbound::Close) | None => break None,
                                Some(TerminalOutbound::RawBytes(bytes)) => {
                                    if pending_input.len() >= PENDING_INPUT_MAX {
                                        pending_input.pop_front();
                                    }
                                    pending_input.push_back((Instant::now(), bytes));
                                }
                                Some(TerminalOutbound::TextJson(_)) => {}
                            }
                        }
                    }
                };
                let Some(connect_res) = connect_res else {
                    return;
                };

                match connect_res {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_ms = 500;
                        let _ = ev_tx.send(TerminalStreamEvent::Connected);
                        let (mut write, mut read) = ws_stream.split();

                        // Replay fresh keystrokes buffered during brief reconnects (<=6s old).
                        let mut replay_err = false;
                        let now_flush = Instant::now();
                        while let Some((ts, bytes)) = pending_input.pop_front() {
                            if now_flush.saturating_duration_since(ts) > PENDING_INPUT_TTL {
                                continue;
                            }
                            if write.send(Message::Binary(bytes.into())).await.is_err() {
                                replay_err = true;
                                break;
                            }
                        }
                        if replay_err {
                            let _ = ev_tx.send(TerminalStreamEvent::Disconnected(
                                "reconnecting".into(),
                            ));
                            continue;
                        }

                        let mut ping_interval = tokio::time::interval_at(
                            tokio::time::Instant::now() + Duration::from_millis(5000),
                            Duration::from_millis(5000),
                        );
                        let mut ping_nonce: u64 = 0;
                        let mut pending_ping: Option<(String, Instant)> = None;
                        let mut missed_pongs: u8 = 0;
                        let mut saw_first_frame = false;
                        let mut should_stop = false;
                        let mut disconnect_reason = "reconnecting".to_string();

                        loop {
                            tokio::select! {
                                biased;
                                outbound = out_rx.recv() => {
                                    match outbound {
                                        Some(TerminalOutbound::RawBytes(bytes)) => {
                                            // Chunk large pastes into <=16 KiB frames (preserving UTF-8 codepoints)
                                            // so we never trip legacy 128 KiB server/PTY read limits or stall pongs.
                                            const CHUNK: usize = 16 * 1024;
                                            let mut send_err = false;
                                            let chunks = split_ws_raw_chunks(&bytes, CHUNK);
                                            let multi = chunks.len() > 1;
                                            for (idx, chunk) in chunks.into_iter().enumerate() {
                                                if write.send(Message::Binary(chunk.to_vec().into())).await.is_err() {
                                                    send_err = true;
                                                    break;
                                                }
                                                if multi && idx + 1 > 0 {
                                                    missed_pongs = 0;
                                                    tokio::time::sleep(Duration::from_millis(3)).await;
                                                }
                                            }
                                            if send_err {
                                                break;
                                            }
                                        }
                                        Some(TerminalOutbound::TextJson(text)) => {
                                            if write.send(Message::Text(text.into())).await.is_err() {
                                                break;
                                            }
                                        }
                                        Some(TerminalOutbound::Close) | None => {
                                            let _ = write.send(Message::Close(None)).await;
                                            should_stop = true;
                                            break;
                                        }
                                    }
                                }
                                _ = ping_interval.tick() => {
                                    if pending_ping.is_some() {
                                        missed_pongs = missed_pongs.saturating_add(1);
                                        // Initial snapshot frames on long-running non-alt-screen sessions can be
                                        // ~1 MB uncompressed; allow up to 60s before Frame #1 arrives so slow links
                                        // don't kill & restart the stream every few seconds.
                                        let max_missed = if saw_first_frame { 3 } else { 12 };
                                        if missed_pongs >= max_missed {
                                            disconnect_reason = "stream unresponsive".into();
                                            break;
                                        }
                                    }
                                    ping_nonce += 1;
                                    let nonce = format!("p{ping_nonce}");
                                    pending_ping = Some((nonce.clone(), Instant::now()));
                                    let payload = format!(r#"{{"type":"ping","text":"{nonce}"}}"#);
                                    if write.send(Message::Text(payload.into())).await.is_err() {
                                        break;
                                    }
                                }
                                incoming = read.next() => {
                                    match incoming {
                                        Some(Ok(Message::Text(txt))) => {
                                            missed_pongs = 0;
                                            if let Ok(frame) = serde_json::from_str::<StreamFrame>(&txt) {
                                                if frame.r#type == "pong" {
                                                    if let Some((ref expected, sent_at)) = pending_ping {
                                                        if *expected == frame.text {
                                                            let ms = sent_at.elapsed().as_millis().min(9999) as u32;
                                                            let _ = ev_tx.send(TerminalStreamEvent::LatencyMs(ms));
                                                            pending_ping = None;
                                                        }
                                                    }
                                                    continue;
                                                }
                                                // Server sends one-way JSON {"type":"ping"} keepalives; replying
                                                // with JSON "pong" fails older servers' input parser, and our
                                                // client 6s ping + WS Pong frames already keep the link alive.
                                                if frame.r#type == "ping" {
                                                    continue;
                                                }
                                                // Omit per-frame acks on healthy streams: servers with maxInFlight=2
                                                // stall 500ms-RTT harnesses (e.g. Claude Code) down to ~4fps once acks start.
                                                saw_first_frame = true;
                                                let exited = frame.exited;
                                                if ev_tx.send(TerminalStreamEvent::Frame(frame)).is_err() {
                                                    should_stop = true;
                                                    break;
                                                }
                                                if exited {
                                                    should_stop = true;
                                                    break;
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Ping(payload))) => {
                                            missed_pongs = 0;
                                            let _ = write.send(Message::Pong(payload)).await;
                                        }
                                        Some(Ok(Message::Pong(_))) => {
                                            missed_pongs = 0;
                                        }
                                        Some(Ok(Message::Close(_))) | None => {
                                            break;
                                        }
                                        Some(Err(e)) => {
                                            disconnect_reason = e.to_string();
                                            break;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }

                        if should_stop {
                            let _ = ev_tx.send(TerminalStreamEvent::Disconnected("closed".into()));
                            return;
                        }
                        if ev_tx
                            .send(TerminalStreamEvent::Disconnected(disconnect_reason))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Ok(Err(e)) => {
                        if ev_tx
                            .send(TerminalStreamEvent::Disconnected(e.to_string()))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(_) => {
                        if ev_tx
                            .send(TerminalStreamEvent::Disconnected(
                                "connection timed out".into(),
                            ))
                            .is_err()
                        {
                            return;
                        }
                    }
                }

                // Backoff before automatic reconnect; abort immediately if tab closed while
                // preserving keystrokes typed during brief reconnects.
                let sleep = tokio::time::sleep(Duration::from_millis(backoff_ms));
                tokio::pin!(sleep);
                loop {
                    tokio::select! {
                        _ = &mut sleep => break,
                        outbound = out_rx.recv() => {
                            match outbound {
                                Some(TerminalOutbound::Close) | None => return,
                                Some(TerminalOutbound::RawBytes(bytes)) => {
                                    if pending_input.len() >= PENDING_INPUT_MAX {
                                        pending_input.pop_front();
                                    }
                                    pending_input.push_back((Instant::now(), bytes));
                                }
                                Some(TerminalOutbound::TextJson(_)) => {}
                            }
                        }
                    }
                }
                backoff_ms = (backoff_ms * 2).min(4000);
            }
        });

        (out_tx, ev_rx)
    }

    /// Spawns a persistent `/api/events` WebSocket listener that pushes session
    /// and grant snapshots with automatic reconnection.
    pub fn spawn_events_stream(
        &self,
        rt: &tokio::runtime::Handle,
    ) -> (
        mpsc::UnboundedSender<()>,
        mpsc::UnboundedReceiver<NodeEvent>,
    ) {
        let (stop_tx, mut stop_rx) = mpsc::unbounded_channel::<()>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<NodeEvent>();
        let ws_url = self.ws_url("/api/events?preview=1");
        let auth = self.auth_header();

        rt.spawn(async move {
            let mut backoff_secs = 1u64;
            loop {
                if stop_rx.try_recv().is_ok() {
                    return;
                }
                let req = ws_url.clone().into_client_request().ok().map(|mut r| {
                    if let Ok(hv) = HeaderValue::from_str(&auth) {
                        r.headers_mut().insert("Authorization", hv);
                    }
                    r
                });
                let Some(req) = req else {
                    let _ = ev_tx.send(NodeEvent::Disconnected("invalid ws url".into()));
                    return;
                };

                match tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio_tungstenite::connect_async_with_config(req, None, true),
                )
                .await
                {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_secs = 1;
                        let _ = ev_tx.send(NodeEvent::Connected);
                        let (mut write, mut read) = ws_stream.split();
                        // Active liveness watchdog: server pings every 10-15s and answers client Pings,
                        // so 25s of total silence guarantees a dead/half-open NAT/Wi-Fi socket.
                        let mut last_rx = Instant::now();
                        let mut ping_iv = tokio::time::interval_at(
                            tokio::time::Instant::now() + Duration::from_secs(10),
                            Duration::from_secs(10),
                        );
                        ping_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        loop {
                            tokio::select! {
                                _ = stop_rx.recv() => {
                                    let _ = tokio::time::timeout(Duration::from_secs(2), write.send(Message::Close(None))).await;
                                    return;
                                }
                                _ = ping_iv.tick() => {
                                    if last_rx.elapsed() >= Duration::from_secs(25) {
                                        break;
                                    }
                                    if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Ping(b"srv-ev".to_vec().into())))
                                        .await
                                        .map_or(true, |r| r.is_err())
                                    {
                                        break;
                                    }
                                }
                                msg = read.next() => {
                                    match msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            last_rx = Instant::now();
                                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                                                match val.get("type").and_then(|v| v.as_str()) {
                                                    Some("sessions") => {
                                                        if let Some(arr) = val.get("sessions") {
                                                            if let Ok(list) = serde_json::from_value::<Vec<SessionInfo>>(arr.clone()) {
                                                                if ev_tx.send(NodeEvent::Sessions(list)).is_err() {
                                                                    return;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    Some("grants") => {
                                                        if let Some(arr) = val.get("grants") {
                                                            if let Ok(list) = serde_json::from_value::<Vec<GrantView>>(arr.clone()) {
                                                                if ev_tx.send(NodeEvent::Grants(list)).is_err() {
                                                                    return;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    Some("access_requests") => {
                                                        let requests = val
                                                            .get("requests")
                                                            .and_then(|v| serde_json::from_value::<Vec<AccessRequest>>(v.clone()).ok())
                                                            .unwrap_or_default();
                                                        let protected_paths = val
                                                            .get("protected_paths")
                                                            .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                                                            .unwrap_or_default();
                                                        if ev_tx
                                                            .send(NodeEvent::AccessRequests {
                                                                requests,
                                                                protected_paths,
                                                            })
                                                            .is_err()
                                                        {
                                                            return;
                                                        }
                                                    }
                                                    Some("my_access_requests") => {
                                                        let requests = val
                                                            .get("requests")
                                                            .and_then(|v| serde_json::from_value::<Vec<AccessRequest>>(v.clone()).ok())
                                                            .unwrap_or_default();
                                                        if ev_tx.send(NodeEvent::MyAccessRequests(requests)).is_err() {
                                                            return;
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Ping(p))) => {
                                            last_rx = Instant::now();
                                            if ev_tx.send(NodeEvent::Heartbeat).is_err() {
                                                return;
                                            }
                                            if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Pong(p)))
                                                .await
                                                .map_or(true, |r| r.is_err())
                                            {
                                                break;
                                            }
                                        }
                                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                                            last_rx = Instant::now();
                                            if ev_tx.send(NodeEvent::Heartbeat).is_err() {
                                                return;
                                            }
                                        }
                                        Some(Ok(Message::Close(_))) | None => break,
                                        Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        let _ = ev_tx.send(NodeEvent::Disconnected("reconnecting".into()));
                    }
                    Ok(Err(e)) => {
                        let _ = ev_tx.send(NodeEvent::Disconnected(e.to_string()));
                    }
                    Err(_) => {
                        let _ = ev_tx.send(NodeEvent::Disconnected("events handshake timed out".into()));
                    }
                }

                tokio::select! {
                    _ = stop_rx.recv() => return,
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                }
                backoff_secs = (backoff_secs * 2).min(8);
            }
        });

        (stop_tx, ev_rx)
    }

    /// Spawns a persistent `/api/browser/stream` WebSocket for live interactive CDP
    /// Chrome screencast + mouse/keyboard/navigation forwarding.
    pub fn spawn_browser_stream(
        &self,
        rt: &tokio::runtime::Handle,
        width: i32,
        height: i32,
        initial_url: Option<String>,
    ) -> (
        mpsc::UnboundedSender<BrowserOutbound>,
        mpsc::UnboundedReceiver<BrowserStreamEvent>,
    ) {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<BrowserOutbound>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<BrowserStreamEvent>();
        let mut ws_url = match Url::parse(&self.ws_url("/api/browser/stream")) {
            Ok(u) => u,
            Err(e) => {
                let _ = ev_tx.send(BrowserStreamEvent::Disconnected(e.to_string()));
                return (out_tx, ev_rx);
            }
        };
        {
            let mut qp = ws_url.query_pairs_mut();
            qp.append_pair("w", &width.clamp(320, 2560).to_string());
            qp.append_pair("h", &height.clamp(240, 1600).to_string());
            if let Some(ref u) = initial_url {
                let t = u.trim();
                if !t.is_empty() {
                    qp.append_pair("url", t);
                }
            }
        }
        let ws_url_str = ws_url.to_string();
        let auth = self.auth_header();

        rt.spawn(async move {
            let mut backoff_ms = 500u64;
            let mut first_connect = true;
            loop {
                let url_for_conn = if first_connect {
                    ws_url_str.clone()
                } else {
                    // Do not re-navigate on automatic reconnects.
                    let mut u = Url::parse(&ws_url_str).unwrap_or_else(|_| ws_url.clone());
                    let pairs: Vec<(String, String)> = u
                        .query_pairs()
                        .filter(|(k, _)| k != "url")
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    u.query_pairs_mut().clear().extend_pairs(pairs);
                    u.to_string()
                };
                let req = url_for_conn.into_client_request().ok().map(|mut r| {
                    if let Ok(hv) = HeaderValue::from_str(&auth) {
                        r.headers_mut().insert("Authorization", hv);
                    }
                    r
                });
                let Some(req) = req else {
                    let _ = ev_tx.send(BrowserStreamEvent::Disconnected("invalid ws url".into()));
                    return;
                };

                match tokio::time::timeout(
                    Duration::from_secs(12),
                    tokio_tungstenite::connect_async_with_config(req, None, true),
                )
                .await
                {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_ms = 500;
                        first_connect = false;
                        if ev_tx.send(BrowserStreamEvent::Connected).is_err() {
                            return;
                        }
                        let (mut write, mut read) = ws_stream.split();
                        let mut last_rx = Instant::now();
                        let mut ping_iv = tokio::time::interval_at(
                            tokio::time::Instant::now() + Duration::from_secs(15),
                            Duration::from_secs(15),
                        );
                        ping_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        loop {
                            tokio::select! {
                                outbound = out_rx.recv() => {
                                    match outbound {
                                        Some(BrowserOutbound::Close) | None => {
                                            let _ = tokio::time::timeout(Duration::from_secs(2), write.send(Message::Close(None))).await;
                                            return;
                                        }
                                        Some(BrowserOutbound::Json(payload)) => {
                                            if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Text(payload.into())))
                                                .await
                                                .map_or(true, |r| r.is_err())
                                            {
                                                break;
                                            }
                                        }
                                    }
                                }
                                _ = ping_iv.tick() => {
                                    if last_rx.elapsed() >= Duration::from_secs(40) {
                                        break;
                                    }
                                    if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Ping(b"srv-br".to_vec().into())))
                                        .await
                                        .map_or(true, |r| r.is_err())
                                    {
                                        break;
                                    }
                                    if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Text(r#"{"type":"ping"}"#.into())))
                                        .await
                                        .map_or(true, |r| r.is_err())
                                    {
                                        break;
                                    }
                                }
                                incoming = read.next() => {
                                    match incoming {
                                        Some(Ok(Message::Binary(bin))) => {
                                            last_rx = Instant::now();
                                            if bin.len() > 1 && bin[0] == 1 {
                                                if ev_tx.send(BrowserStreamEvent::Frame(bin[1..].to_vec())).is_err() {
                                                    return;
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Text(txt))) => {
                                            last_rx = Instant::now();
                                            if let Ok(st) = serde_json::from_str::<BrowserStateEvent>(&txt) {
                                                if st.kind == "state" {
                                                    if ev_tx.send(BrowserStreamEvent::State(st)).is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Ping(p))) => {
                                            last_rx = Instant::now();
                                            if tokio::time::timeout(Duration::from_secs(5), write.send(Message::Pong(p)))
                                                .await
                                                .map_or(true, |r| r.is_err())
                                            {
                                                break;
                                            }
                                        }
                                        Some(Ok(Message::Pong(_))) => {
                                            last_rx = Instant::now();
                                        }
                                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        if ev_tx
                            .send(BrowserStreamEvent::Disconnected("reconnecting".into()))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Ok(Err(e)) => {
                        if ev_tx
                            .send(BrowserStreamEvent::Disconnected(e.to_string()))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(_) => {
                        if ev_tx
                            .send(BrowserStreamEvent::Disconnected("connection timed out".into()))
                            .is_err()
                        {
                            return;
                        }
                    }
                }

                let sleep = tokio::time::sleep(Duration::from_millis(backoff_ms));
                tokio::pin!(sleep);
                loop {
                    tokio::select! {
                        _ = &mut sleep => break,
                        outbound = out_rx.recv() => {
                            if matches!(outbound, Some(BrowserOutbound::Close) | None) {
                                return;
                            }
                        }
                    }
                }
                backoff_ms = (backoff_ms * 2).min(4000);
            }
        });

        (out_tx, ev_rx)
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct BrowserTab {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub active: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct BrowserStateEvent {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub tabs: Vec<BrowserTab>,
    #[serde(default)]
    pub active_tab_id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone)]
pub enum BrowserOutbound {
    Json(String),
    Close,
}

#[derive(Debug)]
pub enum BrowserStreamEvent {
    Connected,
    State(BrowserStateEvent),
    Frame(Vec<u8>),
    Disconnected(String),
}

pub fn find_srv_binary() -> PathBuf {
    let exe_name = if cfg!(windows) { "srv.exe" } else { "srv" };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        for sub in ["SRV", "srv"] {
            let cand = PathBuf::from(&local).join(sub).join("srv.exe");
            if cand.is_file() {
                return cand;
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let local_bin = PathBuf::from(home).join(".local/bin").join(exe_name);
        if local_bin.is_file() {
            return local_bin;
        }
    }
    PathBuf::from(exe_name)
}

#[derive(Debug, Clone)]
pub enum OnboardOutput {
    Line(String),
    Finished(Result<(), String>),
}

#[allow(dead_code)]
fn redact_invite_url(url: &str) -> String {
    if let Some(idx) = url.find(['?', '#']) {
        format!("{}?key=***", &url[..idx])
    } else {
        url.to_string()
    }
}

fn spawn_srv_cli(
    rt: &tokio::runtime::Handle,
    args: Vec<String>,
    display_args: Vec<String>,
    subcmd_label: &'static str,
) -> mpsc::UnboundedReceiver<OnboardOutput> {
    let (tx, rx) = mpsc::unbounded_channel();
    rt.spawn(async move {
        let bin = find_srv_binary();
        let _ = tx.send(OnboardOutput::Line(format!(
            "$ {} {}",
            bin.display(),
            display_args.join(" ")
        )));

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(OnboardOutput::Finished(Err(format!(
                    "failed to launch {}: {e}",
                    bin.display()
                ))));
                return;
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let tx_out = tx.clone();
        let out_task = tokio::spawn(async move {
            if let Some(s) = stdout {
                let mut lines = BufReader::new(s).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_out.send(OnboardOutput::Line(line));
                }
            }
        });
        let tx_err = tx.clone();
        let err_task = tokio::spawn(async move {
            if let Some(s) = stderr {
                let mut lines = BufReader::new(s).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_err.send(OnboardOutput::Line(line));
                }
            }
        });

        let status = child.wait().await;
        let _ = out_task.await;
        let _ = err_task.await;

        match status {
            Ok(st) if st.success() => {
                let _ = tx.send(OnboardOutput::Finished(Ok(())));
            }
            Ok(st) => {
                let _ = tx.send(OnboardOutput::Finished(Err(format!(
                    "srv {subcmd_label} exited with status {}",
                    st.code().unwrap_or(-1)
                ))));
            }
            Err(e) => {
                let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
            }
        }
    });
    rx
}

/// Invokes the local `srv add-server` CLI cleanly without duplicating Go onboarding logic.
pub fn spawn_add_server(
    rt: &tokio::runtime::Handle,
    target: String,
    alias: String,
    domain: String,
    mode: String,
) -> mpsc::UnboundedReceiver<OnboardOutput> {
    let mut args = vec!["add-server".to_string()];
    if !alias.trim().is_empty() {
        args.push("--alias".into());
        args.push(alias.trim().into());
    }
    if !domain.trim().is_empty() {
        args.push("--domain".into());
        args.push(domain.trim().into());
    }
    if !mode.trim().is_empty() {
        args.push("--mode".into());
        args.push(mode.trim().into());
    }
    args.push(target.trim().into());
    let display = args.clone();
    spawn_srv_cli(rt, args, display, "add-server")
}

#[derive(Debug, Clone)]
struct ParsedJoinTarget {
    base_url: String,
    invite_code: Option<String>,
    token: Option<String>,
    default_alias: String,
}

fn derive_join_alias(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return "node".into();
    }
    let candidate = if trimmed.parse::<std::net::IpAddr>().is_ok() {
        trimmed
    } else {
        trimmed.split('.').next().filter(|s| !s.is_empty()).unwrap_or(trimmed)
    };
    let clean: String = candidate
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let alias = clean.trim_start_matches(['_', '.', '-']);
    if alias.is_empty() {
        "node".into()
    } else {
        alias.chars().take(64).collect()
    }
}

fn parse_join_target(raw: &str) -> Result<ParsedJoinTarget> {
    let trimmed = raw.trim().trim_matches(|c| matches!(c, '\'' | '"'));
    let u = Url::parse(trimmed).map_err(|_| {
        anyhow!("expected invite link like https://host/join/CODE, srv://join?host=...&code=CODE, or https://host/?key=TOKEN")
    })?;
    if u.scheme().eq_ignore_ascii_case("srv") {
        let mut host = String::new();
        let mut code = String::new();
        let mut key = String::new();
        for (k, v) in u.query_pairs() {
            match k.as_ref() {
                "host" => host = v.trim().to_string(),
                "code" => code = v.trim().to_string(),
                "key" | "token" => key = v.trim().to_string(),
                _ => {}
            }
        }
        if host.is_empty() {
            return Err(anyhow!("srv://join link is missing host="));
        }
        let (scheme, bare_host) = if let Some(rest) = host.strip_prefix("http://") {
            ("http", rest.trim_end_matches('/'))
        } else if let Some(rest) = host.strip_prefix("https://") {
            ("https", rest.trim_end_matches('/'))
        } else {
            ("https", host.trim_end_matches('/'))
        };
        if code.is_empty() && key.is_empty() {
            return Err(anyhow!("srv://join link is missing code="));
        }
        let host_only = bare_host.split(':').next().unwrap_or(bare_host);
        return Ok(ParsedJoinTarget {
            base_url: format!("{scheme}://{bare_host}"),
            invite_code: (!code.is_empty()).then_some(code),
            token: (!key.is_empty()).then_some(key),
            default_alias: derive_join_alias(host_only),
        });
    }

    if u.scheme() != "https" && u.scheme() != "http" {
        return Err(anyhow!("unsupported link scheme"));
    }
    let host_str = u.host_str().ok_or_else(|| anyhow!("missing host in invite URL"))?;
    let base_url = match u.port() {
        Some(port) => format!("{}://{}:{}", u.scheme(), host_str, port),
        None => format!("{}://{}", u.scheme(), host_str),
    };
    let default_alias = derive_join_alias(host_str);

    let trimmed_path = u.path().trim_matches('/');
    if let Some(code) = trimmed_path.strip_prefix("join/") {
        let code = code.trim();
        if !code.is_empty() && !code.contains('/') {
            return Ok(ParsedJoinTarget {
                base_url,
                invite_code: Some(code.to_string()),
                token: None,
                default_alias,
            });
        }
    }
    for (k, v) in u.query_pairs() {
        if trimmed_path == "join" && k == "code" && !v.trim().is_empty() {
            return Ok(ParsedJoinTarget {
                base_url,
                invite_code: Some(v.trim().to_string()),
                token: None,
                default_alias,
            });
        }
        if (k == "key" || k == "token") && !v.trim().is_empty() {
            return Ok(ParsedJoinTarget {
                base_url,
                invite_code: None,
                token: Some(v.trim().to_string()),
                default_alias,
            });
        }
    }
    if let Some(frag) = u.fragment() {
        for pair in frag.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if (k == "join" || k == "key") && !v.trim().is_empty() {
                    return Ok(ParsedJoinTarget {
                        base_url,
                        invite_code: None,
                        token: Some(v.trim().to_string()),
                        default_alias,
                    });
                }
            }
        }
    }
    Err(anyhow!("invite link is missing /join/<CODE> or ?key=<token>"))
}

fn default_desktop_device_name() -> String {
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    match host {
        Some(h) => format!("{h} · {os}"),
        None => format!("SRV Desktop · {os}"),
    }
}

/// Joins an SRV server directly via HTTP (supporting one-time `/join/<CODE>`, `srv://join?...`,
/// and legacy `?key=<token>` links) without requiring an external `srv` CLI installation.
pub fn spawn_join_server(
    rt: &tokio::runtime::Handle,
    url: String,
    alias: String,
) -> mpsc::UnboundedReceiver<OnboardOutput> {
    let (tx, rx) = mpsc::unbounded_channel();
    rt.spawn(async move {
        let target = match parse_join_target(&url) {
            Ok(t) => t,
            Err(e) => {
                let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
                return;
            }
        };
        let eff_alias = if alias.trim().is_empty() {
            target.default_alias.clone()
        } else {
            alias.trim().to_string()
        };
        let http = match reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
                return;
            }
        };

        let token = if let Some(code) = target.invite_code {
            let _ = tx.send(OnboardOutput::Line(format!(
                "Claiming one-time invite on {}...",
                target.base_url
            )));
            #[derive(Serialize)]
            struct ClaimReq {
                code: String,
                channel: &'static str,
                device_name: String,
            }
            #[derive(Deserialize)]
            struct ClaimResp {
                token: String,
                #[serde(default)]
                role: String,
            }
            let claim_url = format!("{}/api/invite/claim", target.base_url.trim_end_matches('/'));
            let resp = match http
                .post(&claim_url)
                .json(&ClaimReq {
                    code,
                    channel: "desktop",
                    device_name: default_desktop_device_name(),
                })
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(OnboardOutput::Finished(Err(format!(
                        "Could not reach {}: {e}",
                        target.base_url
                    ))));
                    return;
                }
            };
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                let msg = if body.trim().is_empty() {
                    format!("Invite claim failed ({status})")
                } else {
                    body.trim().to_string()
                };
                let _ = tx.send(OnboardOutput::Finished(Err(msg)));
                return;
            }
            match resp.json::<ClaimResp>().await {
                Ok(claimed) if !claimed.token.is_empty() => {
                    if !claimed.role.is_empty() {
                        let _ = tx.send(OnboardOutput::Line(format!(
                            "Device authorized (role: {})",
                            claimed.role
                        )));
                    }
                    claimed.token
                }
                Ok(_) => {
                    let _ = tx.send(OnboardOutput::Finished(Err(
                        "Server returned empty device token".into(),
                    )));
                    return;
                }
                Err(e) => {
                    let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
                    return;
                }
            }
        } else if let Some(tok) = target.token {
            tok
        } else {
            let _ = tx.send(OnboardOutput::Finished(Err(
                "Missing invite code or access token".into(),
            )));
            return;
        };

        let server = Server {
            host: eff_alias.clone(),
            url: target.base_url.clone(),
            token: token.clone(),
            ..Default::default()
        };
        let cfg_path = crate::config::default_path();
        let mut cfg = match crate::config::load_or_empty(&cfg_path) {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
                return;
            }
        };
        if let Some(existing) = cfg.servers.iter_mut().find(|s| s.host == eff_alias) {
            existing.url = target.base_url.clone();
            existing.token = token.clone();
        } else {
            cfg.servers.push(server.clone());
        }
        // Persist the claimed device token immediately so a transient post-claim catalog timeout
        // never discards an already-authorized desktop credential.
        if let Err(e) = crate::config::save_atomic(&cfg_path, &cfg) {
            let _ = tx.send(OnboardOutput::Finished(Err(e.to_string())));
            return;
        }

        let _ = tx.send(OnboardOutput::Line(format!(
            "Verifying connection to {}...",
            target.base_url
        )));
        if let Ok(client) = NodeClient::new(&server) {
            if let Err(e) = client.catalog().await {
                let _ = tx.send(OnboardOutput::Line(format!(
                    "Saved credentials; initial check warned: {e}"
                )));
            }
        }
        let _ = tx.send(OnboardOutput::Line(format!(
            "Connected: {eff_alias} ({})",
            target.base_url
        )));
        let _ = tx.send(OnboardOutput::Finished(Ok(())));
    });
    rx
}

/// Splits raw terminal byte payloads into safe WebSocket binary chunks (preserving UTF-8 boundaries)
/// so huge clipboard pastes never exceed server read limits or drop the terminal stream.
pub(crate) fn split_ws_raw_chunks(bytes: &[u8], max_chunk: usize) -> Vec<&[u8]> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let cap = max_chunk.max(64);
    if bytes.len() <= cap {
        return vec![bytes];
    }
    let mut out = Vec::with_capacity((bytes.len() + cap - 1) / cap);
    let mut start = 0usize;
    while start < bytes.len() {
        let mut end = (start + cap).min(bytes.len());
        // Step back up to 3 bytes to avoid splitting a multi-byte UTF-8 sequence when possible.
        if end < bytes.len() {
            let mut back = 0usize;
            while end > start + 1 && back < 3 && (bytes[end] & 0b1100_0000) == 0b1000_0000 {
                end -= 1;
                back += 1;
            }
        }
        out.push(&bytes[start..end]);
        start = end;
    }
    out
}

#[cfg(test)]
mod ws_chunk_tests {
    use super::{split_ws_raw_chunks, SessionInfo};

    #[test]
    fn session_info_handles_null_optional_fields() {
        let raw = r#"{
            "id": "abc123",
            "host": null,
            "dir": "/root/parserx-work",
            "agent": "agy",
            "name": "closing-core-v4",
            "worker": null,
            "preview": null,
            "revision": null,
            "exited": false
        }"#;
        let info: SessionInfo = serde_json::from_str(raw).expect("null optional fields must deserialize");
        assert_eq!(info.id, "abc123");
        assert_eq!(info.name, "closing-core-v4");
        assert!(info.worker.is_empty());
        assert!(info.preview.is_empty());
    }

    #[test]
    fn chunks_large_utf8_paste_without_splitting_codepoints() {
        let s = "привет мир! ".repeat(4000); // ~76 KB UTF-8 Cyrillic
        let chunks = split_ws_raw_chunks(s.as_bytes(), 16 * 1024);
        assert!(chunks.len() >= 4);
        let mut rebuilt = Vec::new();
        for c in chunks {
            assert!(c.len() <= 16 * 1024);
            assert!(std::str::from_utf8(c).is_ok(), "split mid-UTF-8 char");
            rebuilt.extend_from_slice(c);
        }
        assert_eq!(rebuilt, s.as_bytes());
    }

    #[test]
    fn parses_one_time_join_deep_link_and_legacy_urls() {
        let t1 = super::parse_join_target("https://srv.example.com/join/7K9P-M4R2").unwrap();
        assert_eq!(t1.base_url, "https://srv.example.com");
        assert_eq!(t1.invite_code.as_deref(), Some("7K9P-M4R2"));
        assert_eq!(t1.token, None);

        let t2 = super::parse_join_target("srv://join?host=srv.example.com&code=7K9P-M4R2").unwrap();
        assert_eq!(t2.base_url, "https://srv.example.com");
        assert_eq!(t2.invite_code.as_deref(), Some("7K9P-M4R2"));
        assert_eq!(t2.default_alias, "srv");

        let t3 = super::parse_join_target("https://node.test/?key=legacytok123").unwrap();
        assert_eq!(t3.base_url, "https://node.test");
        assert_eq!(t3.invite_code, None);
        assert_eq!(t3.token.as_deref(), Some("legacytok123"));
    }
}
