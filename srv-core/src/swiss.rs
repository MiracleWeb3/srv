//! Pure-Rust Swiss-Army-Knife CLI commands (`exec`, `edit`, `push`, `pull`, `sync`, `join`,
//! `access`, `hosts`, `sessions`, `run`, `web`).
//!
//! 100% drop-in compatible with legacy Go `cmd/srv` across Linux, macOS, and Windows.

use crate::cli_client::{
    claim_invite_http, load_configured_node, node_api_call, parse_join_target,
};
#[cfg(unix)]
use crate::config::default_home_dir;
use crate::config::{default_config_path, load_or_empty, upsert_node_server, Server};
use crate::files::{build_merkle_manifest, sha256_file_uncached, ShardedHashCache};
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::{connect::HttpConnector, Client};
use hyper_util::rt::TokioExecutor;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[allow(deprecated)]
fn https_client() -> Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>> {
    let https = HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    Client::builder(TokioExecutor::new()).build(https)
}

async fn node_raw_http(
    base_url: &str,
    token: &str,
    method: Method,
    path_and_query: &str,
    body: Bytes,
) -> Result<Bytes> {
    let client = https_client();
    let url = format!("{}{path_and_query}", base_url.trim_end_matches('/'));
    let req = Request::builder()
        .method(method)
        .uri(&url)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Full::new(body))?;
    let resp = tokio::time::timeout(Duration::from_secs(120), client.request(req)).await??;
    let st = resp.status();
    let bytes = resp.into_body().collect().await?.to_bytes();
    if !st.is_success() {
        return Err(anyhow!(
            "HTTP {}: {}",
            st.as_u16(),
            String::from_utf8_lossy(&bytes).trim()
        ));
    }
    Ok(bytes)
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub async fn run_exec_cli(args: &[String]) -> Result<i32> {
    let mut host: Option<String> = None;
    let mut dir = "~".to_string();
    let mut timeout_sec: u64 = 300;
    let mut as_json = false;
    let mut as_argv = false;
    let mut cmd_parts = Vec::new();
    let mut after_sep = false;
    let mut i = 0;
    while i < args.len() {
        if !after_sep {
            match args[i].as_str() {
                "--" => {
                    after_sep = true;
                    i += 1;
                    continue;
                }
                "--host" | "-host" if i + 1 < args.len() => {
                    host = Some(args[i + 1].clone());
                    i += 2;
                    continue;
                }
                "--dir" | "-dir" if i + 1 < args.len() => {
                    dir = args[i + 1].clone();
                    i += 2;
                    continue;
                }
                "--timeout" | "-timeout" if i + 1 < args.len() => {
                    timeout_sec = args[i + 1].parse().unwrap_or(300);
                    i += 2;
                    continue;
                }
                "--json" | "-json" => {
                    as_json = true;
                    i += 1;
                    continue;
                }
                "--argv" | "-argv" => {
                    as_argv = true;
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        cmd_parts.push(args[i].clone());
        i += 1;
    }
    if cmd_parts.is_empty() {
        return Err(anyhow!(
            "usage: srv exec [--host H] [--dir D] [--timeout S] [--argv] [--json] -- <command...>"
        ));
    }
    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    let body = if as_argv {
        json!({ "argv": cmd_parts, "dir": dir, "timeout_sec": timeout_sec })
    } else {
        json!({ "cmd": cmd_parts.join(" "), "dir": dir, "timeout_sec": timeout_sec })
    };
    let res = node_api_call(&node.url, &node.token, Method::POST, "/api/exec", Some(&body)).await?;
    let code = res.get("exit_code").and_then(Value::as_i64).unwrap_or(0) as i32;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res)?);
    } else {
        if let Some(out) = res.get("stdout").and_then(Value::as_str) {
            if !out.is_empty() {
                print!("{out}");
                if !out.ends_with('\n') {
                    println!();
                }
            }
        }
        if let Some(err) = res.get("stderr").and_then(Value::as_str) {
            if !err.is_empty() {
                eprint!("{err}");
                if !err.ends_with('\n') {
                    eprintln!();
                }
            }
        }
    }
    Ok(code)
}

