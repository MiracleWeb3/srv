//! Ultra-low-RAM Pure-Rust Async HTTP/1+HTTP/2 & Unix-Socket Gateway (`srv-rs gateway`).
//!
//! Drop-in wire-compatible Rust replacement for Go `srv-public` (`~3-4 MiB` RSS vs `17.7 MiB` in Go!):
//! - Zero-allocation RCU-snapshot token & HMAC cookie authentication.
//! - Loads Go's `web.yaml` + `grants.json` + `grant_sessions.json` directly with zero migration.
//! - Compile-time embedded Web UI assets (`web_assets`) with lazy gzip + ETag `304 Not Modified`.
//! - Access Management v2 endpoints (`/join/<CODE>`, `/api/invite/*`, `/api/admin/grants*` incl. PATCH/rotate/qr.svg/invite/devices).
//! - Strict owner-session privacy for `full_access` grants (`grant_sessions.json`).
//! - Transparent Unix-domain-socket HTTP & WebSocket (`101 Upgrade`) reverse proxying to
//!   `srv-personal` / `srv-web` / `srv-browser` / `srv-worker@*` + TTL `SessionRouteCache`.

use crate::grants::{
    ct_eq_bytes, now_unix, random_hex, sha256_bytes, valid_device_id, valid_worker_id, Grant,
    GrantDeviceView, GrantStore, DEFAULT_INVITE_TTL_SECS,
};
use crate::path_guard::{PathGrant, PathGuardStore};
use crate::proc_stats::read_system_stats_cached;
use crate::provision::AdminClient;
use crate::unix_proxy::{proxy_unix_request, unix_json_call, unix_raw_call, SessionRouteCache};
use crate::web_assets::serve_asset;
use crate::ws_frame::{
    build_ws_upgrade_response, read_ws_frame, write_ws_close, write_ws_pong, write_ws_text,
    WsMessage,
};
use anyhow::Result;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use bytes::Bytes;
use hmac::{Hmac, Mac};
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;

type HmacSha256 = Hmac<Sha256>;
pub type RespBody = Full<Bytes>;

/// Direct YAML-compatible layout of Go's `web.yaml` (`internal/web/setup.go`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebSettings {
    #[serde(default)]
    pub domain_entry: bool,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub team_key: String,
    #[serde(default)]
    pub signing_secret: String,
    #[serde(default)]
    pub listen: String,
}

impl WebSettings {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_yaml::from_str(&raw)?)
    }
}

#[derive(Clone, Default)]
pub struct GatewayConfig {
    pub domain: String,
    pub path_prefix: String,
    pub domain_entry: bool,
    pub owner_key: String,
    pub team_key: String,
    pub signing_secret: String,
    pub owner_upstream: Option<PathBuf>,
    pub team_upstream: Option<PathBuf>,
    pub browser_upstream: Option<PathBuf>,
    pub admin_upstream: Option<PathBuf>,
    pub grant_sessions_path: Option<PathBuf>,
}

