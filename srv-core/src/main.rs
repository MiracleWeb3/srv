//! `srv` / `srv-rs` — Unified 100% Pure-Rust Zero-GC SRV Server, Gateway, Worker, Panel & CLI.

use http::Method;
use srv_core::cli_client::{load_configured_node, node_api_call};
use srv_core::config::{default_config_path, default_home_dir};
use srv_core::feedback::{run_hook_drain_cli, run_hook_emit_cli, run_watch_cli};
use srv_core::mcp::{export_tool_schemas, install_mcp_config, McpServer};
use srv_core::onboard::{
    run_add_server_cli, run_deploy_script, MOBILE_ZONES_SCRIPT, NODE_DEPLOY_SCRIPT,
};
use srv_core::panel::run_panel_cli;
use srv_core::proc_stats::{read_system_stats_uncached, self_vm_rss_kib};
use srv_core::setup::{run_doctor, run_init_wizard, run_setup_terminal};
use srv_core::swiss::{
    run_access_cli, run_edit_cli, run_exec_cli, run_hosts_cli, run_join_cli,
    run_ssh_interactive_cli, run_sync_cli, run_transfer_cli, run_web_cli,
};
use srv_core::updater::{run_update_cli, CURRENT_VERSION};
use std::path::PathBuf;

fn print_help() {
    println!(
        "SRV v{CURRENT_VERSION} (100% Pure Rust)\n\
         Usage:\n\
         \x20 srv web [--worker-socket S | --browser-socket S | --upstream S --owner-upstream S ...] | ls | close | rename\n\
         \x20 srv gateway | worker | browser             (explicit pure-Rust daemon modes)\n\
         \x20 srv exec [--host H] [--dir D] [--argv] [--json] -- <cmd...>\n\
         \x20 srv edit [--host H] [--all] <path> <target> <replacement>\n\
         \x20 srv push|pull [--host H] <src> <dst>\n\
         \x20 srv sync push|pull [--host H] <local_dir> <remote_dir>\n\
         \x20 srv join <https://host/join/CODE | srv://join?...> [--alias NAME]\n\
         \x20 srv access [list|invite|pause|resume|kick|rotate|revoke-device|rm|requests|approve|deny|protected]\n\
         \x20 srv sessions [--host H] [--compact]\n\
         \x20 srv watch [--host H] [--parent ID] [--sessions A,B] [--once|--stream] [--json]\n\
         \x20 srv hook-emit|hook-drain [--harness agy|claude] [--event NAME]\n\
         \x20 srv mcp [install | export-schemas <dir> | --host H]\n\
         \x20 srv panel [--listen 127.0.0.1:0]\n\
         \x20 srv add-server <user@host> [--alias NAME] [--domain D] [--probe]\n\
         \x20 srv deploy-node|deploy-web <user@host> [domain]\n\
         \x20 srv update [--cli|--desktop|--all|--check]\n\
         \x20 srv init | setup <alacritty|ghostty|wezterm> | hosts | run --host H | doctor | stats | rss-probe | --version"
    );
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = dispatch(&args).await;
    match res {
        Ok(code) => {
            if code != 0 {
                std::process::exit(code);
            }
        }
        Err(e) => {
            eprintln!("srv: {e}");
            std::process::exit(1);
        }
    }
}