pub async fn run_edit_cli(args: &[String]) -> Result<()> {
    let mut host: Option<String> = None;
    let mut replace_all = false;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" | "-host" if i + 1 < args.len() => {
                host = Some(args[i + 1].clone());
                i += 2;
            }
            "--all" | "-all" => {
                replace_all = true;
                i += 1;
            }
            other => {
                pos.push(other.to_string());
                i += 1;
            }
        }
    }
    if pos.len() < 3 {
        return Err(anyhow!(
            "usage: srv edit [--host H] [--all] <remote_path> <target> <replacement>"
        ));
    }
    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    let body = json!({
        "path": pos[0],
        "edits": [{ "target": pos[1], "replacement": pos[2], "allow_multiple": replace_all }]
    });
    let res = node_api_call(
        &node.url,
        &node.token,
        Method::POST,
        &format!("/api/files/edit?path={}", pct_encode(&pos[0])),
        Some(&body),
    )
    .await?;
    println!("{}", serde_json::to_string_pretty(&res)?);
    Ok(())
}

pub async fn run_transfer_cli(verb: &str, args: &[String]) -> Result<()> {
    let mut host: Option<String> = None;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if (args[i] == "--host" || args[i] == "-host") && i + 1 < args.len() {
            host = Some(args[i + 1].clone());
            i += 2;
        } else {
            pos.push(args[i].clone());
            i += 1;
        }
    }
    if pos.len() < 2 {
        return Err(anyhow!("usage: srv {verb} [--host H] <src> <dst>"));
    }
    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    if verb == "push" {
        let local = Path::new(&pos[0]);
        let bytes = fs::read(local)?;
        let sha = hex::encode(sha256_file_uncached(local)?);
        let remote = Path::new(&pos[1]);
        let dir = remote
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "~".into());
        let name = remote
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| anyhow!("invalid remote destination"))?;
        let init = node_api_call(
            &node.url,
            &node.token,
            Method::POST,
            "/api/files/upload-init",
            Some(&json!({ "dir": dir, "name": name, "size": bytes.len() })),
        )
        .await?;
        let uid = init["upload_id"]
            .as_str()
            .ok_or_else(|| anyhow!("missing upload_id"))?;
        let chunk_sz = init["chunk_size"].as_u64().unwrap_or(2 * 1024 * 1024) as usize;
        let mut off = 0usize;
        while off < bytes.len() {
            let end = (off + chunk_sz).min(bytes.len());
            node_raw_http(
                &node.url,
                &node.token,
                Method::PUT,
                &format!("/api/files/upload-chunk?id={uid}&offset={off}"),
                Bytes::copy_from_slice(&bytes[off..end]),
            )
            .await?;
            off = end;
        }
        let committed = node_api_call(
            &node.url,
            &node.token,
            Method::POST,
            "/api/files/upload-commit",
            Some(&json!({ "id": uid, "sha256": sha })),
        )
        .await?;
        println!(
            "pushed {} -> {} ({} bytes)",
            pos[0],
            committed["path"].as_str().unwrap_or(&pos[1]),
            bytes.len()
        );
    } else {
        let raw = node_raw_http(
            &node.url,
            &node.token,
            Method::GET,
            &format!("/api/files/download?path={}", pct_encode(&pos[0])),
            Bytes::new(),
        )
        .await?;
        let dst = Path::new(&pos[1]);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(dst, &raw)?;
        println!("pulled {} -> {} ({} bytes)", pos[0], pos[1], raw.len());
    }
    Ok(())
}