impl GatewayConfig {
    pub fn from_web_settings(
        s: WebSettings,
        owner_upstream: Option<PathBuf>,
        team_upstream: Option<PathBuf>,
        browser_upstream: Option<PathBuf>,
        admin_upstream: Option<PathBuf>,
        grant_sessions_path: Option<PathBuf>,
    ) -> Self {
        Self {
            domain: s.domain,
            path_prefix: s.path,
            domain_entry: s.domain_entry,
            owner_key: s.key,
            team_key: s.team_key,
            signing_secret: s.signing_secret,
            owner_upstream,
            team_upstream,
            browser_upstream,
            admin_upstream,
            grant_sessions_path,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionShareEntry {
    pub grant_id: String,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAccess {
    Owner,
    Shared { read_only: bool },
}

pub struct GatewayState {
    pub cfg: GatewayConfig,
    pub owner_key_hash: [u8; 32],
    pub team_key_hash: Option<[u8; 32]>,
    pub grants: Arc<GrantStore>,
    pub path_guard: Arc<PathGuardStore>,
    pub admin: Option<AdminClient>,
    pub grant_sessions: RwLock<HashMap<String, String>>,
    pub session_shares_path: Option<PathBuf>,
    pub session_shares: RwLock<HashMap<String, Vec<SessionShareEntry>>>,
    pub route_cache: SessionRouteCache,
    pub events_notify: tokio::sync::Notify,
}

#[derive(Debug, Clone)]
pub enum Viewer {
    RootOwner {
        channel: &'static str,
    },
    FullAccessGrant {
        grant_id: String,
        device_id: Option<String>,
        channel: &'static str,
    },
    IsolatedGrant {
        grant_id: String,
        device_id: Option<String>,
        channel: &'static str,
    },
}

impl Viewer {
    #[inline]
    pub fn is_root_admin(&self) -> bool {
        matches!(self, Viewer::RootOwner { .. })
    }
    #[inline]
    pub fn is_owner_level(&self) -> bool {
        matches!(self, Viewer::RootOwner { .. } | Viewer::FullAccessGrant { .. })
    }
    #[inline]
    pub fn grant_id(&self) -> Option<&str> {
        match self {
            Viewer::RootOwner { .. } => None,
            Viewer::FullAccessGrant { grant_id, .. } | Viewer::IsolatedGrant { grant_id, .. } => {
                Some(grant_id.as_str())
            }
        }
    }
    #[inline]
    pub fn role_str(&self) -> &'static str {
        if self.is_owner_level() {
            "owner"
        } else {
            "team"
        }
    }
}

impl GatewayState {
    pub fn new(cfg: GatewayConfig, grants: Arc<GrantStore>) -> Arc<Self> {
        let owner_key_hash = sha256_bytes(cfg.owner_key.as_bytes());
        let team_key_hash = if cfg.team_key.is_empty() {
            None
        } else {
            Some(sha256_bytes(cfg.team_key.as_bytes()))
        };
        let mut loaded_sessions = HashMap::new();
        if let Some(p) = &cfg.grant_sessions_path {
            if let Ok(raw) = std::fs::read(p) {
                if let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(&raw) {
                    loaded_sessions = map;
                }
            }
        }
        let session_shares_path = cfg
            .grant_sessions_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("session_shares.json")));
        let mut loaded_shares: HashMap<String, Vec<SessionShareEntry>> = HashMap::new();
        if let Some(p) = &session_shares_path {
            if let Ok(raw) = std::fs::read(p) {
                if let Ok(map) =
                    serde_json::from_slice::<HashMap<String, Vec<SessionShareEntry>>>(&raw)
                {
                    loaded_shares = map;
                }
            }
        }
        let access_req_path = cfg
            .grant_sessions_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("access_requests.json")));
        let path_guard = Arc::new(PathGuardStore::open(access_req_path));
        let admin = cfg.admin_upstream.clone().map(AdminClient::new);
        Arc::new(Self {
            cfg,
            owner_key_hash,
            team_key_hash,
            grants,
            path_guard,
            admin,
            grant_sessions: RwLock::new(loaded_sessions),
            session_shares_path,
            session_shares: RwLock::new(loaded_shares),
            route_cache: SessionRouteCache::new(Duration::from_secs(30)),
            events_notify: tokio::sync::Notify::new(),
        })
    }

    pub fn notify_events(&self) {
        self.events_notify.notify_waiters();
    }

    pub fn is_viewer_still_valid(&self, viewer: &Viewer) -> bool {
        match viewer {
            Viewer::RootOwner { .. } => true,
            Viewer::FullAccessGrant {
                grant_id,
                device_id,
                channel,
            }
            | Viewer::IsolatedGrant {
                grant_id,
                device_id,
                channel,
            } => {
                let snap = self.grants.snapshot();
                let Some(gr) = snap.get(grant_id) else {
                    return false;
                };
                let now = now_unix();
                if !gr.is_active(now) {
                    return false;
                }
                if *channel == "desktop" && !gr.allow_desktop {
                    return false;
                }
                if *channel == "web" && !gr.allow_web {
                    return false;
                }
                if let Some(dev_id) = device_id {
                    if !gr.devices.iter().any(|d| d.id == *dev_id) {
                        return false;
                    }
                }
                true
            }
        }
    }

    async fn collect_sessions_json(&self, viewer: &Viewer, preview: bool) -> Vec<serde_json::Value> {
        let Some(upstream) = self.primary_upstream_for(viewer, "sessions") else {
            return Vec::new();
        };
        let uri = if preview {
            "/api/sessions?preview=1"
        } else {
            "/api/sessions"
        };
        let hdrs = [
            ("X-Srv-Role", viewer.role_str()),
            (
                "X-Srv-Viewer",
                if viewer.is_owner_level() {
                    ""
                } else {
                    viewer.grant_id().unwrap_or("")
                },
            ),
        ];
        let Ok((st, Some(mut rows))) = unix_json_call::<Vec<serde_json::Value>>(
            &upstream,
            Method::GET,
            uri,
            &hdrs,
            None,
            Duration::from_secs(2),
        )
        .await
        else {
            return Vec::new();
        };
        if !st.is_success() {
            return Vec::new();
        }
        if viewer.is_owner_level() {
            self.sync_upstream_session_owners(&rows);
        }
        match viewer {
            Viewer::FullAccessGrant { grant_id, .. } => {
                self.filter_sessions_for_full_grant(grant_id, rows)
            }
            Viewer::RootOwner { .. } => {
                self.annotate_root_worker_field(&mut rows);
                rows
            }
            Viewer::IsolatedGrant { grant_id, .. } => {
                self.merge_shared_owner_sessions_for_isolated(grant_id, rows, preview)
                    .await
            }
        }
    }

    fn filter_sessions_for_full_grant(
        &self,
        grant_id: &str,
        rows: Vec<serde_json::Value>,
    ) -> Vec<serde_json::Value> {
        rows.into_iter()
            .filter_map(|mut r| {
                let sid = r.get("id").and_then(|v| v.as_str())?;
                let access = self.grant_session_access(grant_id, sid)?;
                strip_worker_field(&mut r);
                if let SessionAccess::Shared { read_only } = access {
                    if let Some(obj) = r.as_object_mut() {
                        obj.insert("shared".into(), serde_json::json!(true));
                        if read_only {
                            obj.insert("read_only".into(), serde_json::json!(true));
                        }
                    }
                }
                Some(r)
            })
            .collect()
    }

    async fn merge_shared_owner_sessions_for_isolated(
        &self,
        grant_id: &str,
        mut own_rows: Vec<serde_json::Value>,
        preview: bool,
    ) -> Vec<serde_json::Value> {
        let shared_map = self.shared_session_ids_for_grant(grant_id);
        if shared_map.is_empty() {
            return own_rows;
        }
        let Some(owner_up) = &self.cfg.owner_upstream else {
            return own_rows;
        };
        let uri = if preview {
            "/api/sessions?preview=1"
        } else {
            "/api/sessions"
        };
        let Ok((st, Some(owner_rows))) = unix_json_call::<Vec<serde_json::Value>>(
            owner_up,
            Method::GET,
            uri,
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(2),
        )
        .await
        else {
            return own_rows;
        };
        if !st.is_success() {
            return own_rows;
        }
        let grant_ro = self
            .grants
            .snapshot()
            .get(grant_id)
            .map(|g| g.read_only)
            .unwrap_or(false);
        let mut seen: std::collections::HashSet<String> = own_rows
            .iter()
            .filter_map(|r| r.get("id").and_then(|v| v.as_str()).map(str::to_string))
            .collect();
        for mut row in owner_rows {
            let Some(sid) = row.get("id").and_then(|v| v.as_str()).map(str::to_string) else {
                continue;
            };
            let Some(&share_ro) = shared_map.get(&sid) else {
                continue;
            };
            if !seen.insert(sid) {
                continue;
            }
            strip_worker_field(&mut row);
            if let Some(obj) = row.as_object_mut() {
                obj.insert("shared".into(), serde_json::json!(true));
                if grant_ro || share_ro {
                    obj.insert("read_only".into(), serde_json::json!(true));
                }
            }
            own_rows.push(row);
        }
        own_rows
    }

    pub fn sync_upstream_session_owners(&self, rows: &[serde_json::Value]) {
        let grants_snap = self.grants.snapshot();
        let mut to_add: Vec<(String, String)> = Vec::new();
        {
            let cur = self.grant_sessions.read().unwrap();
            for row in rows {
                let Some(sid) = row
                    .get("id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let Some(owner) = row
                    .get("worker")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if valid_worker_id(owner)
                    && grants_snap.get(owner).is_some()
                    && cur.get(sid).map(String::as_str) != Some(owner)
                {
                    to_add.push((sid.to_string(), owner.to_string()));
                }
            }
        }
        if !to_add.is_empty() {
            let snapshot = {
                let mut g = self.grant_sessions.write().unwrap();
                for (sid, owner) in to_add {
                    g.insert(sid, owner);
                }
                g.clone()
            };
            self.persist_grant_sessions(&snapshot);
        }
    }

    pub fn annotate_root_worker_field(&self, rows: &mut [serde_json::Value]) {
        let cur = self.grant_sessions.read().unwrap();
        let shares = self.session_shares.read().unwrap();
        if cur.is_empty() && shares.is_empty() {
            return;
        }
        for row in rows {
            let Some(obj) = row.as_object_mut() else {
                continue;
            };
            let sid = obj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if sid.is_empty() {
                continue;
            }
            let has_worker = obj
                .get("worker")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if !has_worker {
                if let Some(owner) = cur.get(&sid) {
                    obj.insert("worker".into(), serde_json::json!(owner));
                }
            }
            if let Some(list) = shares.get(&sid) {
                if !list.is_empty() {
                    obj.insert("shared".into(), serde_json::json!(true));
                    obj.insert("shared_with".into(), serde_json::json!(list));
                }
            }
        }
    }

    pub fn grant_session_access(&self, grant_id: &str, sid: &str) -> Option<SessionAccess> {
        if self.grant_owns_session(grant_id, sid) {
            return Some(SessionAccess::Owner);
        }
        let shares = self.session_shares.read().unwrap();
        if let Some(list) = shares.get(sid) {
            if let Some(entry) = list.iter().find(|e| e.grant_id == grant_id) {
                return Some(SessionAccess::Shared {
                    read_only: entry.read_only,
                });
            }
        }
        None
    }

    pub async fn ensure_grant_session_access(
        &self,
        grant_id: &str,
        sid: &str,
        upstream: &Path,
    ) -> Option<SessionAccess> {
        if let Some(acc) = self.grant_session_access(grant_id, sid) {
            return Some(acc);
        }
        if self.ensure_grant_owns_session(grant_id, sid, upstream).await {
            return Some(SessionAccess::Owner);
        }
        None
    }

    pub fn session_shares_for(&self, sid: &str) -> Vec<SessionShareEntry> {
        self.session_shares
            .read()
            .unwrap()
            .get(sid)
            .cloned()
            .unwrap_or_default()
    }

    pub fn shared_session_ids_for_grant(&self, grant_id: &str) -> HashMap<String, bool> {
        let mut out = HashMap::new();
        let shares = self.session_shares.read().unwrap();
        for (sid, list) in shares.iter() {
            if let Some(entry) = list.iter().find(|e| e.grant_id == grant_id) {
                out.insert(sid.clone(), entry.read_only);
            }
        }
        out
    }

    pub fn set_session_shares(
        &self,
        sid: &str,
        entries: Vec<SessionShareEntry>,
    ) -> Vec<SessionShareEntry> {
        let grants_snap = self.grants.snapshot();
        let mut dedup: Vec<SessionShareEntry> = Vec::new();
        for e in entries {
            let gid = e.grant_id.trim().to_string();
            if !valid_worker_id(&gid) || grants_snap.get(&gid).is_none() {
                continue;
            }
            if let Some(existing) = dedup.iter_mut().find(|x| x.grant_id == gid) {
                existing.read_only = e.read_only;
            } else {
                dedup.push(SessionShareEntry {
                    grant_id: gid,
                    read_only: e.read_only,
                });
            }
        }
        dedup.sort_by(|a, b| a.grant_id.cmp(&b.grant_id));
        let snapshot = {
            let mut g = self.session_shares.write().unwrap();
            if dedup.is_empty() {
                g.remove(sid);
            } else {
                g.insert(sid.to_string(), dedup.clone());
            }
            g.clone()
        };
        self.persist_session_shares(&snapshot);
        self.notify_events();
        dedup
    }

    pub fn toggle_session_share(
        &self,
        sid: &str,
        grant_id: &str,
        enabled: bool,
        read_only: bool,
    ) -> Vec<SessionShareEntry> {
        let mut list = self.session_shares_for(sid);
        list.retain(|e| e.grant_id != grant_id);
        if enabled {
            list.push(SessionShareEntry {
                grant_id: grant_id.to_string(),
                read_only,
            });
        }
        self.set_session_shares(sid, list)
    }

    pub fn delete_session_shares(&self, sid: &str) {
        let snapshot = {
            let mut g = self.session_shares.write().unwrap();
            if g.remove(sid).is_some() {
                Some(g.clone())
            } else {
                None
            }
        };
        if let Some(map) = snapshot {
            self.persist_session_shares(&map);
        }
    }

    pub fn delete_shares_for_grant(&self, grant_id: &str) {
        let snapshot = {
            let mut g = self.session_shares.write().unwrap();
            let mut changed = false;
            g.retain(|_, list| {
                let before = list.len();
                list.retain(|e| e.grant_id != grant_id);
                if list.len() != before {
                    changed = true;
                }
                !list.is_empty()
            });
            if changed { Some(g.clone()) } else { None }
        };
        if let Some(map) = snapshot {
            self.persist_session_shares(&map);
        }
    }

    fn persist_session_shares(&self, map: &HashMap<String, Vec<SessionShareEntry>>) {
        let Some(p) = &self.session_shares_path else {
            return;
        };
        if let Ok(mut raw) = serde_json::to_vec_pretty(map) {
            raw.push(b'\n');
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, &raw).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }

    pub async fn ensure_grant_owns_session(
        &self,
        grant_id: &str,
        sid: &str,
        upstream: &Path,
    ) -> bool {
        if self.grant_owns_session(grant_id, sid) {
            return true;
        }
        if sid.is_empty() || !valid_worker_id(grant_id) {
            return false;
        }
        let uri = format!("/api/session-access/{sid}");
        let Ok((st, Some(info))) = unix_json_call::<serde_json::Value>(
            upstream,
            Method::GET,
            &uri,
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(2),
        )
        .await
        else {
            return false;
        };
        if !st.is_success() {
            return false;
        }
        if info.get("worker").and_then(|v| v.as_str()) == Some(grant_id) {
            self.record_grant_session(sid, grant_id);
            return true;
        }
        false
    }

    pub async fn resolve_parent_grant_owner(
        &self,
        parent_sid: &str,
        upstream: &Path,
    ) -> Option<String> {
        if parent_sid.is_empty() {
            return None;
        }
        if let Some(owner) = self.grant_session_owner(parent_sid) {
            if self.grants.snapshot().get(&owner).is_some() {
                return Some(owner);
            }
        }
        let uri = format!("/api/session-access/{parent_sid}");
        let Ok((st, Some(info))) = unix_json_call::<serde_json::Value>(
            upstream,
            Method::GET,
            &uri,
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(2),
        )
        .await
        else {
            return None;
        };
        if !st.is_success() {
            return None;
        }
        let owner = info.get("worker").and_then(|v| v.as_str())?;
        if valid_worker_id(owner) && self.grants.snapshot().get(owner).is_some() {
            self.record_grant_session(parent_sid, owner);
            return Some(owner.to_string());
        }
        None
    }

    pub fn grant_owns_session(&self, grant_id: &str, sid: &str) -> bool {
        self.grant_sessions
            .read()
            .unwrap()
            .get(sid)
            .map(|g| g == grant_id)
            .unwrap_or(false)
    }

    pub fn grant_session_owner(&self, sid: &str) -> Option<String> {
        self.grant_sessions.read().unwrap().get(sid).cloned()
    }

    pub fn record_grant_session(&self, sid: &str, grant_id: &str) {
        if sid.is_empty() || !valid_worker_id(grant_id) {
            return;
        }
        let snapshot = {
            let mut g = self.grant_sessions.write().unwrap();
            g.insert(sid.to_string(), grant_id.to_string());
            g.clone()
        };
        self.persist_grant_sessions(&snapshot);
    }

    pub fn delete_grant_session(&self, sid: &str) {
        let snapshot = {
            let mut g = self.grant_sessions.write().unwrap();
            if g.remove(sid).is_some() {
                Some(g.clone())
            } else {
                None
            }
        };
        if let Some(map) = snapshot {
            self.persist_grant_sessions(&map);
        }
    }

    fn persist_grant_sessions(&self, map: &HashMap<String, String>) {
        let Some(p) = &self.cfg.grant_sessions_path else {
            return;
        };
        if let Ok(mut raw) = serde_json::to_vec_pretty(map) {
            raw.push(b'\n');
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, &raw).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }

    pub fn sign_cookie(&self, payload: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(self.cfg.signing_secret.as_bytes()).expect("HMAC key");
        mac.update(payload.as_bytes());
        let tag = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        format!("{payload}.{tag}")
    }

    pub fn verify_cookie<'a>(&self, cookie_val: &'a str) -> Option<&'a str> {
        let (payload, _) = cookie_val.split_once('.')?;
        let expected = self.sign_cookie(payload);
        if ct_eq_bytes(cookie_val.as_bytes(), expected.as_bytes()) {
            Some(payload)
        } else {
            None
        }
    }

    pub fn authenticate(&self, req: &Request<Incoming>) -> Option<Viewer> {
        // 1. Authorization: Bearer <token>
        if let Some(auth) = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(tok) = auth
                .strip_prefix("Bearer ")
                .or_else(|| auth.strip_prefix("bearer "))
            {
                let tok = tok.trim();
                if tok.is_empty() {
                    return None;
                }
                let tok_hash = sha256_bytes(tok.as_bytes());
                if !self.cfg.owner_key.is_empty()
                    && crate::grants::ct_eq_32(&tok_hash, &self.owner_key_hash)
                {
                    return Some(Viewer::RootOwner { channel: "desktop" });
                }
                let snap = self.grants.snapshot();
                let now = now_unix();
                if let Some((gr, dev_id)) = snap.match_token(tok) {
                    if gr.is_active(now) && gr.allow_desktop {
                        return Some(if gr.full_access {
                            Viewer::FullAccessGrant {
                                grant_id: gr.id.clone(),
                                device_id: dev_id.map(str::to_string),
                                channel: "desktop",
                            }
                        } else {
                            Viewer::IsolatedGrant {
                                grant_id: gr.id.clone(),
                                device_id: dev_id.map(str::to_string),
                                channel: "desktop",
                            }
                        });
                    }
                }
                return None;
            }
        }

        // 2. Signed HttpOnly cookie (__Host-srv-access or __Secure-srv)
        let cookie_hdr = req.headers().get(header::COOKIE)?.to_str().ok()?;
        let mut raw_val = None;
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if let Some(v) = trimmed
                .strip_prefix("__Host-srv-access=")
                .or_else(|| trimmed.strip_prefix("__Secure-srv="))
            {
                raw_val = Some(v);
                break;
            }
        }
        let payload = self.verify_cookie(raw_val?)?;
        let now = now_unix();
        let parts: Vec<&str> = payload.split(':').collect();
        match parts.as_slice() {
            ["owner", exp] => {
                if exp.parse::<i64>().ok()? > now {
                    return Some(Viewer::RootOwner { channel: "web" });
                }
            }
            ["worker", exp, gid, ver] => {
                let end = exp.parse::<i64>().ok()?;
                let ver_i = ver.parse::<i32>().ok()?;
                if end <= now || !valid_worker_id(gid) {
                    return None;
                }
                let snap = self.grants.snapshot();
                let gr = snap.get(gid)?;
                if gr.is_active(now) && gr.allow_web && gr.token_version == ver_i {
                    return Some(if gr.full_access {
                        Viewer::FullAccessGrant {
                            grant_id: gr.id.clone(),
                            device_id: None,
                            channel: "web",
                        }
                    } else {
                        Viewer::IsolatedGrant {
                            grant_id: gr.id.clone(),
                            device_id: None,
                            channel: "web",
                        }
                    });
                }
            }
            ["device", exp, gid, ver, dev_id] => {
                let end = exp.parse::<i64>().ok()?;
                let ver_i = ver.parse::<i32>().ok()?;
                if end <= now || !valid_worker_id(gid) || !valid_device_id(dev_id) {
                    return None;
                }
                let snap = self.grants.snapshot();
                let gr = snap.get(gid)?;
                if gr.is_active(now)
                    && gr.allow_web
                    && gr.token_version == ver_i
                    && gr.devices.iter().any(|d| d.id == *dev_id)
                {
                    return Some(if gr.full_access {
                        Viewer::FullAccessGrant {
                            grant_id: gr.id.clone(),
                            device_id: Some((*dev_id).to_string()),
                            channel: "web",
                        }
                    } else {
                        Viewer::IsolatedGrant {
                            grant_id: gr.id.clone(),
                            device_id: Some((*dev_id).to_string()),
                            channel: "web",
                        }
                    });
                }
            }
            _ => {}
        }
        None
    }

    fn make_grant_view(&self, gr: &Grant) -> GrantViewOut {
        let now = now_unix();
        let (invite_code, invite_url, invite_expires_at, deep_link) = match &gr.pending_invite {
            Some(inv) if inv.is_valid(now) => (
                inv.code.clone(),
                format!("https://{}/join/{}", self.cfg.domain, inv.code),
                inv.expires_at,
                format!("srv://join?host={}&code={}", self.cfg.domain, inv.code),
            ),
            _ => (String::new(), String::new(), 0, String::new()),
        };
        GrantViewOut {
            id: gr.id.clone(),
            label: gr.label.clone(),
            status: gr.status.clone(),
            role: gr.role_name().to_string(),
            full_access: gr.full_access,
            read_only: gr.read_only,
            allow_desktop: gr.allow_desktop,
            allow_web: gr.allow_web,
            allow_shell: gr.allow_shell,
            allowed_agents: gr.allowed_agents.clone().unwrap_or_default(),
            isolated_agents: gr.isolated_agents.clone(),
            allowed_dirs: gr.allowed_dirs.clone(),
            max_sessions: gr.max_sessions,
            memory_mb: gr.memory_mb,
            cpu_percent: gr.cpu_percent,
            expires_at: gr.expires_at,
            invite_code,
            invite_url,
            invite_expires_at,
            deep_link,
            devices: gr.device_views(),
            path_grants: gr.path_grants.clone(),
            created_at: gr.created_at,
            updated_at: gr.updated_at,
        }
    }

    fn primary_upstream_for(&self, viewer: &Viewer, route: &str) -> Option<PathBuf> {
        if route == "browser" || route.starts_with("browser/") {
            if let Some(b) = &self.cfg.browser_upstream {
                return Some(b.clone());
            }
        }
        // Serve shared Aperture/facility sound packs from owner_upstream so all authenticated
        // web/mobile viewers can stream the server's installed GLaDOS pack seamlessly.
        if route == "sound-packs" || route.starts_with("sound-packs/") {
            if let Some(o) = &self.cfg.owner_upstream {
                return Some(o.clone());
            }
        }
        match viewer {
            Viewer::RootOwner { .. } | Viewer::FullAccessGrant { .. } => self
                .cfg
                .owner_upstream
                .clone()
                .or_else(|| self.cfg.team_upstream.clone()),
            Viewer::IsolatedGrant { grant_id, .. } => {
                let snap = self.grants.snapshot();
                if let Some(gr) = snap.get(grant_id) {
                    if !gr.socket.is_empty() {
                        return Some(PathBuf::from(&gr.socket));
                    }
                }
                self.cfg.team_upstream.clone()
            }
        }
    }
}

#[derive(Serialize)]
struct GrantViewOut {
    id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    label: String,
    status: String,
    role: String,
    full_access: bool,
    read_only: bool,
    allow_desktop: bool,
    allow_web: bool,
    allow_shell: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allowed_agents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    isolated_agents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allowed_dirs: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_i32_ref")]
    max_sessions: i32,
    #[serde(skip_serializing_if = "is_zero_i32_ref")]
    memory_mb: i32,
    #[serde(skip_serializing_if = "is_zero_i32_ref")]
    cpu_percent: i32,
    #[serde(skip_serializing_if = "is_zero_i64_ref")]
    expires_at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    invite_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    invite_url: String,
    #[serde(skip_serializing_if = "is_zero_i64_ref")]
    invite_expires_at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    deep_link: String,
    devices: Vec<GrantDeviceView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    path_grants: Vec<PathGrant>,
    created_at: i64,
    updated_at: i64,
}

