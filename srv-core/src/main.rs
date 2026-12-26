//! `srv-rs` — Unified Ultra-Low-RAM Pure-Rust SRV Daemon & CLI
//! (gateway, PTY worker, admin provisioner, browser CDP, MCP v3 stdio, join, exec, sessions, access, stats, rss-probe).

use http::Method;
use srv_core::browser::{spawn_browser_unix, BrowserManager};
use srv_core::cli_client::{
    claim_invite_http, load_configured_node, node_api_call, parse_join_target,
};
use srv_core::gateway::{spawn_gateway, GatewayConfig, GatewayState, WebSettings};
use srv_core::grants::{Grant, GrantStore};
use srv_core::mcp::{install_mcp_config, McpServer};
use srv_core::proc_stats::{read_system_stats_uncached, self_vm_rss_kib};
use srv_core::provision::{spawn_admin_unix, LinuxProvisioner};
use srv_core::pty_worker::{spawn_worker_unix, LaunchSpec, PtyHub};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

fn default_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/root"))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("stats") => {
            let st = read_system_stats_uncached();
            let rss_kib = self_vm_rss_kib();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "system": st,
                    "self_rss_kib": rss_kib,
                    "self_rss_mb": (rss_kib as f64) / 1024.0,
                }))?
            );
        }
        Some("rss-probe") => {
            let rss_idle = self_vm_rss_kib();
            let tmp = std::env::temp_dir().join(format!("srv-rs-probe-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&tmp);
            let worker_sock = tmp.join("worker.sock");
            let browser_sock = tmp.join("browser.sock");
            let admin_sock = tmp.join("admin.sock");

            let hub = PtyHub::new(tmp.clone());
            let wh = spawn_worker_unix(worker_sock.clone(), hub.clone()).await?;
            let bh = spawn_browser_unix(browser_sock.clone(), BrowserManager::new(tmp.clone())).await?;
            let ah = spawn_admin_unix(admin_sock.clone(), Arc::new(LinuxProvisioner::default())).await?;

            let mut grants = Vec::with_capacity(64);
            for i in 0..64 {
                grants.push(Grant {
                    id: format!("worker{i}"),
                    label: format!("Worker {i}"),
                    token: format!("tok-bench-{i:032}"),
                    token_version: 1,
                    status: "active".into(),
                    allow_desktop: true,
                    allow_web: true,
                    allow_shell: true,
                    ..Default::default()
                });
            }
            let store = Arc::new(GrantStore::from_grants_in_memory(grants));
            let state = GatewayState::new(
                GatewayConfig {
                    domain: "srv.local".into(),
                    owner_key: "owner-probe-key".into(),
                    signing_secret: "signing-probe-secret".into(),
                    owner_upstream: Some(worker_sock.clone()),
                    browser_upstream: Some(browser_sock.clone()),
                    admin_upstream: Some(admin_sock.clone()),
                    ..Default::default()
                },
                store,
            );
            let (addr, handle) = spawn_gateway("127.0.0.1:0".parse()?, state).await?;

            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for _ in 0..200 {
                let mut s = tokio::net::TcpStream::connect(addr).await?;
                s.write_all(b"GET /api/system/stats HTTP/1.1\r\nHost: srv.local\r\nAuthorization: Bearer owner-probe-key\r\nConnection: close\r\n\r\n").await?;
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf).await?;
            }
            let rss_gw = self_vm_rss_kib();

            let mut ids = Vec::new();
            for i in 0..4 {
                let sess = hub.spawn_session(
                    LaunchSpec {
                        agent: "shell".into(),
                        name: format!("probe-{i}"),
                        cols: 120,
                        rows: 40,
                        ..Default::default()
                    },
                    String::new(),
                )?;
                sess.write_input("prompt", "echo ok", "")?;
                ids.push(sess.id.clone());
            }
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            let rss_4pty = self_vm_rss_kib();

            println!(
                "srv-rs VmRSS breakdown (vs Go total 148.2 MiB on srv1):\n  idle binary:                                   {:>6} KiB ({:.2} MiB)\n  gateway (64 grants + 200 HTTP reqs):           {:>6} KiB ({:.2} MiB)  [Go srv-public:   17.9 MiB]\n  gateway + admin + browser + 4 live 120x40 PTY: {:>6} KiB ({:.2} MiB)  [Go srv-personal: 103.9 MiB]",
                rss_idle,
                rss_idle as f64 / 1024.0,
                rss_gw,
                rss_gw as f64 / 1024.0,
                rss_4pty,
                rss_4pty as f64 / 1024.0,
            );

            for id in &ids {
                hub.close(id);
            }
            handle.abort();
            wh.abort();
            bh.abort();
            ah.abort();
            let _ = std::fs::remove_dir_all(&tmp);
        }
        Some("gateway") => {
            let mut settings_path: Option<PathBuf> = None;
            let mut listen = String::new();
            let mut grants_path: Option<PathBuf> = None;
            let mut domain = String::new();
            let mut owner_key = std::env::var("SRV_OWNER_KEY").unwrap_or_default();
            let mut signing = std::env::var("SRV_SIGNING_KEY").unwrap_or_default();
            let mut upstream: Option<PathBuf> = None;
            let mut owner_upstream: Option<PathBuf> = None;
            let mut browser_upstream: Option<PathBuf> = None;
            let mut admin_upstream: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--settings" if i + 1 < args.len() => { settings_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    "--listen" if i + 1 < args.len() => { listen = args[i + 1].clone(); i += 2; }
                    "--grants" if i + 1 < args.len() => { grants_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    "--domain" if i + 1 < args.len() => { domain = args[i + 1].clone(); i += 2; }
                    "--owner-key" if i + 1 < args.len() => { owner_key = args[i + 1].clone(); i += 2; }
                    "--signing" if i + 1 < args.len() => { signing = args[i + 1].clone(); i += 2; }
                    "--upstream" if i + 1 < args.len() => { upstream = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    "--owner-upstream" if i + 1 < args.len() => { owner_upstream = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    "--browser-upstream" if i + 1 < args.len() => { browser_upstream = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    "--admin-upstream" if i + 1 < args.len() => { admin_upstream = Some(PathBuf::from(&args[i + 1])); i += 2; }
                    _ => i += 1,
                }
            }
            let cfg_dir = default_home().join(".config/srv");
            let sp = settings_path.unwrap_or_else(|| cfg_dir.join("web.yaml"));
            let gp = grants_path.unwrap_or_else(|| cfg_dir.join("grants.json"));
            let gsp = gp.parent().map(|p| p.join("grant_sessions.json"));

            let mut cfg = if sp.is_file() {
                let ws = WebSettings::load(&sp)?;
                if listen.is_empty() && !ws.listen.is_empty() {
                    listen = ws.listen.clone();
                }
                GatewayConfig::from_web_settings(
                    ws,
                    owner_upstream,
                    upstream,
                    browser_upstream,
                    admin_upstream,
                    gsp,
                )
            } else {
                GatewayConfig {
                    domain: if domain.is_empty() { "srv.local".into() } else { domain },
                    owner_key,
                    signing_secret: if signing.is_empty() { "dev-sign".into() } else { signing },
                    owner_upstream,
                    team_upstream: upstream,
                    browser_upstream,
                    admin_upstream,
                    grant_sessions_path: gsp,
                    ..Default::default()
                }
            };
            if listen.is_empty() {
                listen = "127.0.0.1:18788".into();
            }
            if cfg.domain.is_empty() {
                cfg.domain = "srv.local".into();
            }

            let store = Arc::new(GrantStore::open(&gp)?);
            let state = GatewayState::new(cfg, store);
            let addr: SocketAddr = listen.parse()?;
            let (bound, _handle) = spawn_gateway(addr, state).await?;
            eprintln!("srv-rs gateway listening on http://{bound} (VmRSS={} KiB)", self_vm_rss_kib());
            tokio::signal::ctrl_c().await?;
        }
        Some("worker") => {
            let mut sock = default_home().join(".srv-web/pty.sock");
            let mut admin_sock: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--socket" | "--worker-socket" if i + 1 < args.len() => {
                        sock = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--admin-socket" if i + 1 < args.len() => {
                        admin_sock = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            let hub = PtyHub::new(default_home());
            let _wh = spawn_worker_unix(sock.clone(), hub).await?;
            let _ah = if let Some(asock) = &admin_sock {
                Some(spawn_admin_unix(asock.clone(), Arc::new(LinuxProvisioner::default())).await?)
            } else {
                None
            };
            eprintln!(
                "srv-rs PTY worker listening on unix://{} (VmRSS={} KiB)",
                sock.display(),
                self_vm_rss_kib()
            );
            tokio::signal::ctrl_c().await?;
        }
        Some("browser") => {
            let mut sock = PathBuf::from("/run/srv-browser/browser.sock");
            let mut i = 1;
            while i < args.len() {
                if (args[i] == "--socket" || args[i] == "--browser-socket") && i + 1 < args.len() {
                    sock = PathBuf::from(&args[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            let mgr = BrowserManager::new(default_home());
            let _handle = spawn_browser_unix(sock.clone(), mgr).await?;
            eprintln!("srv-rs browser CDP daemon listening on unix://{} (VmRSS={} KiB)", sock.display(), self_vm_rss_kib());
            tokio::signal::ctrl_c().await?;
        }
        Some("mcp") => {
            if args.get(1).map(String::as_str) == Some("install") {
                let exe = std::env::current_exe()?;
                let paths = install_mcp_config(&default_home(), &exe)?;
                for p in paths {
                    println!("installed srv-rs mcp -> {}", p.display());
                }
                return Ok(());
            }
            let mut cfg_path = default_home().join(".config/srv/config.yaml");
            let mut default_host = String::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--config" if i + 1 < args.len() => { cfg_path = PathBuf::from(&args[i + 1]); i += 2; }
                    "--host" if i + 1 < args.len() => { default_host = args[i + 1].clone(); i += 2; }
                    _ => i += 1,
                }
            }
            let server = McpServer::new(cfg_path, default_host);
            server.serve_stdio().await?;
        }
        Some("join") => {
            let Some(link) = args.get(1) else {
                anyhow::bail!("usage: srv-rs join <https://host/join/CODE | srv://join?host=...&code=...>");
            };
            let target = parse_join_target(link)?;
            if !target.invite_code.is_empty() {
                let host_name = std::fs::read_to_string("/etc/hostname")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "srv-rs".into());
                let claimed = claim_invite_http(&target.base_url, &target.invite_code, &host_name).await?;
                println!("{}", serde_json::to_string_pretty(&claimed)?);
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "alias": target.default_alias,
                        "url": target.base_url,
                        "token_len": target.token.len(),
                    }))?
                );
            }
        }
        Some("exec") => {
            let mut host: Option<String> = None;
            let mut cmd_parts = Vec::new();
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--host" && i + 1 < args.len() {
                    host = Some(args[i + 1].clone());
                    i += 2;
                } else {
                    cmd_parts.push(args[i].clone());
                    i += 1;
                }
            }
            let cfg_path = default_home().join(".config/srv/config.yaml");
            let node = load_configured_node(&cfg_path, host.as_deref())?;
            let resp = node_api_call(
                &node.url,
                &node.token,
                Method::POST,
                "/api/exec",
                Some(&serde_json::json!({ "cmd": cmd_parts.join(" ") })),
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        Some("sessions") => {
            let mut host: Option<String> = None;
            let mut compact = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--host" if i + 1 < args.len() => { host = Some(args[i + 1].clone()); i += 2; }
                    "--compact" => { compact = true; i += 1; }
                    _ => i += 1,
                }
            }
            let cfg_path = default_home().join(".config/srv/config.yaml");
            let node = load_configured_node(&cfg_path, host.as_deref())?;
            let path = if compact { "/api/sessions?compact=1" } else { "/api/sessions" };
            let resp = node_api_call(&node.url, &node.token, Method::GET, path, None).await?;
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        Some("access") => {
            let verb = args.get(1).map(String::as_str).unwrap_or("list");
            let cfg_path = default_home().join(".config/srv/config.yaml");
            let node = load_configured_node(&cfg_path, None)?;
            let resp = match verb {
                "list" => node_api_call(&node.url, &node.token, Method::GET, "/api/admin/grants", None).await?,
                "invite" => {
                    let id = args.get(2).ok_or_else(|| anyhow::anyhow!("missing grant id"))?;
                    node_api_call(&node.url, &node.token, Method::POST, &format!("/api/admin/grants/{id}/invite"), None).await?
                }
                "revoke-device" => {
                    let id = args.get(2).ok_or_else(|| anyhow::anyhow!("missing grant id"))?;
                    let dev = args.get(3).ok_or_else(|| anyhow::anyhow!("missing device id"))?;
                    node_api_call(&node.url, &node.token, Method::DELETE, &format!("/api/admin/grants/{id}/devices/{dev}"), None).await?
                }
                "rm" => {
                    let id = args.get(2).ok_or_else(|| anyhow::anyhow!("missing grant id"))?;
                    node_api_call(&node.url, &node.token, Method::DELETE, &format!("/api/admin/grants/{id}"), None).await?
                }
                _ => anyhow::bail!("usage: srv-rs access <list|invite <id>|revoke-device <id> <dev>|rm <id>>"),
            };
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        _ => {
            eprintln!("usage: srv-rs <gateway|worker|browser|mcp [install]|join|exec|sessions|access|stats|rss-probe>");
        }
    }
    Ok(())
}