pub async fn run_sync_cli(args: &[String]) -> Result<()> {
    let mut host: Option<String> = None;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" | "-host" if i + 1 < args.len() => {
                host = Some(args[i + 1].clone());
                i += 2;
            }
            "--delete" => i += 1,
            other => {
                pos.push(other.to_string());
                i += 1;
            }
        }
    }
    if pos.len() < 3 {
        return Err(anyhow!(
            "usage: srv sync push|pull [--host H] <local_dir> <remote_dir>"
        ));
    }
    let dir_mode = pos[0].as_str();
    let local_dir = Path::new(&pos[1]);
    let remote_dir = pos[2].trim_end_matches('/');
    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    let cache = ShardedHashCache::new();
    let local_manifest = build_merkle_manifest(local_dir, &cache, None)?;
    let local_digest = hex::encode(local_manifest.merkle_root);
    let remote_resp = node_api_call(
        &node.url,
        &node.token,
        Method::POST,
        "/api/files/manifest",
        Some(&json!({ "root": remote_dir, "known_digest": local_digest })),
    )
    .await?;
    if remote_resp.get("unchanged").and_then(Value::as_bool) == Some(true) {
        println!(
            "sync {dir_mode}: 0 files changed (1-RTT Merkle digest {} matched)",
            &local_digest[..12]
        );
        return Ok(());
    }
    let mut remote_hashes = std::collections::HashMap::<String, String>::new();
    if let Some(arr) = remote_resp.get("files").and_then(Value::as_array) {
        for f in arr {
            if let (Some(p), Some(s)) = (
                f.get("path").and_then(Value::as_str),
                f.get("sha256").and_then(Value::as_str),
            ) {
                remote_hashes.insert(p.to_string(), s.to_string());
            }
        }
    }
    let mut transferred = 0usize;
    if dir_mode == "push" {
        for lf in &local_manifest.entries {
            let lsha = hex::encode(lf.sha256);
            if remote_hashes.get(&lf.rel_path).map(String::as_str) == Some(lsha.as_str()) {
                continue;
            }
            let src = local_dir.join(&lf.rel_path).to_string_lossy().into_owned();
            let dst = format!("{remote_dir}/{}", lf.rel_path);
            let mut transfer_args = vec![src, dst];
            if let Some(ref h) = host {
                transfer_args.insert(0, h.clone());
                transfer_args.insert(0, "--host".into());
            }
            run_transfer_cli("push", &transfer_args).await?;
            transferred += 1;
        }
    } else {
        let local_map: std::collections::HashMap<String, String> = local_manifest
            .entries
            .iter()
            .map(|f| (f.rel_path.clone(), hex::encode(f.sha256)))
            .collect();
        for (rel, rsha) in &remote_hashes {
            if local_map.get(rel.as_str()).map(String::as_str) == Some(rsha.as_str()) {
                continue;
            }
            let src = format!("{remote_dir}/{rel}");
            let dst = local_dir.join(rel).to_string_lossy().into_owned();
            let mut transfer_args = vec![src, dst];
            if let Some(ref h) = host {
                transfer_args.insert(0, h.clone());
                transfer_args.insert(0, "--host".into());
            }
            run_transfer_cli("pull", &transfer_args).await?;
            transferred += 1;
        }
    }
    println!("sync {dir_mode}: transferred {transferred} changed file(s)");
    Ok(())
}

pub async fn run_join_cli(args: &[String]) -> Result<()> {
    let mut link = String::new();
    let mut alias_override = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--alias" | "-alias" | "--name" if i + 1 < args.len() => {
                alias_override = args[i + 1].clone();
                i += 2;
            }
            other if !other.starts_with('-') && link.is_empty() => {
                link = other.to_string();
                i += 1;
            }
            _ => i += 1,
        }
    }
    if link.is_empty() {
        return Err(anyhow!(
            "usage: srv join <https://host/join/CODE | srv://join?host=...&code=... | https://host/?key=TOKEN> [--alias NAME]"
        ));
    }
    let target = parse_join_target(&link)?;
    let (url, token, role) = if !target.invite_code.is_empty() {
        let dev_name = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .unwrap_or_else(|_| "srv-cli".into());
        let claimed = claim_invite_http(&target.base_url, &target.invite_code, &dev_name).await?;
        if claimed.token.is_empty() {
            return Err(anyhow!("invite claim response missing token"));
        }
        let u = if claimed.url.is_empty() {
            target.base_url.clone()
        } else {
            claimed.url
        };
        let r = if claimed.role.is_empty() {
            "member".into()
        } else {
            claimed.role
        };
        (u, claimed.token, r)
    } else {
        (target.base_url.clone(), target.token.clone(), "node".into())
    };
    let alias = if alias_override.is_empty() {
        target.default_alias
    } else {
        alias_override
    };
    let cfg_path = default_config_path();
    upsert_node_server(
        &cfg_path,
        Server {
            host: alias.clone(),
            url: url.clone(),
            token,
            mode: role.clone(),
            ..Default::default()
        },
    )?;
    println!("Joined '{alias}' ({url}, role={role}) -> saved to {}", cfg_path.display());
    Ok(())
}