fn check_json_path_guard(
    state: &GatewayState,
    grant_id: &str,
    route: &str,
    body_bytes: &[u8],
    action: &str,
) -> Option<Response<RespBody>> {
    let v = serde_json::from_slice::<serde_json::Value>(body_bytes).ok()?;
    let mut candidate_paths: Vec<String> = Vec::new();
    let mut candidate_texts: Vec<String> = Vec::new();

    fn collect_fields(v: &serde_json::Value, paths: &mut Vec<String>, texts: &mut Vec<String>) {
        if let Some(obj) = v.as_object() {
            for k in ["dir", "path", "from", "to", "old_path", "new_path", "root"] {
                if let Some(s) = obj.get(k).and_then(|x| x.as_str()) {
                    if !s.trim().is_empty() {
                        paths.push(s.to_string());
                    }
                }
            }
            for k in ["cmd", "text", "prompt", "data"] {
                if let Some(s) = obj.get(k).and_then(|x| x.as_str()) {
                    if !s.is_empty() {
                        texts.push(s.to_string());
                    }
                }
            }
            if let Some(arr) = obj.get("argv").and_then(|x| x.as_array()) {
                let joined = arr
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !joined.is_empty() {
                    texts.push(joined);
                }
            }
            for k in ["commands", "sessions", "prompts", "workers"] {
                if let Some(arr) = obj.get(k).and_then(|x| x.as_array()) {
                    for item in arr {
                        collect_fields(item, paths, texts);
                    }
                }
            }
        }
    }

    collect_fields(&v, &mut candidate_paths, &mut candidate_texts);

    let mut hit: Option<(String, String)> = None;
    for p in &candidate_paths {
        if let Some(m) = state.path_guard.match_protected(p) {
            hit = Some(m);
            break;
        }
    }
    if hit.is_none() {
        for t in &candidate_texts {
            if let Some(root) = state.path_guard.match_protected_in_text(t) {
                hit = Some((root.clone(), root));
                break;
            }
        }
    }
    let (canon, root) = hit?;
    let allowed = state
        .grants
        .snapshot()
        .get(grant_id)
        .and_then(|g| g.path_access_mode(&canon, now_unix()).map(str::to_string));
    if allowed.as_deref() == Some("full") {
        return None;
    }
    let label = state
        .grants
        .snapshot()
        .get(grant_id)
        .map(|g| g.label.clone())
        .unwrap_or_default();
    let detail = match action {
        "session_create" => "Create a session in protected Super Root folder".to_string(),
        "session_command" => "Access or modify protected Super Root folder from another session".to_string(),
        "exec" => format!("Run command targeting {root}"),
        _ => format!("POST /api/{route}"),
    };
    let ar = state.path_guard.create_or_reuse_pending(
        grant_id,
        &label,
        &canon,
        &root,
        action,
        &detail,
        "full",
    );
    state.notify_events();
    Some(json_resp(
        StatusCode::FORBIDDEN,
        &serde_json::json!({
            "code": "superroot_approval_required",
            "request_id": ar.id,
            "path": ar.path,
            "protected_root": ar.protected_root,
            "action": ar.action,
            "detail": ar.detail,
            "requested_mode": ar.requested_mode,
            "status": ar.status,
            "message": format!("This folder belongs to Super Root ({root}). An approval request has been sent."),
        }),
    ))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (h(b[i + 1]), h(b[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((k, v)) => (pct_decode(k), pct_decode(v)),
            None => (pct_decode(part), String::new()),
        })
        .collect()
}

fn strip_worker_field(v: &mut serde_json::Value) {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("worker");
    }
}

fn extract_created_session_ids(v: &serde_json::Value) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    if let Some(sid) = v
        .get("id")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        let worker = v
            .get("worker")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push((sid.to_string(), worker));
    }
    for key in ["results", "sessions"] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            for item in arr {
                let sid = item
                    .get("session_id")
                    .or_else(|| item.get("id"))
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty());
                if let Some(sid) = sid {
                    let worker = item
                        .get("worker")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    out.push((sid.to_string(), worker));
                }
            }
        }
    }
    out
}

fn match_owned_selector(owned: &[serde_json::Value], selector: &str) -> Option<String> {
    let sel = selector.trim();
    if sel.is_empty() {
        return None;
    }
    for r in owned {
        if r.get("id").and_then(|v| v.as_str()) == Some(sel) {
            return Some(sel.to_string());
        }
    }
    let low = sel.to_ascii_lowercase();
    let prefix: Vec<&str> = owned
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_str()))
        .filter(|id| id.to_ascii_lowercase().starts_with(&low))
        .collect();
    if prefix.len() == 1 {
        return Some(prefix[0].to_string());
    }
    let exact_name: Vec<&str> = owned
        .iter()
        .filter(|r| {
            r.get("name")
                .and_then(|v| v.as_str())
                .map(|n| n.trim().eq_ignore_ascii_case(sel))
                .unwrap_or(false)
        })
        .filter_map(|r| r.get("id").and_then(|v| v.as_str()))
        .collect();
    if exact_name.len() == 1 {
        return Some(exact_name[0].to_string());
    }
    None
}

fn is_zero_i64_ref(v: &i64) -> bool {
    *v == 0
}
fn is_zero_i32_ref(v: &i32) -> bool {
    *v == 0
}

fn add_security_headers(mut resp: Response<RespBody>) -> Response<RespBody> {
    let h = resp.headers_mut();
    h.entry(header::CACHE_CONTROL)
        .or_insert_with(|| "no-store".parse().unwrap());
    h.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    resp
}

fn json_resp<T: Serialize>(status: StatusCode, val: &T) -> Response<RespBody> {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    add_security_headers(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body)))
            .unwrap(),
    )
}

fn text_resp(status: StatusCode, msg: &'static str) -> Response<RespBody> {
    add_security_headers(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Full::new(Bytes::from_static(msg.as_bytes())))
            .unwrap(),
    )
}

fn text_resp_owned(status: StatusCode, msg: String) -> Response<RespBody> {
    add_security_headers(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Full::new(Bytes::from(msg.into_bytes())))
            .unwrap(),
    )
}

