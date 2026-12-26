//! Pure-Rust SRV Node Client & Join/Invite CLI Engine (`srv-rs join`).
//!
//! Direct Rust port of Go `internal/nodeclient/join.go` (zero Go runtime, sub-ms cold start):
//! - Parses `https://host/join/<CODE>`, `srv://join?host=...&code=<CODE>`, and legacy `?key=<TOKEN>`.
//! - Claims one-time 8-char invite codes directly over HTTP/1+HTTP/2 TLS (`hyper-rustls`).
//! - Saves/updates `~/.config/srv/config.yaml` atomically with `0600` permissions.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinTarget {
    pub base_url: String,
    pub token: String,
    pub invite_code: String,
    pub default_alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimInviteResult {
    pub ok: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub grant_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub role: String,
}

/// Converts a hostname or IP into a clean server alias (`srv.example.com` -> `srv`).
pub fn derive_alias(host: &str) -> String {
    let h = host.trim();
    if h.is_empty() {
        return "node".into();
    }
    let host_no_port = h.split(':').next().unwrap_or(h);
    let candidate = if host_no_port.parse::<std::net::IpAddr>().is_ok() {
        host_no_port
    } else {
        host_no_port.split('.').next().filter(|s| !s.is_empty()).unwrap_or(host_no_port)
    };
    let mut out = String::with_capacity(candidate.len());
    for ch in candidate.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "node".into()
    } else {
        out
    }
}