pub async fn run_access_cli(args: &[String]) -> Result<()> {
    let mut host: Option<String> = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if (args[i] == "--host" || args[i] == "-host") && i + 1 < args.len() {
            host = Some(args[i + 1].clone());
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    let verb = rest.first().map(String::as_str).unwrap_or("list");
    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    let resp = match verb {
        "list" | "ls" => {
            node_api_call(&node.url, &node.token, Method::GET, "/api/admin/grants", None).await?
        }
        "invite" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            node_api_call(
                &node.url,
                &node.token,
                Method::POST,
                &format!("/api/admin/grants/{id}/invite"),
                Some(&json!({})),
            )
            .await?
        }
        "pause" | "resume" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            let status = if verb == "pause" { "paused" } else { "active" };
            node_api_call(
                &node.url,
                &node.token,
                Method::PATCH,
                &format!("/api/admin/grants/{id}"),
                Some(&json!({ "status": status })),
            )
            .await?
        }
        "kick" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            node_api_call(
                &node.url,
                &node.token,
                Method::POST,
                &format!("/api/admin/grants/{id}/kick"),
                Some(&json!({})),
            )
            .await?
        }
        "rotate" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            node_api_call(
                &node.url,
                &node.token,
                Method::POST,
                &format!("/api/admin/grants/{id}/rotate"),
                Some(&json!({})),
            )
            .await?
        }
        "revoke-device" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            let dev = rest.get(2).ok_or_else(|| anyhow!("missing device id"))?;
            node_api_call(
                &node.url,
                &node.token,
                Method::DELETE,
                &format!("/api/admin/grants/{id}/devices/{dev}"),
                None,
            )
            .await?
        }
        "rm" | "delete" => {
            let id = rest.get(1).ok_or_else(|| anyhow!("missing grant id"))?;
            node_api_call(
                &node.url,
                &node.token,
                Method::DELETE,
                &format!("/api/admin/grants/{id}"),
                None,
            )
            .await?
        }
        "requests" => {
            node_api_call(
                &node.url,
                &node.token,
                Method::GET,
                "/api/admin/access-requests",
                None,
            )
            .await?
        }
        "approve" | "deny" => {
            let req_id = rest.get(1).ok_or_else(|| anyhow!("missing request id"))?;
            let decision = if verb == "deny" {
                "deny"
            } else {
                rest.get(2).map(String::as_str).unwrap_or("full")
            };
            node_api_call(
                &node.url,
                &node.token,
                Method::POST,
                &format!("/api/admin/access-requests/{req_id}/decide"),
                Some(&json!({ "decision": decision })),
            )
            .await?
        }
        "protected" => {
            node_api_call(
                &node.url,
                &node.token,
                Method::GET,
                "/api/admin/protected-paths",
                None,
            )
            .await?
        }
        _ => {
            return Err(anyhow!(
                "usage: srv access <list|invite <id>|pause <id>|resume <id>|kick <id>|rotate <id>|revoke-device <id> <dev>|rm <id>|requests|approve <req_id> [read_only|full]|deny <req_id>|protected> [--host H]"
            ));
        }
    };
    println!("{}", serde_json::to_string_pretty(&resp)?);
    Ok(())
}

pub fn run_hosts_cli() -> Result<()> {
    let cfg = load_or_empty(&default_config_path())?;
    for s in &cfg.servers {
        println!("{}", s.host);
    }
    Ok(())
}