pub async fn handle_request(
    state: Arc<GatewayState>,
    mut req: Request<Incoming>,
) -> Result<Response<RespBody>, std::convert::Infallible> {
    let method = req.method().clone();
    let raw_path = req.uri().path().to_string();
    let raw_query = req.uri().query().map(str::to_string);
    let accept_enc = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let if_none_match = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    // 1. Public human invite landing page: GET /join & /join/<CODE>
    if method == Method::GET && (raw_path == "/join" || raw_path.starts_with("/join/")) {
        let rest = raw_path.strip_prefix("/join/").unwrap_or("");
        let asset_name = match rest {
            "style.css" | "viewport.js" | "join.js" | "icon.svg" | "icon-192.png"
            | "manifest.json" => rest,
            _ => "join.html",
        };
        if let Some(resp) = serve_asset(asset_name, &accept_enc, &if_none_match) {
            return Ok(add_security_headers(resp));
        }
    }

    // 2. Public invite lookup: GET /api/invite/<CODE>
    if method == Method::GET {
        if let Some(code) = raw_path.strip_prefix("/api/invite/") {
            if !code.is_empty() && !code.contains('/') {
                let now = now_unix();
                let snap = state.grants.snapshot();
                if let Some(gr) = snap.lookup_invite(code, now) {
                    let inv = gr.pending_invite.as_ref().unwrap();
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "valid": gr.is_active(now),
                            "status": gr.status,
                            "host": state.cfg.domain,
                            "id": gr.id,
                            "label": gr.label,
                            "role": gr.role_name(),
                            "full_access": gr.full_access,
                            "read_only": gr.read_only,
                            "allow_web": gr.allow_web,
                            "allow_desktop": gr.allow_desktop,
                            "used_web": inv.used_web,
                            "used_desktop": inv.used_desktop,
                            "code": inv.code,
                            "expires_at": inv.expires_at,
                            "join_url": format!("https://{}/join/{}", state.cfg.domain, inv.code),
                            "deep_link": format!("srv://join?host={}&code={}", state.cfg.domain, inv.code),
                            "download_url": "https://github.com/MiracleWeb3/srv/releases/latest",
                        }),
                    ));
                }
                // If this browser is ALREADY signed into an active grant session on Web
                // (e.g. user opened Web Workspace earlier, burned the original link, and came
                // back after updating SRV Desktop), allow a seamless self-service Desktop handoff.
                let viewer = state.authenticate(&req);
                if let Some(gid) = viewer.as_ref().and_then(|v| v.grant_id()) {
                    if let Some(gr) = snap.get(gid) {
                        if gr.is_active(now) {
                            return Ok(json_resp(
                                StatusCode::OK,
                                &serde_json::json!({
                                    "valid": true,
                                    "already_signed_in": true,
                                    "can_handoff_desktop": gr.allow_desktop,
                                    "status": gr.status,
                                    "host": state.cfg.domain,
                                    "id": gr.id,
                                    "label": gr.label,
                                    "role": gr.role_name(),
                                    "full_access": gr.full_access,
                                    "read_only": gr.read_only,
                                    "allow_web": gr.allow_web,
                                    "allow_desktop": gr.allow_desktop,
                                    "download_url": "https://github.com/MiracleWeb3/srv/releases/latest",
                                }),
                            ));
                        }
                    }
                }
                return Ok(text_resp(
                    StatusCode::NOT_FOUND,
                    "This invite link has already been used or expired. Ask your admin to issue a fresh invite.",
                ));
            }
        }
    }

    // 2b. Authenticated Web -> Desktop handoff: POST /api/invite/desktop-handoff
    if method == Method::POST && raw_path == "/api/invite/desktop-handoff" {
        let viewer = state.authenticate(&req);
        let Some(gid) = viewer.as_ref().and_then(|v| v.grant_id()) else {
            return Ok(text_resp(StatusCode::UNAUTHORIZED, "sign in on Web first"));
        };
        match state.grants.issue_desktop_handoff(gid, 900) {
            Ok(gr) => {
                let Some(inv) = gr.pending_invite else {
                    return Ok(text_resp(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "failed to issue desktop invite",
                    ));
                };
                state.notify_events();
                return Ok(json_resp(
                    StatusCode::OK,
                    &serde_json::json!({
                        "ok": true,
                        "host": state.cfg.domain,
                        "code": inv.code,
                        "expires_at": inv.expires_at,
                        "join_url": format!("https://{}/join/{}", state.cfg.domain, inv.code),
                        "deep_link": format!("srv://join?host={}&code={}", state.cfg.domain, inv.code),
                    }),
                ));
            }
            Err(e) => {
                return Ok(text_resp_owned(StatusCode::FORBIDDEN, e.to_string()));
            }
        }
    }

    // 3. Public invite claim: POST /api/invite/claim
    if method == Method::POST && raw_path == "/api/invite/claim" {
        let Ok(body) = req.into_body().collect().await else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
        };
        #[derive(Deserialize)]
        struct ClaimReq {
            code: String,
            #[serde(default)]
            channel: String,
            #[serde(default)]
            device_name: String,
        }
        let Ok(parsed) = serde_json::from_slice::<ClaimReq>(&body.to_bytes()) else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
        };
        let channel = if parsed.channel.is_empty() {
            "web"
        } else {
            parsed.channel.as_str()
        };
        match state
            .grants
            .claim_invite(&parsed.code, channel, &parsed.device_name)
        {
            Ok((gr, dev, raw_token)) => {
                if channel == "web" {
                    let exp = now_unix() + 365 * 86400;
                    let payload = format!("device:{}:{}:{}:{}", exp, gr.id, gr.token_version, dev.id);
                    let signed = state.sign_cookie(&payload);
                    let mut resp = json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "ok": true,
                            "redirect": "/team/",
                            "device_id": dev.id,
                            "grant_id": gr.id,
                            "role": gr.role_name(),
                        }),
                    );
                    let cookie = format!(
                        "__Host-srv-access={signed}; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"
                    );
                    resp.headers_mut()
                        .insert(header::SET_COOKIE, cookie.parse().unwrap());
                    return Ok(resp);
                }
                return Ok(json_resp(
                    StatusCode::OK,
                    &serde_json::json!({
                        "ok": true,
                        "host": state.cfg.domain,
                        "url": format!("https://{}", state.cfg.domain),
                        "token": raw_token,
                        "device_id": dev.id,
                        "grant_id": gr.id,
                        "label": gr.label,
                        "role": gr.role_name(),
                    }),
                ));
            }
            Err(e) => {
                let msg = e.to_string();
                let status = if msg.contains("already used") {
                    StatusCode::CONFLICT
                } else if msg.contains("paused") || msg.contains("disabled") {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::NOT_FOUND
                };
                return Ok(text_resp_owned(status, msg));
            }
        }
    }

    // 3b. Trailing-slash canonical redirects for /team and /<path_prefix>
    if method == Method::GET && raw_path == "/team" {
        return Ok(add_security_headers(
            Response::builder()
                .status(StatusCode::FOUND)
                .header(header::LOCATION, "/team/")
                .body(Full::new(Bytes::new()))
                .unwrap(),
        ));
    }
    if method == Method::GET
        && !state.cfg.path_prefix.is_empty()
        && raw_path == format!("/{}", state.cfg.path_prefix)
    {
        return Ok(add_security_headers(
            Response::builder()
                .status(StatusCode::FOUND)
                .header(header::LOCATION, format!("/{}/", state.cfg.path_prefix))
                .body(Full::new(Bytes::new()))
                .unwrap(),
        ));
    }

    // 4. Normalize prefix (e.g. `/team/api/...` or `/<path_prefix>/api/...` or `/api/...`)
    let viewer = state.authenticate(&req);
    let stripped_path: &str = if let Some(rest) = raw_path.strip_prefix("/team/") {
        rest
    } else if !state.cfg.path_prefix.is_empty() {
        let pfx = format!("/{}/", state.cfg.path_prefix);
        raw_path.strip_prefix(&pfx).unwrap_or(raw_path.trim_start_matches('/'))
    } else {
        raw_path.trim_start_matches('/')
    };

    // 4b. Browser key login endpoint (`POST /login` or `/<prefix>/login`)
    if method == Method::POST && stripped_path == "login" {
        let Ok(body) = req.into_body().collect().await else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
        };
        #[derive(Deserialize)]
        struct LoginReq {
            #[serde(default)]
            key: String,
        }
        let Ok(lreq) = serde_json::from_slice::<LoginReq>(&body.to_bytes()) else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
        };
        let key = lreq.key.trim();
        let now = now_unix();
        let exp = now + 365 * 86400;
        if !state.cfg.owner_key.is_empty()
            && crate::grants::ct_eq_32(&sha256_bytes(key.as_bytes()), &state.owner_key_hash)
        {
            let signed = state.sign_cookie(&format!("owner:{exp}"));
            let mut resp = Response::builder()
                .status(StatusCode::NO_CONTENT)
                .header(
                    header::SET_COOKIE,
                    format!("__Host-srv-access={signed}; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"),
                )
                .body(Full::new(Bytes::new()))
                .unwrap();
            if !state.cfg.path_prefix.is_empty() {
                resp.headers_mut().insert(
                    header::LOCATION,
                    format!("/{}/", state.cfg.path_prefix).parse().unwrap(),
                );
            }
            return Ok(add_security_headers(resp));
        }
        if let Some((gr, _)) = state.grants.snapshot().match_token(key) {
            if gr.is_active(now) && gr.allow_web {
                let signed = state.sign_cookie(&format!(
                    "worker:{exp}:{}:{}",
                    gr.id, gr.token_version
                ));
                let resp = Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .header(header::LOCATION, "/team/")
                    .header(
                        header::SET_COOKIE,
                        format!("__Host-srv-access={signed}; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"),
                    )
                    .body(Full::new(Bytes::new()))
                    .unwrap();
                return Ok(add_security_headers(resp));
            }
        }
        return Ok(text_resp(StatusCode::UNAUTHORIZED, "Invalid key"));
    }

    // 4c. Logout (`POST /logout` or `/<prefix>/logout`)
    if method == Method::POST && stripped_path == "logout" {
        let resp = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(
                header::SET_COOKIE,
                "__Host-srv-access=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax",
            )
            .body(Full::new(Bytes::new()))
            .unwrap();
        return Ok(add_security_headers(resp));
    }

    // 5. Embedded static Web UI assets
    if method == Method::GET && !stripped_path.starts_with("api/") {
        let asset_name = match stripped_path {
            "" => {
                if viewer.is_some() {
                    Some("index.html")
                } else {
                    Some("login.html")
                }
            }
            "login.js" | "viewport.js" | "style.css" | "icon.svg" | "icon-192.png"
            | "icon-512.png" | "manifest.json" | "sw.js" => Some(stripped_path),
            "perf_core.js"
            | "app.js"
            | "access.js"
            | "reader.js"
            | "ui.js"
            | "controls.js"
            | "composer.js"
            | "outbox.js"
            | "geometry.js"
            | "panel.js"
            | "files.js"
            | "onboard.js"
            | "vendor/xterm.css"
            | "vendor/xterm.js"
            | "vendor/addon-web-links.js" => {
                if viewer.is_some() {
                    Some(stripped_path)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(name) = asset_name {
            if let Some(resp) = serve_asset(name, &accept_enc, &if_none_match) {
                return Ok(add_security_headers(resp));
            }
        }
        return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
    }

    let Some(route) = stripped_path.strip_prefix("api/") else {
        return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
    };

    // 6. All `/api/*` endpoints require authentication
    let Some(viewer) = viewer else {
        return Ok(text_resp(StatusCode::UNAUTHORIZED, "Please sign in again"));
    };

    if method == Method::GET && route == "system/stats" {
        if !viewer.is_owner_level() {
            return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
        }
        return Ok(json_resp(StatusCode::OK, &read_system_stats_cached()));
    }

    // 6a. Direct CSP-safe Aperture/Facility sound-pack serving (zero upstream hop & works across
    // gateway-only reloads without restarting PTY workers; falls through to upstream when missing).
    if method == Method::GET && (route == "sound-packs" || route.starts_with("sound-packs/")) {
        let gw_home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let sp_parts: Vec<&str> = route.split('/').filter(|s| !s.is_empty()).collect();
        match sp_parts.as_slice() {
            ["sound-packs"] => {
                return Ok(json_resp(
                    StatusCode::OK,
                    &crate::sound_packs::list_sound_packs(&gw_home),
                ));
            }
            ["sound-packs", "catalog"] => {
                return Ok(json_resp(
                    StatusCode::OK,
                    &crate::sound_packs::catalog_response(&gw_home),
                ));
            }
            ["sound-packs", "pack", pack_id] => {
                if let Ok(manifest) = crate::sound_packs::load_pack_manifest(&gw_home, pack_id) {
                    return Ok(json_resp(StatusCode::OK, &manifest));
                }
            }
            ["sound-packs", "bundle", pack_id] => {
                if let Ok(resp) = crate::sound_packs::serve_pack_bundle(&gw_home, pack_id) {
                    return Ok(add_security_headers(resp));
                }
            }
            ["sound-packs", "audio", pack_id, rest @ ..] if !rest.is_empty() => {
                let rel = rest.join("/");
                if let Ok(resp) = crate::sound_packs::serve_pack_clip(&gw_home, pack_id, &rel) {
                    return Ok(add_security_headers(resp));
                }
            }
            ["sound-packs", pack_id, "clip", rest @ ..] if !rest.is_empty() => {
                let rel = rest.join("/");
                if let Ok(resp) = crate::sound_packs::serve_pack_clip(&gw_home, pack_id, &rel) {
                    return Ok(add_security_headers(resp));
                }
            }
            _ => {}
        }
    }
    if method == Method::DELETE && route.starts_with("sound-packs/pack/") {
        if !viewer.is_root_admin() {
            return Ok(text_resp(StatusCode::FORBIDDEN, "owner access required"));
        }
        let pack_id = route.trim_start_matches("sound-packs/pack/").trim_matches('/');
        let gw_home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        if crate::sound_packs::delete_sound_pack(&gw_home, pack_id).is_ok() {
            return Ok(add_security_headers(
                Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .body(Full::new(Bytes::new()))
                    .unwrap(),
            ));
        }
    }

    // 6b. Live RFC 6455 `/api/events` WebSocket push with instant grant/device live retirement!
    if method == Method::GET && route == "events" {
        let Some(up_resp) = build_ws_upgrade_response(&req) else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "websocket upgrade required"));
        };
        let preview = raw_query
            .as_deref()
            .map(|q| !q.contains("preview=0"))
            .unwrap_or(true);
        let upgrade_fut = hyper::upgrade::on(&mut req);
        let st = state.clone();
        let vw = viewer.clone();
        tokio::spawn(async move {
            let Ok(upgraded) = upgrade_fut.await else {
                return;
            };
            let io = TokioIo::new(upgraded);
            let (mut r_half, mut w_half) = tokio::io::split(io);
            let reader = tokio::spawn(async move {
                while let Ok(msg) = read_ws_frame(&mut r_half, 16 * 1024).await {
                    if matches!(msg, WsMessage::Close) {
                        break;
                    }
                }
            });

            let mut last_sessions: Vec<u8> = Vec::new();
            let mut last_grants: Vec<u8> = Vec::new();
            let mut last_reqs: Vec<u8> = Vec::new();
            let mut seen_event_ts: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            let mut first = true;

            loop {
                if !st.is_viewer_still_valid(&vw) {
                    let _ = write_ws_close(&mut w_half, 1008, "access retired").await;
                    break;
                }
                let sessions = st.collect_sessions_json(&vw, preview).await;
                // Push live `child_event` frames whenever any visible session's latest event advances!
                let mut new_child_events: Vec<Vec<u8>> = Vec::new();
                for s in &sessions {
                    let Some(sid) = s.get("id").and_then(|x| x.as_str()) else {
                        continue;
                    };
                    let ts = s.get("last_event_ts").and_then(|x| x.as_i64()).unwrap_or(0);
                    let kind = s.get("last_event_kind").and_then(|x| x.as_str()).unwrap_or("");
                    if ts > 0 && !kind.is_empty() {
                        let prev = seen_event_ts.insert(sid.to_string(), ts).unwrap_or(0);
                        if !first && ts > prev {
                            let ev_frame = serde_json::to_vec(&serde_json::json!({
                                "type": "child_event",
                                "session_id": sid,
                                "name": s.get("name").and_then(|x| x.as_str()).unwrap_or(""),
                                "agent": s.get("agent").and_then(|x| x.as_str()).unwrap_or(""),
                                "parent_session": s.get("parent_session").and_then(|x| x.as_str()).unwrap_or(""),
                                "kind": kind,
                                "summary": s.get("last_event_summary").and_then(|x| x.as_str()).unwrap_or(""),
                                "ts_ms": ts,
                            }))
                            .unwrap_or_default();
                            new_child_events.push(ev_frame);
                        }
                    }
                }
                let sess_bytes = serde_json::to_vec(&serde_json::json!({
                    "type": "sessions",
                    "sessions": sessions,
                }))
                .unwrap_or_default();
                if first || sess_bytes != last_sessions {
                    if write_ws_text(&mut w_half, &sess_bytes).await.is_err() {
                        break;
                    }
                    last_sessions = sess_bytes;
                }
                for ev_bytes in new_child_events {
                    if write_ws_text(&mut w_half, &ev_bytes).await.is_err() {
                        break;
                    }
                }
                if vw.is_root_admin() {
                    let views: Vec<GrantViewOut> = st
                        .grants
                        .snapshot()
                        .list()
                        .iter()
                        .map(|g| st.make_grant_view(g))
                        .collect();
                    let gr_bytes = serde_json::to_vec(&serde_json::json!({
                        "type": "grants",
                        "grants": views,
                    }))
                    .unwrap_or_default();
                    if first || gr_bytes != last_grants {
                        if write_ws_text(&mut w_half, &gr_bytes).await.is_err() {
                            break;
                        }
                        last_grants = gr_bytes;
                    }
                    let reqs = st.path_guard.list_all();
                    let req_bytes = serde_json::to_vec(&serde_json::json!({
                        "type": "access_requests",
                        "requests": reqs,
                        "protected_paths": st.path_guard.protected_paths(),
                    }))
                    .unwrap_or_default();
                    if (first && !reqs.is_empty()) || (!first && req_bytes != last_reqs) {
                        if write_ws_text(&mut w_half, &req_bytes).await.is_err() {
                            break;
                        }
                        last_reqs = req_bytes;
                    } else if first {
                        last_reqs = req_bytes;
                    }
                } else if let Some(gid) = vw.grant_id() {
                    let reqs = st.path_guard.list_for_grant(gid);
                    let req_bytes = serde_json::to_vec(&serde_json::json!({
                        "type": "my_access_requests",
                        "requests": reqs,
                    }))
                    .unwrap_or_default();
                    if (first && !reqs.is_empty()) || (!first && req_bytes != last_reqs) {
                        if write_ws_text(&mut w_half, &req_bytes).await.is_err() {
                            break;
                        }
                        last_reqs = req_bytes;
                    } else if first {
                        last_reqs = req_bytes;
                    }
                }
                first = false;
                tokio::select! {
                    _ = st.events_notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = tokio::time::sleep(Duration::from_secs(10)) => {
                        if write_ws_pong(&mut w_half, b"").await.is_err() {
                            break;
                        }
                    }
                }
            }
            reader.abort();
        });
        return Ok(up_resp);
    }

    // 7. Admin grant, session-share & Super Root path-guard routes (strictly RootOwner only!)
    if let Some(sub) = route.strip_prefix("admin/grants") {
        if !viewer.is_root_admin() {
            return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
        }
        return Ok(handle_admin_grants(&state, method, sub, raw_query.as_deref(), req).await);
    }
    if let Some(sub) = route.strip_prefix("admin/sessions/") {
        if !viewer.is_root_admin() {
            return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
        }
        return Ok(handle_admin_session_shares(&state, method, sub, req).await);
    }
    if route == "admin/access-requests" || route.starts_with("admin/access-requests/") {
        if !viewer.is_root_admin() {
            return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
        }
        let sub = route.strip_prefix("admin/access-requests").unwrap_or("");
        return Ok(handle_admin_access_requests(&state, method, sub, req).await);
    }
    if route == "admin/protected-paths" {
        if !viewer.is_root_admin() {
            return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
        }
        if method == Method::GET {
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({"protected_paths": state.path_guard.protected_paths()}),
            ));
        }
        if method == Method::PUT {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct PathsReq {
                #[serde(default, deserialize_with = "deserialize_null_default")]
                paths: Vec<String>,
            }
            let Ok(pr) = serde_json::from_slice::<PathsReq>(&body.to_bytes()) else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let updated = state.path_guard.set_protected_paths(pr.paths);
            state.notify_events();
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({"protected_paths": updated}),
            ));
        }
        return Ok(text_resp(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"));
    }
    if route == "access-requests" && method == Method::GET {
        if viewer.is_root_admin() {
            return Ok(json_resp(StatusCode::OK, &state.path_guard.list_all()));
        }
        if let Some(gid) = viewer.grant_id() {
            return Ok(json_resp(StatusCode::OK, &state.path_guard.list_for_grant(gid)));
        }
        return Ok(json_resp(StatusCode::OK, &Vec::<serde_json::Value>::new()));
    }

    // 7a. Protect destructive sound-pack endpoints (RootOwner only)
    if (route == "sound-packs" || route.starts_with("sound-packs/"))
        && method != Method::GET
        && method != Method::HEAD
        && !viewer.is_root_admin()
    {
        return Ok(text_resp(StatusCode::FORBIDDEN, "owner access required"));
    }

    // 7b. Super Root path guard enforcement for non-superroot grants (query-level & session-create)
    if let Some(gid) = viewer.grant_id() {
        if let Some(q) = raw_query.as_deref() {
            for (k, v) in parse_query_pairs(q) {
                if matches!(k.as_str(), "path" | "dir" | "from" | "to") {
                    if let Some((canon, root)) = state.path_guard.match_protected(&v) {
                        let write_op = method != Method::GET && method != Method::HEAD;
                        let allowed = state
                            .grants
                            .snapshot()
                            .get(gid)
                            .and_then(|g| g.path_access_mode(&canon, now_unix()).map(str::to_string));
                        let ok = match allowed.as_deref() {
                            Some("full") => true,
                            Some("read_only") => !write_op,
                            _ => false,
                        };
                        if !ok {
                            let label = state
                                .grants
                                .snapshot()
                                .get(gid)
                                .map(|g| g.label.clone())
                                .unwrap_or_default();
                            let ar = state.path_guard.create_or_reuse_pending(
                                gid,
                                &label,
                                &canon,
                                &root,
                                if write_op { "file_write" } else { "file_read" },
                                &format!("{method} /api/{route}"),
                                if write_op { "full" } else { "read_only" },
                            );
                            state.notify_events();
                            return Ok(json_resp(
                                StatusCode::FORBIDDEN,
                                &serde_json::json!({
                                    "code": "superroot_approval_required",
                                    "request_id": ar.id,
                                    "path": ar.path,
                                    "protected_root": ar.protected_root,
                                    "action": ar.action,
                                    "detail": ar.detail,
                                    "requested_mode": ar.requested_mode,
                                    "status": ar.status,
                                    "message": "Protected Super Root folder — approval request sent to Super Root",
                                }),
                            ));
                        }
                    }
                }
            }
        }
    }

    // 8. Upstream Unix-domain-socket reverse proxy + strict owner-session privacy
    let parts: Vec<&str> = route.split('/').filter(|s| !s.is_empty()).collect();
    let Some(mut upstream) = state.primary_upstream_for(&viewer, route) else {
        return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
    };

    // RootOwner `/api/catalog` injects `isAdmin: true, canInvite: true` (matching Go gateway)
    if viewer.is_root_admin() && route == "catalog" && method == Method::GET {
        let Ok((st, Some(mut cat))) = unix_json_call::<serde_json::Value>(
            &upstream,
            Method::GET,
            "/api/catalog",
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(3),
        )
        .await
        else {
            return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
        };
        if !st.is_success() {
            return Ok(text_resp(st, "upstream error"));
        }
        if let Some(obj) = cat.as_object_mut() {
            obj.insert("isAdmin".into(), serde_json::json!(true));
            obj.insert("canInvite".into(), serde_json::json!(true));
            obj.insert("superRoot".into(), serde_json::json!(true));
        }
        return Ok(json_resp(StatusCode::OK, &cat));
    }

    // RootOwner `/api/sessions` GET syncs upstream child-session ownership & annotates `worker`.
    if viewer.is_root_admin() && route == "sessions" && method == Method::GET {
        let up_uri = match &raw_query {
            Some(q) => format!("/api/sessions?{q}"),
            None => "/api/sessions".to_string(),
        };
        let Ok((st, Some(mut rows))) = unix_json_call::<Vec<serde_json::Value>>(
            &upstream,
            Method::GET,
            &up_uri,
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(3),
        )
        .await
        else {
            return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
        };
        if !st.is_success() {
            return Ok(text_resp(st, "upstream error"));
        }
        state.sync_upstream_session_owners(&rows);
        state.annotate_root_worker_field(&mut rows);
        return Ok(json_resp(StatusCode::OK, &rows));
    }

    // RootOwner `POST /api/sessions` and `POST /api/sessions/fleet` preserve parent-session
    // grant ownership when invoked from inside a grant-owned session (e.g. via `srv mcp` or API).
    if viewer.is_root_admin()
        && method == Method::POST
        && (route == "sessions" || route == "sessions/fleet")
    {
        let parent_hdr = req
            .headers()
            .get("x-srv-parent-session")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_string();
        let owner_hdr = req
            .headers()
            .get("x-srv-session-owner")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_string();
        let Ok(body) = req.into_body().collect().await else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
        };
        let body_bytes = body.to_bytes();
        let body_parent = serde_json::from_slice::<serde_json::Value>(&body_bytes)
            .ok()
            .and_then(|v| {
                v.get("parent_session")
                    .and_then(|x| x.as_str())
                    .map(|s| s.trim().to_string())
            })
            .unwrap_or_default();
        let effective_parent = if !body_parent.is_empty() {
            body_parent
        } else {
            parent_hdr
        };
        let mut inherited_grant: Option<String> = if !effective_parent.is_empty() {
            state
                .resolve_parent_grant_owner(&effective_parent, &upstream)
                .await
        } else {
            None
        };
        if inherited_grant.is_none()
            && !owner_hdr.is_empty()
            && valid_worker_id(&owner_hdr)
            && state.grants.snapshot().get(&owner_hdr).is_some()
        {
            inherited_grant = Some(owner_hdr.clone());
        }

        let target_uri = match &raw_query {
            Some(q) => format!("/api/{route}?{q}"),
            None => format!("/api/{route}"),
        };
        let mut hdrs: Vec<(&str, &str)> = vec![
            ("X-Srv-Role", "owner"),
            ("Content-Type", "application/json"),
        ];
        if let Some(ref gid) = inherited_grant {
            hdrs.push(("X-Srv-Viewer", gid.as_str()));
        }
        if !effective_parent.is_empty() {
            hdrs.push(("X-Srv-Parent-Session", effective_parent.as_str()));
        }
        if !owner_hdr.is_empty() {
            hdrs.push(("X-Srv-Session-Owner", owner_hdr.as_str()));
        }
        let timeout = if route == "sessions/fleet" {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(10)
        };
        let Ok((st, ct, resp_bytes)) =
            unix_raw_call(&upstream, Method::POST, &target_uri, &hdrs, body_bytes, timeout).await
        else {
            return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
        };
        if st.is_success() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&resp_bytes) {
                let grants_snap = state.grants.snapshot();
                let mut changed = false;
                for (sid, resp_worker) in extract_created_session_ids(&v) {
                    let owner = resp_worker
                        .filter(|w| valid_worker_id(w) && grants_snap.get(w).is_some())
                        .or_else(|| inherited_grant.clone());
                    if let Some(gid) = owner {
                        state.record_grant_session(&sid, &gid);
                        state.route_cache.insert(sid, upstream.clone());
                        changed = true;
                    }
                }
                if changed {
                    state.notify_events();
                }
            }
        }
        let mut b = Response::builder().status(st);
        if let Some(c) = ct {
            b = b.header(header::CONTENT_TYPE, c);
        }
        return Ok(add_security_headers(b.body(Full::new(resp_bytes)).unwrap()));
    }

    // Enforce strict session privacy for FullAccessGrant (never see or touch owner sessions!)
    if let Viewer::FullAccessGrant { grant_id, .. } = &viewer {
        if route == "catalog" && method == Method::GET {
            let Ok((st, Some(mut cat))) = unix_json_call::<serde_json::Value>(
                &upstream,
                Method::GET,
                "/api/catalog",
                &[("X-Srv-Role", "owner")],
                None,
                Duration::from_secs(3),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            if !st.is_success() {
                return Ok(text_resp(st, "upstream error"));
            }
            if let Some(obj) = cat.as_object_mut() {
                obj.insert("isAdmin".into(), serde_json::json!(false));
                obj.insert("canInvite".into(), serde_json::json!(false));
                obj.insert("fullAccess".into(), serde_json::json!(true));
            }
            return Ok(json_resp(StatusCode::OK, &cat));
        }

        if route == "sessions" && method == Method::GET {
            let up_uri = match &raw_query {
                Some(q) => format!("/api/sessions?{q}"),
                None => "/api/sessions".to_string(),
            };
            let Ok((st, Some(rows))) = unix_json_call::<Vec<serde_json::Value>>(
                &upstream,
                Method::GET,
                &up_uri,
                &[("X-Srv-Role", "owner")],
                None,
                Duration::from_secs(3),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            if !st.is_success() {
                return Ok(text_resp(st, "upstream error"));
            }
            state.sync_upstream_session_owners(&rows);
            let filtered = state.filter_sessions_for_full_grant(grant_id, rows);
            return Ok(json_resp(StatusCode::OK, &filtered));
        }

        if route == "sessions" && method == Method::POST {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let body_bytes = body.to_bytes();
            if let Some(resp) =
                check_json_path_guard(&state, grant_id, route, &body_bytes, "session_create")
            {
                return Ok(resp);
            }
            let Ok((st, ct, mut resp_bytes)) = unix_raw_call(
                &upstream,
                Method::POST,
                "/api/sessions",
                &[
                    ("X-Srv-Role", "owner"),
                    ("X-Srv-Viewer", grant_id.as_str()),
                    ("Content-Type", "application/json"),
                ],
                body_bytes,
                Duration::from_secs(10),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            if st.is_success() {
                if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&resp_bytes) {
                    if let Some(sid) = v.get("id").and_then(|x| x.as_str()) {
                        state.record_grant_session(sid, grant_id);
                        state.route_cache.insert(sid.to_string(), upstream.clone());
                        state.notify_events();
                    }
                    strip_worker_field(&mut v);
                    if let Ok(clean_bytes) = serde_json::to_vec(&v) {
                        resp_bytes = Bytes::from(clean_bytes);
                    }
                }
            }
            let mut b = Response::builder().status(st);
            if let Some(c) = ct {
                b = b.header(header::CONTENT_TYPE, c);
            }
            return Ok(add_security_headers(b.body(Full::new(resp_bytes)).unwrap()));
        }

        // Strict JSON-body path guard + session privacy on `sessions/fleet`, `sessions/ask-batch`,
        // `sessions/wait`, `exec`, `files/*`, and cross-session `sessions/{id}/input|ask`!
        let needs_body_guard = method == Method::POST
            && (route == "exec"
                || route == "sessions/fleet"
                || route == "sessions/ask-batch"
                || route == "sessions/wait"
                || (route.starts_with("files/") && route != "files/upload")
                || (parts.len() == 3
                    && parts[0] == "sessions"
                    && matches!(parts[2], "input" | "ask")));
        if needs_body_guard {
            let mut explicit_shared_session_access: Option<SessionAccess> = None;
            if parts.len() == 3 && parts[0] == "sessions" {
                let Some(acc) = state
                    .ensure_grant_session_access(grant_id, parts[1], &upstream)
                    .await
                else {
                    return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
                };
                if matches!(acc, SessionAccess::Shared { read_only: true }) {
                    return Ok(text_resp(
                        StatusCode::FORBIDDEN,
                        "shared session is read-only",
                    ));
                }
                explicit_shared_session_access = Some(acc);
            }
            let Ok(body) = req.into_body().collect().await else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let mut body_bytes = body.to_bytes();
            // Enforce strict session privacy on ask-batch / wait so a full_access grant
            // can never target or observe unshared owner session IDs (while seamlessly accessing
            // its own, child, and explicitly shared sessions by ID or name).
            if route == "sessions/ask-batch" || route == "sessions/wait" {
                if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&body_bytes) {
                    let mut owned_cache: Option<Vec<serde_json::Value>> = None;
                    let mut modified = false;

                    if route == "sessions/wait" {
                        let raw_sels: Vec<String> = v
                            .get("sessions")
                            .or_else(|| v.get("ids"))
                            .and_then(|x| x.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if raw_sels.is_empty() || raw_sels.iter().any(|s| s.trim() == "*") {
                            let owned = state.collect_sessions_json(&viewer, false).await;
                            let owned_ids: Vec<String> = owned
                                .iter()
                                .filter_map(|r| {
                                    r.get("id").and_then(|x| x.as_str()).map(str::to_string)
                                })
                                .collect();
                            if owned_ids.is_empty() {
                                return Ok(json_resp(
                                    StatusCode::OK,
                                    &serde_json::json!({
                                        "matched": false,
                                        "timed_out": true,
                                        "elapsed_ms": 0,
                                        "sessions": [],
                                    }),
                                ));
                            }
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert("sessions".into(), serde_json::json!(owned_ids));
                                obj.remove("ids");
                            }
                            modified = true;
                        } else {
                            let mut resolved_ids = Vec::with_capacity(raw_sels.len());
                            for sel in &raw_sels {
                                if state
                                    .ensure_grant_session_access(grant_id, sel, &upstream)
                                    .await
                                    .is_some()
                                {
                                    resolved_ids.push(sel.clone());
                                    continue;
                                }
                                if owned_cache.is_none() {
                                    owned_cache =
                                        Some(state.collect_sessions_json(&viewer, false).await);
                                }
                                let Some(matched) =
                                    match_owned_selector(owned_cache.as_deref().unwrap_or(&[]), sel)
                                else {
                                    return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
                                };
                                resolved_ids.push(matched);
                            }
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert("sessions".into(), serde_json::json!(resolved_ids));
                                obj.remove("ids");
                            }
                            modified = true;
                        }
                    }

                    if route == "sessions/ask-batch" {
                        if let Some(arr) = v.get_mut("prompts").and_then(|x| x.as_array_mut()) {
                            for item in arr.iter_mut() {
                                let sel = item
                                    .get("session")
                                    .or_else(|| item.get("id"))
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                if sel.is_empty() {
                                    return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
                                }
                                let resolved = if let Some(acc) = state
                                    .ensure_grant_session_access(grant_id, &sel, &upstream)
                                    .await
                                {
                                    if matches!(acc, SessionAccess::Shared { read_only: true }) {
                                        return Ok(text_resp(
                                            StatusCode::FORBIDDEN,
                                            "shared session is read-only",
                                        ));
                                    }
                                    sel
                                } else {
                                    if owned_cache.is_none() {
                                        owned_cache =
                                            Some(state.collect_sessions_json(&viewer, false).await);
                                    }
                                    let Some(matched) = match_owned_selector(
                                        owned_cache.as_deref().unwrap_or(&[]),
                                        &sel,
                                    ) else {
                                        return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
                                    };
                                    if matches!(
                                        state.grant_session_access(grant_id, &matched),
                                        Some(SessionAccess::Shared { read_only: true })
                                    ) {
                                        return Ok(text_resp(
                                            StatusCode::FORBIDDEN,
                                            "shared session is read-only",
                                        ));
                                    }
                                    matched
                                };
                                if let Some(obj) = item.as_object_mut() {
                                    obj.insert("session".into(), serde_json::json!(resolved));
                                }
                                modified = true;
                            }
                        }
                    }

                    if modified {
                        if let Ok(encoded) = serde_json::to_vec(&v) {
                            body_bytes = Bytes::from(encoded);
                        }
                    }
                }
            }
            let action = if route == "exec" {
                "exec"
            } else if route == "sessions/fleet" {
                "session_create"
            } else if route.starts_with("files/") {
                "file_write"
            } else {
                "session_command"
            };
            // Skip path-guard prompt on direct input/ask to a session explicitly shared with this grant.
            let skip_guard = matches!(
                explicit_shared_session_access,
                Some(SessionAccess::Shared { read_only: false })
            );
            if !skip_guard {
                if let Some(resp) =
                    check_json_path_guard(&state, grant_id, route, &body_bytes, action)
                {
                    return Ok(resp);
                }
            }
            let target_uri = match &raw_query {
                Some(q) => format!("/api/{route}?{q}"),
                None => format!("/api/{route}"),
            };
            let Ok((st, ct, mut resp_bytes)) = unix_raw_call(
                &upstream,
                Method::POST,
                &target_uri,
                &[
                    ("X-Srv-Role", "owner"),
                    ("X-Srv-Viewer", grant_id.as_str()),
                    ("Content-Type", "application/json"),
                ],
                body_bytes,
                Duration::from_secs(60),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            if route == "sessions/fleet" && st.is_success() {
                if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&resp_bytes) {
                    let mut changed = false;
                    for (sid, _) in extract_created_session_ids(&v) {
                        state.record_grant_session(&sid, grant_id);
                        state.route_cache.insert(sid, upstream.clone());
                        changed = true;
                    }
                    for key in ["results", "sessions"] {
                        if let Some(arr) = v.get_mut(key).and_then(|x| x.as_array_mut()) {
                            for item in arr.iter_mut() {
                                strip_worker_field(item);
                            }
                        }
                    }
                    if let Ok(clean_bytes) = serde_json::to_vec(&v) {
                        resp_bytes = Bytes::from(clean_bytes);
                    }
                    if changed {
                        state.notify_events();
                    }
                }
            }
            let mut b = Response::builder().status(st);
            if let Some(c) = ct {
                b = b.header(header::CONTENT_TYPE, c);
            }
            return Ok(add_security_headers(b.body(Full::new(resp_bytes)).unwrap()));
        }

        if parts.len() == 3 && parts[0] == "sessions" && parts[2] == "name" && method == Method::POST
        {
            let sid = parts[1];
            let Some(acc) = state
                .ensure_grant_session_access(grant_id, sid, &upstream)
                .await
            else {
                return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
            };
            if matches!(acc, SessionAccess::Shared { read_only: true }) {
                return Ok(text_resp(
                    StatusCode::FORBIDDEN,
                    "shared session is read-only",
                ));
            }
            let Ok(body) = req.into_body().collect().await else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let target_uri = format!("/api/sessions/{sid}/name");
            let Ok((st, ct, mut resp_bytes)) = unix_raw_call(
                &upstream,
                Method::POST,
                &target_uri,
                &[
                    ("X-Srv-Role", "owner"),
                    ("X-Srv-Viewer", grant_id.as_str()),
                    ("Content-Type", "application/json"),
                ],
                body.to_bytes(),
                Duration::from_secs(10),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            if st.is_success() {
                if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&resp_bytes) {
                    strip_worker_field(&mut v);
                    if let Ok(clean_bytes) = serde_json::to_vec(&v) {
                        resp_bytes = Bytes::from(clean_bytes);
                    }
                }
                state.notify_events();
            }
            let mut b = Response::builder().status(st);
            if let Some(c) = ct {
                b = b.header(header::CONTENT_TYPE, c);
            }
            return Ok(add_security_headers(b.body(Full::new(resp_bytes)).unwrap()));
        }

        if parts.len() == 2 && parts[0] == "session-access" {
            let sid = parts[1];
            if state
                .ensure_grant_session_access(grant_id, sid, &upstream)
                .await
                .is_none()
            {
                return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
            }
        }

        if route == "inbox/wait" && method == Method::POST {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let mut body_bytes = body.to_bytes();
            if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&body_bytes) {
                let owned = state.collect_sessions_json(&viewer, false).await;
                let owned_ids: std::collections::HashSet<String> = owned
                    .iter()
                    .filter_map(|r| r.get("id").and_then(|x| x.as_str()).map(str::to_string))
                    .collect();
                let req_parent = v
                    .get("parent_session")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !req_parent.is_empty() && !owned_ids.contains(&req_parent) {
                    return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
                }
                let req_children: Vec<String> = v
                    .get("child_ids")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .filter(|id| owned_ids.contains(id))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(obj) = v.as_object_mut() {
                    if req_parent.is_empty() && req_children.is_empty() {
                        let all_owned: Vec<String> = owned_ids.into_iter().collect();
                        obj.insert("child_ids".into(), serde_json::json!(all_owned));
                    } else {
                        obj.insert("child_ids".into(), serde_json::json!(req_children));
                    }
                }
                if let Ok(enc) = serde_json::to_vec(&v) {
                    body_bytes = Bytes::from(enc);
                }
            }
            let Ok((st, ct, resp_bytes)) = unix_raw_call(
                &upstream,
                Method::POST,
                "/api/inbox/wait",
                &[
                    ("X-Srv-Role", "owner"),
                    ("X-Srv-Viewer", grant_id.as_str()),
                    ("Content-Type", "application/json"),
                ],
                body_bytes,
                Duration::from_secs(130),
            )
            .await
            else {
                return Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable"));
            };
            let mut b = Response::builder().status(st);
            if let Some(c) = ct {
                b = b.header(header::CONTENT_TYPE, c);
            }
            return Ok(add_security_headers(b.body(Full::new(resp_bytes)).unwrap()));
        }

        if parts.len() >= 3 && parts[0] == "sessions" {
            let sid = parts[1];
            let Some(acc) = state
                .ensure_grant_session_access(grant_id, sid, &upstream)
                .await
            else {
                return Ok(text_resp(StatusCode::NOT_FOUND, "not found"));
            };
            if let SessionAccess::Shared { read_only } = acc {
                if parts[2] == "close" {
                    return Ok(text_resp(
                        StatusCode::FORBIDDEN,
                        "only the session owner can terminate a shared session",
                    ));
                }
                if read_only && method != Method::GET && method != Method::HEAD {
                    return Ok(text_resp(
                        StatusCode::FORBIDDEN,
                        "shared session is read-only",
                    ));
                }
            }
        }
    }

    // IsolatedGrant HTTP `GET /api/sessions` merges any owner sessions explicitly shared with it.
    if matches!(viewer, Viewer::IsolatedGrant { .. }) {
        if route == "sessions" && method == Method::GET {
            let preview = raw_query
                .as_deref()
                .map(|q| q.contains("preview=1"))
                .unwrap_or(false);
            let rows = state.collect_sessions_json(&viewer, preview).await;
            return Ok(json_resp(StatusCode::OK, &rows));
        }
    }

    let mut proxy_shared_read_only = false;
    let mut proxy_force_owner_role = false;
    if let Some(gid) = viewer.grant_id() {
        let target_sid = if parts.len() >= 3 && parts[0] == "sessions" {
            Some(parts[1])
        } else if parts.len() == 2 && parts[0] == "session-access" {
            Some(parts[1])
        } else {
            None
        };
        if let Some(sid) = target_sid {
            if let Some(SessionAccess::Shared { read_only }) =
                state.grant_session_access(gid, sid)
            {
                let grant_ro = state
                    .grants
                    .snapshot()
                    .get(gid)
                    .map(|g| g.read_only)
                    .unwrap_or(false);
                let eff_ro = read_only || grant_ro;
                if parts.len() == 3 && parts[2] == "close" {
                    return Ok(text_resp(
                        StatusCode::FORBIDDEN,
                        "only the session owner can terminate a shared session",
                    ));
                }
                if eff_ro && method != Method::GET && method != Method::HEAD {
                    return Ok(text_resp(
                        StatusCode::FORBIDDEN,
                        "shared session is read-only",
                    ));
                }
                proxy_shared_read_only = eff_ro;
                if matches!(viewer, Viewer::IsolatedGrant { .. }) {
                    if let Some(owner_up) = &state.cfg.owner_upstream {
                        upstream = owner_up.clone();
                        proxy_force_owner_role = true;
                    }
                }
            }
        }
    }

    // Use SessionRouteCache for `/api/sessions/{sid}/*` lookups
    if !proxy_force_owner_role && parts.len() >= 3 && parts[0] == "sessions" {
        if let Some(cached) = state.route_cache.get(parts[1]) {
            upstream = cached;
        }
    }

    let target_uri = match &raw_query {
        Some(q) => format!("/api/{route}?{q}"),
        None => format!("/api/{route}"),
    };
    let viewer_id_hdr = if viewer.is_owner_level() || proxy_force_owner_role {
        ""
    } else {
        viewer.grant_id().unwrap_or("")
    };
    let mut extra: Vec<(&str, &str)> = vec![
        (
            "X-Srv-Role",
            if proxy_force_owner_role {
                "owner"
            } else {
                viewer.role_str()
            },
        ),
        ("X-Srv-Viewer", viewer_id_hdr),
    ];
    if proxy_shared_read_only {
        extra.push(("X-Srv-Read-Only", "1"));
    }
    let policy_json: Option<String> = match &viewer {
        Viewer::IsolatedGrant { grant_id, .. } => state
            .grants
            .snapshot()
            .get(grant_id)
            .and_then(|g| {
                serde_json::to_string(&serde_json::json!({
                    "read_only": g.read_only,
                    "allow_shell": g.allow_shell,
                    "allowed_agents": g.allowed_agents,
                    "allowed_dirs": g.allowed_dirs,
                    "max_sessions": g.max_sessions,
                }))
                .ok()
            }),
        _ => None,
    };
    if let Some(ref pj) = policy_json {
        extra.push(("X-Srv-Policy", pj.as_str()));
    }

    let is_close = method == Method::POST && parts.len() == 3 && parts[0] == "sessions" && parts[2] == "close";
    let sid_to_clean = if is_close { Some(parts[1].to_string()) } else { None };

    match proxy_unix_request(&upstream, req, &target_uri, &extra).await {
        Ok(resp) => {
            if let Some(sid) = sid_to_clean {
                state.route_cache.remove(&sid);
                state.delete_grant_session(&sid);
                state.delete_session_shares(&sid);
                state.notify_events();
            }
            Ok(add_security_headers(resp))
        }
        Err(_) => Ok(text_resp(StatusCode::BAD_GATEWAY, "upstream unavailable")),
    }
}