async fn dispatch(args: &[String]) -> anyhow::Result<i32> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };

    match sub {
        "--version" | "-V" | "version" => {
            println!("srv {CURRENT_VERSION} (rust)");
            Ok(0)
        }
        "--help" | "-h" | "help" => {
            print_help();
            Ok(0)
        }
        "web" => {
            run_web_cli(rest).await?;
            Ok(0)
        }
        "exec" => run_exec_cli(rest).await,
        "edit" => {
            run_edit_cli(rest).await?;
            Ok(0)
        }
        "push" | "pull" => {
            run_transfer_cli(sub, rest).await?;
            Ok(0)
        }
        "sync" => {
            run_sync_cli(rest).await?;
            Ok(0)
        }
        "join" => {
            run_join_cli(rest).await?;
            Ok(0)
        }
        "access" => {
            if rest.iter().any(|a| a == "--web" || a == "-web") {
                run_panel_cli(&[]).await?;
                return Ok(0);
            }
            run_access_cli(rest).await?;
            Ok(0)
        }
        "sessions" => {
            let mut host: Option<String> = None;
            let mut compact = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--host" | "-host" if i + 1 < rest.len() => {
                        host = Some(rest[i + 1].clone());
                        i += 2;
                    }
                    "--compact" => {
                        compact = true;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            let node = load_configured_node(&default_config_path(), host.as_deref())?;
            let path = if compact {
                "/api/sessions?compact=1"
            } else {
                "/api/sessions"
            };
            let resp = node_api_call(&node.url, &node.token, Method::GET, path, None).await?;
            println!("{}", serde_json::to_string_pretty(&resp)?);
            Ok(0)
        }
        "hook-emit" => run_hook_emit_cli(rest).await,
        "hook-drain" => run_hook_drain_cli(rest).await,
        "watch" => run_watch_cli(rest).await,
        "mcp" => {
            if rest.first().map(String::as_str) == Some("install") {
                let exe = std::env::current_exe()?;
                let paths = install_mcp_config(&default_home_dir(), &exe)?;
                for p in paths {
                    println!("installed srv mcp -> {}", p.display());
                }
                return Ok(0);
            }
            if rest.first().map(String::as_str) == Some("export-schemas") {
                let dir = rest
                    .get(1)
                    .map(PathBuf::from)
                    .unwrap_or_else(|| default_home_dir().join(".gemini/antigravity/mcp/srv"));
                let n = export_tool_schemas(&dir)?;
                println!("exported {n} MCP schemas -> {}", dir.display());
                return Ok(0);
            }
            let mut cfg_path = default_config_path();
            let mut default_host = String::new();
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--config" if i + 1 < rest.len() => {
                        cfg_path = PathBuf::from(&rest[i + 1]);
                        i += 2;
                    }
                    "--host" if i + 1 < rest.len() => {
                        default_host = rest[i + 1].clone();
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            let server = McpServer::new(cfg_path, default_host);
            server.serve_stdio().await?;
            Ok(0)
        }
        "panel" => {
            run_panel_cli(rest).await?;
            Ok(0)
        }
        "add-server" => {
            run_add_server_cli(rest).await?;
            Ok(0)
        }
        "deploy-node" => {
            run_deploy_script(NODE_DEPLOY_SCRIPT, rest)?;
            Ok(0)
        }
        "deploy-web" => {
            run_deploy_script(MOBILE_ZONES_SCRIPT, rest)?;
            Ok(0)
        }
        "update" => {
            run_update_cli(rest).await?;
            Ok(0)
        }
        "init" => {
            run_init_wizard()?;
            Ok(0)
        }
        "setup" => {
            let name = rest
                .first()
                .map(String::as_str)
                .ok_or_else(|| anyhow::anyhow!("usage: srv setup wezterm | ghostty | alacritty"))?;
            run_setup_terminal(name)?;
            Ok(0)
        }
        "hosts" => {
            run_hosts_cli()?;
            Ok(0)
        }
        "run" => {
            run_ssh_interactive_cli(rest)?;
            Ok(0)
        }
        "doctor" => {
            run_doctor()?;
            Ok(0)
        }
        "stats" => {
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
            Ok(0)
        }
        #[cfg(unix)]
        "gateway" | "worker" | "browser" => {
            let mut forwarded = Vec::with_capacity(rest.len() + 2);
            match sub {
                "worker" => {
                    if !rest.iter().any(|a| a == "--worker-socket" || a == "--socket") {
                        forwarded.push("--worker-socket".into());
                        forwarded.push(default_home_dir().join(".srv-web/pty.sock").to_string_lossy().into_owned());
                    }
                    for a in rest {
                        if a == "--socket" {
                            forwarded.push("--worker-socket".into());
                        } else {
                            forwarded.push(a.clone());
                        }
                    }
                }
                "browser" => {
                    if !rest.iter().any(|a| a == "--browser-socket" || a == "--socket") {
                        forwarded.push("--browser-socket".into());
                        forwarded.push("/run/srv-browser/browser.sock".into());
                    }
                    for a in rest {
                        if a == "--socket" {
                            forwarded.push("--browser-socket".into());
                        } else {
                            forwarded.push(a.clone());
                        }
                    }
                }
                _ => forwarded.extend_from_slice(rest),
            }
            run_web_cli(&forwarded).await?;
            Ok(0)
        }
        #[cfg(unix)]
        "rss-probe" => {
            run_rss_probe().await?;
            Ok(0)
        }
        "start" => {
            let cfg_path = default_config_path();
            if !cfg_path.exists() {
                run_init_wizard()?;
            } else {
                run_panel_cli(&[]).await?;
            }
            Ok(0)
        }
        _ => {
            print_help();
            Ok(1)
        }
    }
}

#[cfg(unix)]
async fn run_rss_probe() -> anyhow::Result<()> {
    use srv_core::browser::{spawn_browser_unix, BrowserManager};
    use srv_core::gateway::{spawn_gateway, GatewayConfig, GatewayState};
    use srv_core::grants::{Grant, GrantStore};
    use srv_core::provision::{spawn_admin_unix, LinuxProvisioner};
    use srv_core::pty_worker::{spawn_worker_unix, LaunchSpec, PtyHub};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
        "srv (Pure Rust) VmRSS breakdown (vs Go total 148.2 MiB on srv1):\n  idle binary:                                   {:>6} KiB ({:.2} MiB)\n  gateway (64 grants + 200 HTTP reqs):           {:>6} KiB ({:.2} MiB)  [Go srv-public:   19.8 MiB]\n  gateway + admin + browser + 4 live 120x40 PTY: {:>6} KiB ({:.2} MiB)  [Go srv-personal: 95.7 MiB]",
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
    Ok(())
}