pub fn run_ssh_interactive_cli(args: &[String]) -> Result<()> {
    let mut host = String::new();
    let mut dir = String::new();
    let mut cmd_args = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" | "-host" if i + 1 < args.len() => {
                host = args[i + 1].clone();
                i += 2;
            }
            "--dir" | "-dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            other if !other.starts_with('-') => {
                cmd_args.push(other.to_string());
                i += 1;
            }
            _ => i += 1,
        }
    }
    if host.is_empty() {
        return Err(anyhow!("usage: srv run --host <alias> [--dir <dir>] [cmd...]"));
    }
    let mut c = Command::new("ssh");
    c.arg("-t").arg("--").arg(&host);
    if !dir.is_empty() || !cmd_args.is_empty() {
        let mut remote = String::new();
        if !dir.is_empty() {
            remote.push_str(&format!("cd {} && ", dir));
        }
        if cmd_args.is_empty() {
            remote.push_str("exec ${SHELL:-/bin/sh} -l");
        } else {
            remote.push_str(&cmd_args.join(" "));
        }
        c.arg(remote);
    }
    let status = c.status()?;
    if !status.success() {
        return Err(anyhow!("ssh exited with {}", status));
    }
    Ok(())
}

/// Drop-in compatible `srv web ...` dispatcher for systemd services & CLI.
#[cfg(unix)]
pub async fn run_web_cli(args: &[String]) -> Result<()> {
    use crate::browser::{spawn_browser_unix, BrowserManager};
    use crate::gateway::{spawn_gateway, GatewayConfig, GatewayState, WebSettings};
    use crate::grants::GrantStore;
    use crate::proc_stats::self_vm_rss_kib;
    use crate::provision::{spawn_admin_unix, LinuxProvisioner};
    use crate::pty_worker::{spawn_worker_unix, PtyHub};
    use crate::unix_proxy::unix_json_call;
    use std::net::SocketAddr;
    use std::sync::Arc;

    // CLI subcommands against local unix socket (`srv web ls|close|rename`)
    let ctrl_sock = std::env::var_os("SRV_WEB_CONTROL")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_home_dir().join(".srv-web/sessions.sock"));
    match args.first().map(String::as_str) {
        Some("ls") => {
            let (_, val): (_, Option<Value>) =
                unix_json_call(&ctrl_sock, Method::GET, "/api/sessions", &[], None, Duration::from_secs(5))
                    .await?;
            println!("{}", serde_json::to_string(&val.unwrap_or_else(|| json!([])))?);
            return Ok(());
        }
        Some("close") => {
            let sid = args.get(1).ok_or_else(|| anyhow!("missing session ID"))?;
            let _ = unix_json_call::<Value>(
                &ctrl_sock,
                Method::POST,
                &format!("/api/sessions/{sid}/close"),
                &[],
                None,
                Duration::from_secs(5),
            )
            .await?;
            return Ok(());
        }
        Some("rename") => {
            let sid = args.get(1).ok_or_else(|| anyhow!("missing session ID"))?;
            let name = args[2..].join(" ");
            let payload = Bytes::from(serde_json::to_vec(&json!({ "name": name }))?);
            let _ = unix_json_call::<Value>(
                &ctrl_sock,
                Method::POST,
                &format!("/api/sessions/{sid}/name"),
                &[("Content-Type", "application/json")],
                Some(payload),
                Duration::from_secs(5),
            )
            .await?;
            return Ok(());
        }
        _ => {}
    }

    let mut listen = String::new();
    let mut worker_socket: Option<PathBuf> = None;
    let mut upstream: Option<PathBuf> = None;
    let mut owner_upstream: Option<PathBuf> = None;
    let mut admin_socket: Option<PathBuf> = None;
    let mut admin_upstream: Option<PathBuf> = None;
    let mut browser_socket: Option<PathBuf> = None;
    let mut browser_upstream: Option<PathBuf> = None;
    let mut _personal = false;

    let mut i = 0;
    while i < args.len() {
        let key = args[i].trim_start_matches('-');
        let next = args.get(i + 1).cloned();
        match key {
            "listen" if next.is_some() => { listen = next.unwrap(); i += 2; }
            "worker-socket" if next.is_some() => { worker_socket = Some(PathBuf::from(next.unwrap())); i += 2; }
            "upstream" if next.is_some() => { upstream = Some(PathBuf::from(next.unwrap())); i += 2; }
            "owner-upstream" if next.is_some() => { owner_upstream = Some(PathBuf::from(next.unwrap())); i += 2; }
            "admin-socket" if next.is_some() => { admin_socket = Some(PathBuf::from(next.unwrap())); i += 2; }
            "admin-upstream" if next.is_some() => { admin_upstream = Some(PathBuf::from(next.unwrap())); i += 2; }
            "browser-socket" if next.is_some() => { browser_socket = Some(PathBuf::from(next.unwrap())); i += 2; }
            "browser-upstream" if next.is_some() => { browser_upstream = Some(PathBuf::from(next.unwrap())); i += 2; }
            "personal" => { _personal = true; i += 1; }
            _ => i += 1,
        }
    }

    let wait_shutdown = async {
        #[cfg(unix)]
        {
            let mut sigterm =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async {
                    if let Some(ref mut s) = sigterm {
                        s.recv().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {}
            }
        }
    };

    // 1. Standalone Browser CDP Daemon (`--browser-socket`)
    if let Some(bsock) = browser_socket {
        let mgr = BrowserManager::new(default_home_dir());
        let _bh = spawn_browser_unix(bsock.clone(), mgr).await?;
        eprintln!(
            "srv web browser daemon listening on unix://{} (VmRSS={} KiB)",
            bsock.display(),
            self_vm_rss_kib()
        );
        wait_shutdown.await;
        return Ok(());
    }

    // 2. Standalone PTY Worker + optional Admin Provisioner Daemon (`--worker-socket`)
    if let Some(wsock) = worker_socket {
        let hub = PtyHub::new(default_home_dir());
        let _wh = spawn_worker_unix(wsock.clone(), hub.clone()).await?;
        let _ch = if let Some(ctrl_env) = std::env::var_os("SRV_WEB_CONTROL") {
            let cp = PathBuf::from(ctrl_env);
            if !cp.as_os_str().is_empty() && cp != wsock {
                let h = spawn_worker_unix(cp.clone(), hub.clone()).await?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&cp, std::fs::Permissions::from_mode(0o600));
                }
                Some(h)
            } else {
                None
            }
        } else {
            None
        };
        let _ah = if let Some(asock) = admin_socket {
            Some(spawn_admin_unix(asock, Arc::new(LinuxProvisioner::default())).await?)
        } else {
            None
        };
        eprintln!(
            "srv web worker listening on unix://{} (VmRSS={} KiB)",
            wsock.display(),
            self_vm_rss_kib()
        );
        wait_shutdown.await;
        return Ok(());
    }

    // 3. Public / Gateway Server (reads `web.yaml` + `grants.json` + `grant_sessions.json` + `access_requests.json`)
    let cfg_dir = default_home_dir().join(".config/srv");
    let settings_path = std::env::var_os("SRV_WEB_SETTINGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg_dir.join("web.yaml"));
    let grants_path = cfg_dir.join("grants.json");
    let grant_sessions_path = cfg_dir.join("grant_sessions.json");

    let ws = WebSettings::load(&settings_path)?;
    if listen.is_empty() {
        listen = if ws.listen.is_empty() {
            "127.0.0.1:18787".into()
        } else {
            ws.listen.clone()
        };
    }
    let cfg = GatewayConfig::from_web_settings(
        ws,
        owner_upstream,
        upstream,
        browser_upstream,
        admin_upstream,
        Some(grant_sessions_path),
    );
    let store = Arc::new(GrantStore::open(&grants_path)?);
    let state = GatewayState::new(cfg, store);
    let addr: SocketAddr = listen.parse()?;
    let (bound, _handle) = spawn_gateway(addr, state).await?;
    eprintln!(
        "srv web gateway listening on http://{bound} (VmRSS={} KiB)",
        self_vm_rss_kib()
    );
    wait_shutdown.await;
    Ok(())
}

#[cfg(not(unix))]
pub async fn run_web_cli(_args: &[String]) -> Result<()> {
    Err(anyhow!(
        "srv web server daemon runs on Linux/macOS; on Windows use srv-desktop, srv join, srv exec, srv edit, srv push/pull, srv sync, srv mcp, srv panel, srv access, or srv update"
    ))
}