async fn handle_admin_access_requests(
    state: &GatewayState,
    method: Method,
    sub: &str,
    req: Request<Incoming>,
) -> Response<RespBody> {
    let segs: Vec<&str> = sub
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    match (method, segs.as_slice()) {
        (Method::GET, []) => json_resp(
            StatusCode::OK,
            &serde_json::json!({
                "requests": state.path_guard.list_all(),
                "protected_paths": state.path_guard.protected_paths(),
            }),
        ),
        (Method::POST, [id, "decide"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct DecideReq {
                decision: String,
                #[serde(default)]
                ttl_sec: i64,
            }
            let Ok(dr) = serde_json::from_slice::<DecideReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            let Some(updated) = state.path_guard.decide(id, &dr.decision) else {
                return text_resp(StatusCode::NOT_FOUND, "access request not found");
            };
            let exp = if dr.ttl_sec > 0 {
                now_unix() + dr.ttl_sec
            } else {
                0
            };
            if updated.status == "approved_read" {
                let _ = state.grants.set_path_grant(
                    &updated.grant_id,
                    &updated.protected_root,
                    "read_only",
                    exp,
                );
            } else if updated.status == "approved_full" {
                let _ = state.grants.set_path_grant(
                    &updated.grant_id,
                    &updated.protected_root,
                    "full",
                    exp,
                );
            }
            state.notify_events();
            json_resp(StatusCode::OK, &updated)
        }
        _ => text_resp(StatusCode::NOT_FOUND, "not found"),
    }
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_null_true<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(true))
}