fn query_get<'a>(query: &'a str, key: &str) -> Option<String> {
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
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(b[i + 1]), hex_nibble(b[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if b[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses `https://host/join/<CODE>`, `srv://join?host=...&code=<CODE>`, or legacy `?key=<TOKEN>`.
pub fn parse_join_target(raw: &str) -> Result<JoinTarget> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if let Some(rest) = trimmed
        .strip_prefix("srv://")
        .or_else(|| trimmed.strip_prefix("SRV://"))
    {
        let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
        let mut host = query_get(query, "host").unwrap_or_default().trim().to_string();
        let code = query_get(query, "code").unwrap_or_default().trim().to_string();
        let key = query_get(query, "key").unwrap_or_default().trim().to_string();
        if host.is_empty() {
            return Err(anyhow!("srv://join link is missing host="));
        }
        let scheme = if let Some(h) = host.strip_prefix("http://") {
            host = h.to_string();
            "http"
        } else {
            if let Some(h) = host.strip_prefix("https://") {
                host = h.to_string();
            }
            "https"
        };
        let host = host.trim_end_matches('/');
        if code.is_empty() && key.is_empty() {
            return Err(anyhow!("srv://join link is missing code="));
        }
        return Ok(JoinTarget {
            base_url: format!("{scheme}://{host}"),
            token: key,
            invite_code: code,
            default_alias: derive_alias(host),
        });
    }

    let (scheme, after_scheme) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http", r)
    } else {
        return Err(anyhow!(
            "expected link like https://host/join/<CODE>, srv://join?host=...&code=<CODE>, or https://host/?key=<token>"
        ));
    };

    let (before_frag, frag) = after_scheme
        .split_once('#')
        .map(|(a, b)| (a, b))
        .unwrap_or((after_scheme, ""));
    let (before_query, query) = before_frag
        .split_once('?')
        .map(|(a, b)| (a, b))
        .unwrap_or((before_frag, ""));
    let (host, path) = before_query
        .split_once('/')
        .map(|(h, p)| (h, p))
        .unwrap_or((before_query, ""));
    if host.is_empty() {
        return Err(anyhow!("missing host in join link"));
    }

    let base_url = format!("{scheme}://{host}");
    let default_alias = derive_alias(host);
    let clean_path = path.trim_matches('/');

    if let Some(code) = clean_path.strip_prefix("join/") {
        if !code.is_empty() && !code.contains('/') {
            return Ok(JoinTarget {
                base_url,
                token: String::new(),
                invite_code: code.trim().to_string(),
                default_alias,
            });
        }
    }
    if clean_path == "join" {
        if let Some(code) = query_get(query, "code").filter(|c| !c.trim().is_empty()) {
            return Ok(JoinTarget {
                base_url,
                token: String::new(),
                invite_code: code.trim().to_string(),
                default_alias,
            });
        }
    }

    let token = query_get(query, "key")
        .or_else(|| query_get(query, "token"))
        .or_else(|| query_get(frag, "join"))
        .or_else(|| query_get(frag, "key"))
        .unwrap_or_default()
        .trim()
        .to_string();

    if token.is_empty() {
        return Err(anyhow!(
            "link is missing a valid invite code (/join/<CODE>) or token (?key=)"
        ));
    }
    Ok(JoinTarget {
        base_url,
        token,
        invite_code: String::new(),
        default_alias,
    })
}

/// Claims a one-time 8-char invite code over HTTPS/HTTP2 using `hyper-rustls`.
pub async fn claim_invite_http(
    base_url: &str,
    code: &str,
    device_name: &str,
) -> Result<ClaimInviteResult> {
    #[allow(deprecated)]
    let https = HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    let client: Client<_, Full<Bytes>> = Client::builder(TokioExecutor::new()).build(https);

    let payload = serde_json::to_vec(&serde_json::json!({
        "code": code,
        "channel": "desktop",
        "device_name": device_name,
    }))?;
    let uri = format!("{}/api/invite/claim", base_url.trim_end_matches('/'));
    let req = Request::builder()
        .method(Method::POST)
        .uri(&uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(payload)))?;
    let res = tokio::time::timeout(Duration::from_secs(15), client.request(req))
        .await
        .map_err(|_| anyhow!("invite claim timed out"))??;
    let status = res.status();
    let bytes = res.into_body().collect().await?.to_bytes();
    if !status.is_success() {
        return Err(anyhow!(
            "invite claim failed (HTTP {}): {}",
            status.as_u16(),
            String::from_utf8_lossy(&bytes).trim()
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// Authenticated JSON API call to any configured SRV server (`https://`, `http://`, or `unix://`).
pub async fn node_api_call(
    base_url: &str,
    token: &str,
    method: Method,
    api_path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value> {
    let payload = match body {
        Some(v) => Bytes::from(serde_json::to_vec(v)?),
        None => Bytes::new(),
    };
    if let Some(sock) = base_url.strip_prefix("unix://") {
        #[cfg(unix)]
        {
            let mut hdrs = vec![("X-Srv-Role", "owner")];
            if !payload.is_empty() {
                hdrs.push(("Content-Type", "application/json"));
            }
            let (st, _, raw) = crate::unix_proxy::unix_raw_call(
                std::path::Path::new(sock),
                method,
                api_path,
                &hdrs,
                payload,
                Duration::from_secs(60),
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
                return Ok(serde_json::json!({"ok": true}));
            }
            return Ok(serde_json::from_slice(&raw)?);
        }
        #[cfg(not(unix))]
        {
            let _ = sock;
            return Err(anyhow!("unix:// node URLs are only supported on Unix"));
        }
    }

    #[allow(deprecated)]
    let https = HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    let client: Client<_, Full<Bytes>> = Client::builder(TokioExecutor::new()).build(https);
    let uri = format!("{}{api_path}", base_url.trim_end_matches('/'));
    let mut rb = Request::builder()
        .method(method)
        .uri(&uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if !payload.is_empty() {
        rb = rb.header(header::CONTENT_TYPE, "application/json");
    }
    let req = rb.body(Full::new(payload))?;
    let res = tokio::time::timeout(Duration::from_secs(60), client.request(req))
        .await
        .map_err(|_| anyhow!("request timeout: {uri}"))??;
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
        return Ok(serde_json::json!({"ok": true}));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// Resolves a configured SRV node from `~/.config/srv/config.yaml` by alias (or first node).
pub fn load_configured_node(
    cfg_path: &std::path::Path,
    host_alias: Option<&str>,
) -> Result<crate::mcp::NodeServer> {
    let raw = std::fs::read_to_string(cfg_path)?;
    let cfg: crate::mcp::ClientConfig = serde_yaml::from_str(&raw)?;
    let nodes: Vec<crate::mcp::NodeServer> =
        cfg.servers.into_iter().filter(|s| s.is_node()).collect();
    if nodes.is_empty() {
        return Err(anyhow!("no SRV node servers configured in {}", cfg_path.display()));
    }
    if let Some(alias) = host_alias.filter(|a| !a.trim().is_empty()) {
        for n in nodes {
            if n.host.eq_ignore_ascii_case(alias.trim()) {
                return Ok(n);
            }
        }
        return Err(anyhow!("server {alias:?} not found in config"));
    }
    Ok(nodes.into_iter().next().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_join_link_formats() {
        let t1 = parse_join_target("https://srv.example.com/join/ABCD-EF23").unwrap();
        assert_eq!(t1.base_url, "https://srv.example.com");
        assert_eq!(t1.invite_code, "ABCD-EF23");
        assert_eq!(t1.default_alias, "srv");

        let t2 = parse_join_target("srv://join?host=srv.example.com&code=ABCD-EF23").unwrap();
        assert_eq!(t2.base_url, "https://srv.example.com");
        assert_eq!(t2.invite_code, "ABCD-EF23");

        let t3 = parse_join_target("https://srv.example.com/?key=legacytok123").unwrap();
        assert_eq!(t3.token, "legacytok123");
        assert!(t3.invite_code.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn claims_invite_end_to_end_against_rust_gateway() {
        use crate::gateway::{spawn_gateway, GatewayConfig, GatewayState};
        use crate::grants::{Grant, GrantStore, DEFAULT_INVITE_TTL_SECS};
        use std::sync::Arc;
        let store = Arc::new(GrantStore::from_grants_in_memory(vec![Grant {
            id: "dev1".into(),
            label: "Dev One".into(),
            token: "tok-12345678901234567890".into(),
            token_version: 1,
            status: "active".into(),
            allow_desktop: true,
            allow_web: true,
            ..Default::default()
        }]));
        let issued = store.issue_invite("dev1", DEFAULT_INVITE_TTL_SECS).unwrap();
        let code = issued.pending_invite.unwrap().code;

        let state = GatewayState::new(
            GatewayConfig {
                domain: "srv.test".into(),
                owner_key: "owner-key-123456".into(),
                signing_secret: "sign-secret-12345678901234567890".into(),
                ..Default::default()
            },
            store,
        );
        let (addr, h) = spawn_gateway("127.0.0.1:0".parse().unwrap(), state)
            .await
            .unwrap();

        let claimed = claim_invite_http(&format!("http://{addr}"), &code, "RustCLI")
            .await
            .unwrap();
        assert!(claimed.ok);
        assert_eq!(claimed.grant_id, "dev1");
        assert!(!claimed.token.is_empty());
        assert!(!claimed.device_id.is_empty());

        h.abort();
    }
}