fn deserialize_double_option<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<T>::deserialize(deserializer)?))
}

async fn handle_admin_grants(
    state: &GatewayState,
    method: Method,
    sub: &str,
    raw_query: Option<&str>,
    req: Request<Incoming>,
) -> Response<RespBody> {
    let segs: Vec<&str> = sub
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    match (method, segs.as_slice()) {
        (Method::GET, []) => {
            let snap = state.grants.snapshot();
            let views: Vec<GrantViewOut> =
                snap.list().iter().map(|g| state.make_grant_view(g)).collect();
            json_resp(StatusCode::OK, &views)
        }
        (Method::POST, []) => {
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct CreateReq {
                id: String,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                label: String,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                full_access: bool,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                read_only: bool,
                #[serde(default = "d_true", deserialize_with = "deserialize_null_true")]
                allow_desktop: bool,
                #[serde(default = "d_true", deserialize_with = "deserialize_null_true")]
                allow_web: bool,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                allow_shell: bool,
                #[serde(default)]
                allowed_agents: Option<Vec<String>>,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                isolated_agents: Vec<String>,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                allowed_dirs: Vec<String>,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                max_sessions: i32,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                memory_mb: i32,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                cpu_percent: i32,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                expires_at: i64,
            }
            fn d_true() -> bool {
                true
            }
            let Ok(creq) = serde_json::from_slice::<CreateReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            let allowed_agents = if creq.full_access {
                None
            } else {
                creq.allowed_agents.filter(|v| !v.is_empty())
            };
            let gr = Grant {
                id: creq.id,
                label: creq.label,
                token: random_hex(24),
                token_version: 1,
                status: "active".into(),
                full_access: creq.full_access,
                read_only: if creq.full_access { false } else { creq.read_only },
                allow_desktop: creq.allow_desktop,
                allow_web: creq.allow_web,
                allow_shell: if creq.full_access { true } else { creq.allow_shell },
                allowed_agents,
                isolated_agents: if creq.full_access {
                    Vec::new()
                } else {
                    creq.isolated_agents
                },
                allowed_dirs: if creq.full_access {
                    Vec::new()
                } else {
                    creq.allowed_dirs
                },
                max_sessions: if creq.full_access { 0 } else { creq.max_sessions },
                memory_mb: if creq.full_access { 0 } else { creq.memory_mb },
                cpu_percent: if creq.full_access { 0 } else { creq.cpu_percent },
                expires_at: creq.expires_at,
                ..Default::default()
            };
            let Ok(saved) = state.grants.upsert(gr) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid grant");
            };
            let saved = state
                .grants
                .issue_invite(&saved.id, DEFAULT_INVITE_TTL_SECS)
                .unwrap_or(saved);
            state.notify_events();
            json_resp(StatusCode::CREATED, &state.make_grant_view(&saved))
        }
        (Method::PATCH, [id]) => {
            let Some(mut gr) = state.grants.snapshot().get(id).map(|g| (**g).clone()) else {
                return text_resp(StatusCode::NOT_FOUND, "grant not found");
            };
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct PatchReq {
                label: Option<String>,
                status: Option<String>,
                full_access: Option<bool>,
                read_only: Option<bool>,
                allow_desktop: Option<bool>,
                allow_web: Option<bool>,
                allow_shell: Option<bool>,
                #[serde(default, deserialize_with = "deserialize_double_option")]
                allowed_agents: Option<Option<Vec<String>>>,
                #[serde(default, deserialize_with = "deserialize_double_option")]
                isolated_agents: Option<Option<Vec<String>>>,
                #[serde(default, deserialize_with = "deserialize_double_option")]
                allowed_dirs: Option<Option<Vec<String>>>,
                max_sessions: Option<i32>,
                memory_mb: Option<i32>,
                cpu_percent: Option<i32>,
                expires_at: Option<i64>,
            }
            let Ok(preq) = serde_json::from_slice::<PatchReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            if let Some(v) = preq.label { gr.label = v; }
            if let Some(v) = preq.status { gr.status = v; }
            if let Some(v) = preq.full_access { gr.full_access = v; }
            if let Some(v) = preq.read_only { gr.read_only = v; }
            if let Some(v) = preq.allow_desktop { gr.allow_desktop = v; }
            if let Some(v) = preq.allow_web { gr.allow_web = v; }
            if let Some(v) = preq.allow_shell { gr.allow_shell = v; }
            if let Some(opt_agents) = preq.allowed_agents {
                gr.allowed_agents = opt_agents.filter(|v| !v.is_empty());
            }
            if let Some(opt_iso) = preq.isolated_agents {
                gr.isolated_agents = opt_iso.unwrap_or_default();
            }
            if let Some(opt_dirs) = preq.allowed_dirs {
                gr.allowed_dirs = opt_dirs.unwrap_or_default();
            }
            if let Some(v) = preq.max_sessions { gr.max_sessions = v; }
            if let Some(v) = preq.memory_mb { gr.memory_mb = v; }
            if let Some(v) = preq.cpu_percent { gr.cpu_percent = v; }
            if let Some(v) = preq.expires_at { gr.expires_at = v; }
            if gr.full_access {
                gr.read_only = false;
                gr.allow_shell = true;
                gr.allowed_agents = None;
                gr.isolated_agents.clear();
                gr.allowed_dirs.clear();
                gr.max_sessions = 0;
                gr.memory_mb = 0;
                gr.cpu_percent = 0;
            }
            match state.grants.upsert(gr) {
                Ok(saved) => {
                    state.notify_events();
                    json_resp(StatusCode::OK, &state.make_grant_view(&saved))
                }
                Err(_) => text_resp(StatusCode::BAD_REQUEST, "invalid patch"),
            }
        }
        (Method::POST, [id, "kick"]) => {
            if state.grants.snapshot().get(id).is_none() {
                return text_resp(StatusCode::NOT_FOUND, "grant not found");
            }
            if let Some(admin) = &state.admin {
                let _ = admin.kick(id).await;
            }
            state.notify_events();
            text_resp(StatusCode::NO_CONTENT, "")
        }
        (Method::POST, [id, "rotate"]) => {
            let Some(mut gr) = state.grants.snapshot().get(id).map(|g| (**g).clone()) else {
                return text_resp(StatusCode::NOT_FOUND, "grant not found");
            };
            gr.token = random_hex(24);
            gr.token_version += 1;
            gr.devices.clear();
            gr.pending_invite = None;
            match state.grants.upsert(gr) {
                Ok(saved) => {
                    let saved = state
                        .grants
                        .issue_invite(&saved.id, DEFAULT_INVITE_TTL_SECS)
                        .unwrap_or(saved);
                    json_resp(StatusCode::OK, &state.make_grant_view(&saved))
                }
                Err(_) => text_resp(StatusCode::INTERNAL_SERVER_ERROR, "rotate failed"),
            }
        }
        (Method::POST, [id, "invite"]) => {
            match state.grants.issue_invite(id, DEFAULT_INVITE_TTL_SECS) {
                Ok(saved) => json_resp(StatusCode::OK, &state.make_grant_view(&saved)),
                Err(_) => text_resp(StatusCode::NOT_FOUND, "grant not found"),
            }
        }
        (Method::GET, [id, "qr.svg"]) => {
            let snap = state.grants.snapshot();
            let Some(gr) = snap.get(id) else {
                return text_resp(StatusCode::NOT_FOUND, "grant not found");
            };
            let url = match &gr.pending_invite {
                Some(inv) if inv.is_valid(now_unix()) => {
                    format!("https://{}/join/{}", state.cfg.domain, inv.code)
                }
                _ => format!("https://{}/", state.cfg.domain),
            };
            let Ok(code) = QrCode::new(url.as_bytes()) else {
                return text_resp(StatusCode::INTERNAL_SERVER_ERROR, "qr error");
            };
            let svg_str = code
                .render::<svg::Color>()
                .min_dimensions(200, 200)
                .dark_color(svg::Color("#111"))
                .light_color(svg::Color("#fff"))
                .build();
            add_security_headers(
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/svg+xml")
                    .body(Full::new(Bytes::from(svg_str)))
                    .unwrap(),
            )
        }
        (Method::DELETE, [id, "devices", dev_id]) => {
            match state.grants.revoke_device(id, dev_id) {
                Ok(Some(saved)) => {
                    state.notify_events();
                    json_resp(StatusCode::OK, &state.make_grant_view(&saved))
                }
                _ => text_resp(StatusCode::NOT_FOUND, "device not found"),
            }
        }
        (Method::DELETE, [id, "paths"]) => {
            let path = raw_query
                .and_then(|q| {
                    parse_query_pairs(q)
                        .into_iter()
                        .find(|(k, _)| k == "path")
                        .map(|(_, v)| v)
                })
                .unwrap_or_default();
            match state.grants.revoke_path_grant(id, &path) {
                Ok(Some(saved)) => {
                    state.notify_events();
                    json_resp(StatusCode::OK, &state.make_grant_view(&saved))
                }
                _ => text_resp(StatusCode::NOT_FOUND, "path grant not found"),
            }
        }
        (Method::POST, [id, "paths"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct PathGrantReq {
                path: String,
                mode: String,
                #[serde(default)]
                ttl_sec: i64,
            }
            let Ok(pgr) = serde_json::from_slice::<PathGrantReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            let exp = if pgr.ttl_sec > 0 {
                now_unix() + pgr.ttl_sec
            } else {
                0
            };
            match state.grants.set_path_grant(id, &pgr.path, &pgr.mode, exp) {
                Ok(Some(saved)) => {
                    state.notify_events();
                    json_resp(StatusCode::OK, &state.make_grant_view(&saved))
                }
                _ => text_resp(StatusCode::BAD_REQUEST, "invalid path grant"),
            }
        }
        (Method::DELETE, [id]) => {
            if state.grants.delete(id).unwrap_or(false) {
                state.delete_shares_for_grant(id);
                state.notify_events();
                return text_resp(StatusCode::NO_CONTENT, "");
            }
            text_resp(StatusCode::NOT_FOUND, "grant not found")
        }
        _ => text_resp(StatusCode::NOT_FOUND, "not found"),
    }
}

async fn handle_admin_session_shares(
    state: &GatewayState,
    method: Method,
    sub: &str,
    req: Request<Incoming>,
) -> Response<RespBody> {
    let segs: Vec<&str> = sub
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    match (method, segs.as_slice()) {
        (Method::GET, [sid, "shares"]) => {
            let shares = state.session_shares_for(sid);
            json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "session_id": sid,
                    "shares": shares,
                }),
            )
        }
        (Method::PUT, [sid, "shares"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct PutSharesReq {
                #[serde(default, deserialize_with = "deserialize_null_default")]
                shares: Vec<SessionShareEntry>,
            }
            let Ok(parsed) = serde_json::from_slice::<PutSharesReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            let shares = state.set_session_shares(sid, parsed.shares);
            json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "session_id": sid,
                    "shares": shares,
                }),
            )
        }
        (Method::POST, [sid, "shares"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid body");
            };
            #[derive(Deserialize)]
            struct ToggleShareReq {
                grant_id: String,
                enabled: bool,
                #[serde(default)]
                read_only: bool,
            }
            let Ok(parsed) = serde_json::from_slice::<ToggleShareReq>(&body.to_bytes()) else {
                return text_resp(StatusCode::BAD_REQUEST, "invalid JSON");
            };
            if !valid_worker_id(&parsed.grant_id)
                || state.grants.snapshot().get(&parsed.grant_id).is_none()
            {
                return text_resp(StatusCode::NOT_FOUND, "grant not found");
            }
            let shares = state.toggle_session_share(
                sid,
                &parsed.grant_id,
                parsed.enabled,
                parsed.read_only,
            );
            json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "session_id": sid,
                    "shares": shares,
                }),
            )
        }
        _ => text_resp(StatusCode::NOT_FOUND, "not found"),
    }
}

/// Runs the pure-Rust gateway bound to `addr`, returning the actual bound `SocketAddr` + task handle.
pub async fn spawn_gateway(
    addr: SocketAddr,
    state: Arc<GatewayState>,
) -> Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let handle = tokio::spawn(async move {
        let mut builder = hyper_util::server::conn::auto::Builder::new(
            hyper_util::rt::TokioExecutor::new(),
        );
        builder.http1().half_close(true);
        builder
            .http2()
            .adaptive_window(true)
            .initial_stream_window_size(4 * 1024 * 1024)
            .initial_connection_window_size(8 * 1024 * 1024);
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let _ = stream.set_nodelay(true);
            let io = TokioIo::new(stream);
            let st = state.clone();
            let b = builder.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req| handle_request(st.clone(), req));
                let _ = b.serve_connection_with_upgrades(io, svc).await;
            });
        }
    });
    Ok((local_addr, handle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pty_worker::{spawn_worker_unix, PtyHub};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    async fn http_req(addr: SocketAddr, raw: &str) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(raw.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8_lossy(&out).to_string()
    }

    #[tokio::test]
    async fn rust_gateway_end_to_end_unix_pty_privacy_invites_and_assets() {
        let worker_sock = std::env::temp_dir().join(format!(
            "srv-core-gw-e2e-worker-{}.sock",
            std::process::id()
        ));
        let hub = PtyHub::new(std::env::temp_dir());
        let worker_handle = spawn_worker_unix(worker_sock.clone(), hub.clone())
            .await
            .unwrap();

        let store = Arc::new(GrantStore::from_grants_in_memory(vec![]));
        let state = GatewayState::new(
            GatewayConfig {
                domain: "srv.test".into(),
                owner_key: "owner-secret-key".into(),
                signing_secret: "signing-secret-key".into(),
                owner_upstream: Some(worker_sock.clone()),
                ..Default::default()
            },
            store,
        );
        let (addr, handle) = spawn_gateway("127.0.0.1:0".parse().unwrap(), state)
            .await
            .unwrap();

        // 0. Public /join/TEST-1234 serves embedded join.html
        let join_html = http_req(
            addr,
            "GET /join/TEST-1234 HTTP/1.1\r\nHost: srv.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(join_html.starts_with("HTTP/1.1 200"), "join page: {join_html}");
        assert!(join_html.contains("join.js"));

        // 1. Owner spawns a private PTY session through the gateway -> Unix PTY worker!
        let spawn_owner = r#"{"agent":"shell","name":"owner-private"}"#;
        let owner_sess_resp = http_req(
            addr,
            &format!(
                "POST /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                spawn_owner.len(),
                spawn_owner
            ),
        )
        .await;
        assert!(owner_sess_resp.starts_with("HTTP/1.1 200"), "owner spawn: {owner_sess_resp}");
        let owner_sess: serde_json::Value =
            serde_json::from_str(owner_sess_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let owner_sid = owner_sess["id"].as_str().unwrap();

        // 2. Owner creates a full_access grant (`hydro`) using exact Desktop/Web payload
        //    (including `"allowed_agents": null` and empty arrays) and claims its one-time invite.
        let body = r#"{"id":"hydro","label":"hydrotool","full_access":true,"read_only":false,"allow_desktop":true,"allow_web":true,"allow_shell":true,"allowed_agents":null,"isolated_agents":[],"allowed_dirs":[],"max_sessions":0,"memory_mb":0,"cpu_percent":0,"expires_at":0}"#;
        let create = http_req(
            addr,
            &format!(
                "POST /api/admin/grants HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            ),
        )
        .await;
        assert!(create.starts_with("HTTP/1.1 201"), "create resp: {create}");
        let created: serde_json::Value =
            serde_json::from_str(create.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let code = created["invite_code"].as_str().unwrap();

        // Also verify PATCH can restrict allowed_agents and then clear back to All Agents via `null`
        let dev_body = r#"{"id":"devnull","label":"Dev","full_access":false,"read_only":false,"allow_desktop":true,"allow_web":true,"allow_shell":true,"allowed_agents":["claude"],"isolated_agents":["codex"],"allowed_dirs":["/tmp"],"max_sessions":2,"memory_mb":2048,"cpu_percent":100}"#;
        let dev_create = http_req(
            addr,
            &format!(
                "POST /api/admin/grants HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                dev_body.len(),
                dev_body
            ),
        )
        .await;
        assert!(dev_create.starts_with("HTTP/1.1 201"), "dev create resp: {dev_create}");
        let dev_created: serde_json::Value =
            serde_json::from_str(dev_create.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(dev_created["allowed_agents"], serde_json::json!(["claude"]));
        assert_eq!(dev_created["isolated_agents"], serde_json::json!(["codex"]));

        let patch_clear = r#"{"allowed_agents":null,"isolated_agents":null}"#;
        let dev_patch = http_req(
            addr,
            &format!(
                "PATCH /api/admin/grants/devnull HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                patch_clear.len(),
                patch_clear
            ),
        )
        .await;
        assert!(dev_patch.starts_with("HTTP/1.1 200"), "dev patch resp: {dev_patch}");
        let dev_patched: serde_json::Value =
            serde_json::from_str(dev_patch.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert!(dev_patched.get("allowed_agents").is_none(), "expected allowed_agents cleared: {dev_patched}");
        assert!(dev_patched.get("isolated_agents").is_none(), "expected isolated_agents cleared: {dev_patched}");

        // QR SVG works
        let qr = http_req(
            addr,
            "GET /api/admin/grants/hydro/qr.svg HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(qr.starts_with("HTTP/1.1 200") && qr.contains("<svg"), "qr resp: {qr}");

        let claim_body = format!(r#"{{"code":"{code}","channel":"desktop","device_name":"Mac"}}"#);
        let claim = http_req(
            addr,
            &format!(
                "POST /api/invite/claim HTTP/1.1\r\nHost: srv.test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                claim_body.len(),
                claim_body
            ),
        )
        .await;
        assert!(claim.starts_with("HTTP/1.1 200"), "claim resp: {claim}");
        let claimed: serde_json::Value =
            serde_json::from_str(claim.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let dev_tok = claimed["token"].as_str().unwrap();
        let dev_id = claimed["device_id"].as_str().unwrap();

        // Companion channel: claiming Desktop leaves Web open once; after Web claims, code burns completely
        // and an already-signed-in Web session can mint a fresh desktop-only handoff link.
        let web_claim_body = format!(r#"{{"code":"{code}","channel":"web","device_name":"Chrome"}}"#);
        let web_claim = http_req(
            addr,
            &format!(
                "POST /api/invite/claim HTTP/1.1\r\nHost: srv.test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                web_claim_body.len(),
                web_claim_body
            ),
        )
        .await;
        assert!(web_claim.starts_with("HTTP/1.1 200"), "companion web claim resp: {web_claim}");
        let cookie_val = web_claim
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().split(';').next().unwrap_or("").to_string())
            .expect("expected Set-Cookie header");

        // Unauthenticated lookup of burned code now returns 404.
        let burned_anon = http_req(
            addr,
            &format!("GET /api/invite/{code} HTTP/1.1\r\nHost: srv.test\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(burned_anon.starts_with("HTTP/1.1 404"), "expected 404 after both channels burned: {burned_anon}");

        // Authenticated Web browser visiting burned code gets already_signed_in + desktop handoff capability.
        let signed_lookup = http_req(
            addr,
            &format!(
                "GET /api/invite/{code} HTTP/1.1\r\nHost: srv.test\r\nCookie: {cookie_val}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(signed_lookup.starts_with("HTTP/1.1 200"), "signed lookup resp: {signed_lookup}");
        let signed_v: serde_json::Value =
            serde_json::from_str(signed_lookup.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(signed_v["already_signed_in"].as_bool(), Some(true));
        assert_eq!(signed_v["can_handoff_desktop"].as_bool(), Some(true));

        let handoff = http_req(
            addr,
            &format!(
                "POST /api/invite/desktop-handoff HTTP/1.1\r\nHost: srv.test\r\nCookie: {cookie_val}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(handoff.starts_with("HTTP/1.1 200"), "handoff resp: {handoff}");
        let handoff_v: serde_json::Value =
            serde_json::from_str(handoff.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let handoff_code = handoff_v["code"].as_str().unwrap();
        assert!(handoff_v["deep_link"].as_str().unwrap().starts_with("srv://join?host=srv.test&code="));
        let handoff_claim_body =
            format!(r#"{{"code":"{handoff_code}","channel":"desktop","device_name":"WinDesktop"}}"#);
        let handoff_claim = http_req(
            addr,
            &format!(
                "POST /api/invite/claim HTTP/1.1\r\nHost: srv.test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                handoff_claim_body.len(),
                handoff_claim_body
            ),
        )
        .await;
        assert!(handoff_claim.starts_with("HTTP/1.1 200"), "handoff desktop claim resp: {handoff_claim}");

        // 3. STRICT OWNER PRIVACY: full_access worker MUST NOT see or read owner's PTY!
        let worker_list = http_req(
            addr,
            &format!(
                "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(worker_list.starts_with("HTTP/1.1 200"));
        assert_eq!(worker_list.split("\r\n\r\n").nth(1).unwrap().trim(), "[]");

        let hijack = http_req(
            addr,
            &format!(
                "GET /api/sessions/{owner_sid}/output HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(hijack.starts_with("HTTP/1.1 404"), "owner privacy leak! {hijack}");

        // 4. Worker spawns its own PTY & runs /api/exec through gateway
        let spawn_w = r#"{"agent":"shell","name":"hydro-own"}"#;
        let w_sess_resp = http_req(
            addr,
            &format!(
                "POST /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                spawn_w.len(),
                spawn_w
            ),
        )
        .await;
        assert!(w_sess_resp.starts_with("HTTP/1.1 200"));
        let w_sess: serde_json::Value =
            serde_json::from_str(w_sess_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let w_sid = w_sess["id"].as_str().unwrap();

        let worker_list2 = http_req(
            addr,
            &format!(
                "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        let w_rows: Vec<serde_json::Value> =
            serde_json::from_str(worker_list2.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(w_rows.len(), 1);
        assert_eq!(w_rows[0]["id"].as_str().unwrap(), w_sid);

        // 5. Admin routes denied to full_access worker (404), device revoke -> instant 401
        let admin_denied = http_req(
            addr,
            &format!(
                "GET /api/admin/grants HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(admin_denied.starts_with("HTTP/1.1 404"));

        let rev = http_req(
            addr,
            &format!(
                "DELETE /api/admin/grants/hydro/devices/{dev_id} HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(rev.starts_with("HTTP/1.1 200"));

        let after = http_req(
            addr,
            &format!(
                "GET /api/system/stats HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {dev_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(after.starts_with("HTTP/1.1 401"));

        // Clean up live PTYs
        hub.close(owner_sid);
        hub.close(w_sid);
        handle.abort();
        worker_handle.abort();
        let _ = std::fs::remove_file(&worker_sock);
    }

    #[tokio::test]
    async fn grant_parent_session_children_and_grandchildren_are_visible_to_parent_owner_and_root() {
        let worker_sock = std::env::temp_dir().join(format!(
            "srv-core-gw-parent-inherit-{}.sock",
            std::process::id()
        ));
        let hub = PtyHub::new(std::env::temp_dir());
        let worker_handle = spawn_worker_unix(worker_sock.clone(), hub.clone())
            .await
            .unwrap();

        let store = Arc::new(GrantStore::from_grants_in_memory(vec![Grant {
            id: "hydro".into(),
            label: "Hydro".into(),
            token: "hydro-bearer-token-123456789012".into(),
            token_version: 1,
            status: "active".into(),
            full_access: true,
            allow_desktop: true,
            allow_web: true,
            allow_shell: true,
            ..Default::default()
        }]));
        let state = GatewayState::new(
            GatewayConfig {
                domain: "srv.test".into(),
                owner_key: "owner-secret-key".into(),
                signing_secret: "signing-secret-key".into(),
                owner_upstream: Some(worker_sock.clone()),
                ..Default::default()
            },
            store,
        );
        let (addr, handle) = spawn_gateway("127.0.0.1:0".parse().unwrap(), state)
            .await
            .unwrap();
        let hydro_tok = "hydro-bearer-token-123456789012";

        // 1. Root Owner spawns a private PTY session; hydro spawns parent PTY session
        let post_json = |tok: &'static str, path: String, extra_hdr: String, body: String| async move {
            http_req(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {tok}\r\n{extra_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ),
            )
            .await
        };

        let owner_resp = post_json(
            "owner-secret-key",
            "/api/sessions".into(),
            String::new(),
            r#"{"agent":"shell","name":"owner-private"}"#.into(),
        )
        .await;
        assert!(owner_resp.starts_with("HTTP/1.1 200"), "owner spawn: {owner_resp}");
        let owner_sid = serde_json::from_str::<serde_json::Value>(
            owner_resp.split("\r\n\r\n").nth(1).unwrap(),
        )
        .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let hydro_resp = post_json(
            hydro_tok,
            "/api/sessions".into(),
            String::new(),
            r#"{"agent":"shell","name":"hydro-parent"}"#.into(),
        )
        .await;
        assert!(hydro_resp.starts_with("HTTP/1.1 200"), "hydro spawn: {hydro_resp}");
        let hydro_json: serde_json::Value =
            serde_json::from_str(hydro_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let hydro_parent_sid = hydro_json["id"].as_str().unwrap().to_string();
        assert!(
            hydro_json.get("worker").is_none(),
            "worker field must be stripped for FullAccessGrant's own session: {hydro_json}"
        );

        // Helper: run a raw Unix-socket POST inside a live PTY shell with ZERO extra headers!
        let sock_str = worker_sock.to_string_lossy().to_string();
        let spawn_from_inside_pty = |sess: Arc<crate::pty_worker::PtySession>, api_path: &str, json_payload: &str, marker: &str| {
            let cmd = format!(
                r#"python3 -c 'import socket; s=socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.connect("{sock_str}"); b=b"""{json_payload}"""; req=f"POST {api_path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {{len(b)}}\r\nConnection: close\r\n\r\n".encode()+b; s.sendall(req); print("{marker}:" + s.recv(65536).decode(errors="ignore").splitlines()[-1])'"#
            );
            sess.write_input("prompt", &cmd, "").unwrap();
        };

        // 2. Inside `hydro-parent` PTY, spawn a child session directly on worker_sock (bypassing gateway!)
        let parent_pty = hub.get(&hydro_parent_sid).unwrap();
        spawn_from_inside_pty(
            parent_pty.clone(),
            "/api/sessions",
            r#"{"agent":"shell","name":"hydro-child-direct"}"#,
            "CHILD_CREATED",
        );

        let mut child_sid = String::new();
        for _ in 0..80 {
            if let Some(found) = hub
                .list(false)
                .into_iter()
                .find(|s| s.launch.name == "hydro-child-direct")
            {
                assert_eq!(found.worker, "hydro", "child must inherit hydro owner via SO_PEERCRED");
                assert_eq!(found.launch.parent_session, hydro_parent_sid);
                child_sid = found.id;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            !child_sid.is_empty(),
            "child session not created; parent output:\n{}",
            parent_pty.output_text(40)
        );

        // 2b. BEFORE calling GET /api/sessions, verify hydro can directly access the child's output!
        let direct_out = http_req(
            addr,
            &format!(
                "GET /api/sessions/{child_sid}/output HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(
            direct_out.starts_with("HTTP/1.1 200"),
            "hydro must immediately access child session output: {direct_out}"
        );

        // 3. Inside `hydro-child-direct` PTY, spawn a 2nd-hop grandchild fleet directly on worker_sock!
        let child_pty = hub.get(&child_sid).unwrap();
        spawn_from_inside_pty(
            child_pty.clone(),
            "/api/sessions/fleet",
            r#"{"sessions":[{"agent":"shell","name":"hydro-gc-1"},{"agent":"shell","name":"hydro-gc-2"}]}"#,
            "GC_CREATED",
        );

        let mut gc_ids = Vec::new();
        for _ in 0..80 {
            let list = hub.list(false);
            let g1 = list.iter().find(|s| s.launch.name == "hydro-gc-1");
            let g2 = list.iter().find(|s| s.launch.name == "hydro-gc-2");
            if let (Some(a), Some(b)) = (g1, g2) {
                assert_eq!(a.worker, "hydro");
                assert_eq!(b.worker, "hydro");
                assert_eq!(a.launch.parent_session, child_sid);
                assert_eq!(b.launch.parent_session, child_sid);
                gc_ids.push(a.id.clone());
                gc_ids.push(b.id.clone());
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            gc_ids.len(),
            2,
            "grandchild fleet not created; child output:\n{}",
            child_pty.output_text(40)
        );

        // 4. Hydro spawns a fleet directly via gateway (verifying results[].session_id recording!)
        let gw_fleet = post_json(
            hydro_tok,
            "/api/sessions/fleet".into(),
            String::new(),
            r#"{"sessions":[{"agent":"shell","name":"hydro-gw-fleet"}]}"#.into(),
        )
        .await;
        assert!(gw_fleet.starts_with("HTTP/1.1 200"), "gw fleet: {gw_fleet}");
        let gw_fleet_json: serde_json::Value =
            serde_json::from_str(gw_fleet.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let gw_fleet_sid = gw_fleet_json["results"][0]["session_id"]
            .as_str()
            .unwrap()
            .to_string();

        // 5. Root Owner (simulating `srv mcp` inside hydro-parent with owner token) spawns via gateway
        //    with X-Srv-Parent-Session header -> must inherit hydro ownership!
        let mcp_child = post_json(
            "owner-secret-key",
            "/api/sessions".into(),
            format!("X-Srv-Parent-Session: {hydro_parent_sid}\r\n"),
            r#"{"agent":"shell","name":"hydro-via-mcp"}"#.into(),
        )
        .await;
        assert!(mcp_child.starts_with("HTTP/1.1 200"), "mcp child: {mcp_child}");
        let mcp_child_sid = serde_json::from_str::<serde_json::Value>(
            mcp_child.split("\r\n\r\n").nth(1).unwrap(),
        )
        .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 6. Inside Root Owner's private PTY, spawn an owner child directly on worker_sock ->
        //    MUST remain strictly private from hydro!
        let owner_pty = hub.get(&owner_sid).unwrap();
        spawn_from_inside_pty(
            owner_pty.clone(),
            "/api/sessions",
            r#"{"agent":"shell","name":"owner-child-private"}"#,
            "OWNER_CHILD",
        );

        let mut owner_child_sid = String::new();
        for _ in 0..80 {
            if let Some(found) = hub
                .list(false)
                .into_iter()
                .find(|s| s.launch.name == "owner-child-private")
            {
                assert!(
                    found.worker.is_empty(),
                    "root owner's child session must NOT inherit any grant: {:?}",
                    found.worker
                );
                owner_child_sid = found.id;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            !owner_child_sid.is_empty(),
            "owner child not created; output:\n{}",
            owner_pty.output_text(40)
        );

        // 7. Verify visibility for BOTH hydro AND Root Owner!
        let hydro_list_raw = http_req(
            addr,
            &format!(
                "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(hydro_list_raw.starts_with("HTTP/1.1 200"));
        let hydro_rows: Vec<serde_json::Value> =
            serde_json::from_str(hydro_list_raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let hydro_names: Vec<&str> = hydro_rows
            .iter()
            .filter_map(|r| r.get("name").and_then(|v| v.as_str()))
            .collect();
        for expected in [
            "hydro-parent",
            "hydro-child-direct",
            "hydro-gc-1",
            "hydro-gc-2",
            "hydro-gw-fleet",
            "hydro-via-mcp",
        ] {
            assert!(
                hydro_names.contains(&expected),
                "hydro missing expected session {expected}; got {hydro_names:?}"
            );
        }
        assert!(!hydro_names.contains(&"owner-private"), "privacy leak!");
        assert!(!hydro_names.contains(&"owner-child-private"), "owner child privacy leak!");
        for r in &hydro_rows {
            assert!(
                r.get("worker").is_none(),
                "worker should be stripped in hydro's own list: {r}"
            );
        }

        // Root Owner sees ALL 8 sessions, with hydro's 6 tagged worker="hydro" and owner's 2 untagged!
        let root_list_raw = http_req(
            addr,
            "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(root_list_raw.starts_with("HTTP/1.1 200"));
        let root_rows: Vec<serde_json::Value> =
            serde_json::from_str(root_list_raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(root_rows.len(), 8, "root should see all 8 sessions: {root_rows:?}");
        for r in &root_rows {
            let name = r["name"].as_str().unwrap_or("");
            if name.starts_with("hydro-") {
                assert_eq!(r["worker"].as_str(), Some("hydro"), "root view worker tag: {r}");
            } else {
                assert!(
                    r.get("worker").and_then(|v| v.as_str()).unwrap_or("").is_empty(),
                    "owner session should have empty worker: {r}"
                );
            }
        }

        // Hydro is strictly denied access to owner-child-private (404 on output & session-access)
        let leak_out = http_req(
            addr,
            &format!(
                "GET /api/sessions/{owner_child_sid}/output HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(leak_out.starts_with("HTTP/1.1 404"), "owner child output leak: {leak_out}");

        let leak_acc = http_req(
            addr,
            &format!(
                "GET /api/session-access/{owner_child_sid} HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(leak_acc.starts_with("HTTP/1.1 404"), "owner child session-access leak: {leak_acc}");

        // Hydro wait with sessions=["*"] only returns hydro's 6 sessions (never owner's!)
        let wait_all = post_json(
            hydro_tok,
            "/api/sessions/wait".into(),
            String::new(),
            r#"{"sessions":["*"],"mode":"any","states":["ready","waiting","exited"],"timeout_sec":2}"#.into(),
        )
        .await;
        assert!(wait_all.starts_with("HTTP/1.1 200"), "wait_all: {wait_all}");
        let wait_json: serde_json::Value =
            serde_json::from_str(wait_all.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let waited_ids: Vec<&str> = wait_json["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["id"].as_str())
            .collect();
        assert!(!waited_ids.contains(&owner_sid.as_str()));
        assert!(!waited_ids.contains(&owner_child_sid.as_str()));
        assert!(waited_ids.contains(&child_sid.as_str()));

        // 7. Per-session sharing: Super Root shares `owner_sid` with `hydro` (interactive, then read-only, then revoke)!
        let share_on = post_json(
            "owner-secret-key",
            format!("/api/admin/sessions/{owner_sid}/shares"),
            String::new(),
            r#"{"grant_id":"hydro","enabled":true,"read_only":false}"#.into(),
        )
        .await;
        assert!(share_on.starts_with("HTTP/1.1 200"), "share_on: {share_on}");

        // Hydro now sees `owner_sid` seamlessly in GET /api/sessions with `shared: true` and no `worker`,
        // can read its output and send input, but CANNOT terminate it (403)!
        let hydro_list_shared = http_req(
            addr,
            &format!(
                "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        let h_shared_arr: Vec<serde_json::Value> =
            serde_json::from_str(hydro_list_shared.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let shared_row = h_shared_arr
            .iter()
            .find(|s| s["id"].as_str() == Some(owner_sid.as_str()))
            .expect("hydro must see explicitly shared owner session");
        assert_eq!(shared_row["shared"], serde_json::json!(true));
        assert!(shared_row.get("worker").is_none());
        assert!(shared_row["read_only"].as_bool() != Some(true));

        let shared_out = http_req(
            addr,
            &format!(
                "GET /api/sessions/{owner_sid}/output HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(shared_out.starts_with("HTTP/1.1 200"), "shared_out: {shared_out}");

        let shared_in = post_json(
            hydro_tok,
            format!("/api/sessions/{owner_sid}/input"),
            String::new(),
            r#"{"type":"raw","text":"echo shared\n"}"#.into(),
        )
        .await;
        assert!(
            shared_in.starts_with("HTTP/1.1 200") || shared_in.starts_with("HTTP/1.1 204"),
            "shared_in: {shared_in}"
        );

        let shared_close = post_json(
            hydro_tok,
            format!("/api/sessions/{owner_sid}/close"),
            String::new(),
            "{}".into(),
        )
        .await;
        assert!(
            shared_close.starts_with("HTTP/1.1 403"),
            "shared worker must NOT terminate owner session: {shared_close}"
        );

        // Super Root sees `shared_with: [{"grant_id":"hydro","read_only":false}]` on GET /api/sessions
        let root_shared_list = http_req(
            addr,
            "GET /api/sessions HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer owner-secret-key\r\nConnection: close\r\n\r\n",
        )
        .await;
        let r_shared_arr: Vec<serde_json::Value> =
            serde_json::from_str(root_shared_list.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let r_owner_row = r_shared_arr
            .iter()
            .find(|s| s["id"].as_str() == Some(owner_sid.as_str()))
            .unwrap();
        assert_eq!(
            r_owner_row["shared_with"],
            serde_json::json!([{"grant_id": "hydro", "read_only": false}])
        );

        // Flip share to read-only -> hydro can still read /output, but /input is 403 Forbidden!
        let share_ro = post_json(
            "owner-secret-key",
            format!("/api/admin/sessions/{owner_sid}/shares"),
            String::new(),
            r#"{"grant_id":"hydro","enabled":true,"read_only":true}"#.into(),
        )
        .await;
        assert!(share_ro.starts_with("HTTP/1.1 200"), "share_ro: {share_ro}");
        let ro_in = post_json(
            hydro_tok,
            format!("/api/sessions/{owner_sid}/input"),
            String::new(),
            r#"{"type":"raw","text":"blocked\n"}"#.into(),
        )
        .await;
        assert!(ro_in.starts_with("HTTP/1.1 403"), "ro_in must be 403: {ro_in}");

        // Revoke share -> hydro immediately loses visibility (404)!
        let share_off = post_json(
            "owner-secret-key",
            format!("/api/admin/sessions/{owner_sid}/shares"),
            String::new(),
            r#"{"grant_id":"hydro","enabled":false,"read_only":false}"#.into(),
        )
        .await;
        assert!(share_off.starts_with("HTTP/1.1 200"), "share_off: {share_off}");
        let revoked_out = http_req(
            addr,
            &format!(
                "GET /api/sessions/{owner_sid}/output HTTP/1.1\r\nHost: srv.test\r\nAuthorization: Bearer {hydro_tok}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(
            revoked_out.starts_with("HTTP/1.1 404"),
            "revoked_out must be 404: {revoked_out}"
        );

        // Cleanup
        for id in [
            owner_sid,
            owner_child_sid,
            hydro_parent_sid,
            child_sid,
            gw_fleet_sid,
            mcp_child_sid,
        ]
        .into_iter()
        .chain(gc_ids)
        {
            hub.close(&id);
        }
        handle.abort();
        worker_handle.abort();
        let _ = std::fs::remove_file(&worker_sock);
    }
}
