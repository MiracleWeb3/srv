//! Pure-Rust Setup (`srv init`, `srv setup`, `srv doctor`) & SSH Host Config Manager.
//!
//! Replaces Go `internal/setup` and `internal/diagnostic` cleanly across Linux, macOS, and Windows.

use crate::agents::{default_agents, probe_binary_installed_uncached};
use crate::config::{
    default_config_path, default_home_dir, load_config, save_config_atomic, valid_alias,
    valid_no_ctrl, Config, Project, Server,
};
use anyhow::{anyhow, Result};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const ALACRITTY_TMPL: &str = include_str!("../templates/alacritty.toml");
const GHOSTTY_TMPL: &str = include_str!("../templates/ghostty.conf");
const WEZTERM_TMPL: &str = include_str!("../templates/wezterm.lua");

const SSH_INCLUDE_LINE: &str = "Include ~/.ssh/srv-hosts.conf";

pub fn parse_ssh_address(raw: &str) -> Option<(String, String)> {
    let v = raw.trim();
    if v.is_empty() || v.starts_with('-') || !valid_no_ctrl(v) {
        return None;
    }
    if let Some(rest) = v.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = if let Some(p) = after.strip_prefix(':') {
            let n: u16 = p.parse().ok()?;
            if n == 0 {
                return None;
            }
            n.to_string()
        } else if after.is_empty() {
            "22".to_string()
        } else {
            return None;
        };
        return Some((host.to_string(), port));
    }
    if let Some((h, p)) = v.rsplit_once(':') {
        if !h.contains(':') {
            let n: u16 = p.parse().ok()?;
            if n == 0 {
                return None;
            }
            return Some((h.to_string(), n.to_string()));
        }
    }
    Some((v.to_string(), "22".to_string()))
}

pub fn add_ssh_host(alias: &str, target: &str) -> Result<()> {
    let alias = alias.trim();
    let target = target.trim();
    if !valid_alias(alias) {
        return Err(anyhow!("invalid SSH alias {alias:?}"));
    }
    let (user, addr) = match target.split_once('@') {
        Some((u, a)) => (u.trim().to_string(), a.trim()),
        None => (
            std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "root".into()),
            target,
        ),
    };
    let (host, port) = parse_ssh_address(addr)
        .ok_or_else(|| anyhow!("invalid address {target:?} (expected user@host[:port])"))?;
    write_ssh_host(&default_home_dir(), alias, &host, &port, &user)
}

pub fn write_ssh_host(
    home: &Path,
    alias: &str,
    host: &str,
    port: &str,
    username: &str,
) -> Result<()> {
    let ssh_dir = home.join(".ssh");
    fs::create_dir_all(&ssh_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&ssh_dir, fs::Permissions::from_mode(0o700));
        let ctrl_dir = ssh_dir.join("srv-control");
        let _ = fs::create_dir_all(&ctrl_dir);
        let _ = fs::set_permissions(&ctrl_dir, fs::Permissions::from_mode(0o700));
    }

    let managed = ssh_dir.join("srv-hosts.conf");
    let existing = fs::read_to_string(&managed).unwrap_or_default();
    let needle = format!("Host {alias}");
    if existing.lines().any(|l| l.trim() == needle) {
        return Err(anyhow!("SSH alias {alias:?} already exists"));
    }

    let mut block = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        block.push('\n');
    }
    block.push_str(&format!(
        "Host {alias}\n  HostName {host}\n  User {username}\n  Port {port}\n  ServerAliveInterval 3\n  ServerAliveCountMax 3\n"
    ));
    #[cfg(unix)]
    block.push_str("  ControlMaster auto\n  ControlPath ~/.ssh/srv-control/%C\n  ControlPersist 10m\n");
    block.push('\n');

    let updated = format!("{existing}{block}");
    fs::write(&managed, updated)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&managed, fs::Permissions::from_mode(0o600));
    }

    let main_cfg = ssh_dir.join("config");
    let main_existing = fs::read_to_string(&main_cfg).unwrap_or_default();
    if !main_existing.lines().any(|l| l.trim() == SSH_INCLUDE_LINE) {
        let next = if main_existing.is_empty() {
            format!("{SSH_INCLUDE_LINE}\n")
        } else {
            format!("{SSH_INCLUDE_LINE}\n\n{main_existing}")
        };
        fs::write(&main_cfg, next)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&main_cfg, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

pub fn run_init_wizard() -> Result<()> {
    let cfg_path = default_config_path();
    if cfg_path.exists() {
        println!("srv config is already set up: {}", cfg_path.display());
        return Ok(());
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut ask = |label: &str, fallback: &str| -> Result<String> {
        loop {
            if fallback.is_empty() {
                print!("{label}: ");
            } else {
                print!("{label} [{fallback}]: ");
            }
            io::stdout().flush()?;
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 && line.is_empty() {
                return Err(anyhow!("setup aborted"));
            }
            let ans = line.trim();
            let val = if ans.is_empty() { fallback } else { ans };
            if !val.is_empty() {
                return Ok(val.to_string());
            }
        }
    };

    println!("◆ srv · first server");
    let alias = ask("SSH alias", "work")?;
    if !valid_alias(&alias) {
        return Err(anyhow!("invalid SSH alias {alias:?}"));
    }
    let address = ask("IP or hostname", "")?;
    let (host, port) =
        parse_ssh_address(&address).ok_or_else(|| anyhow!("invalid address {address:?}"))?;
    let default_user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".into());
    let username = ask("SSH user", &default_user)?;
    let project = ask("Projects directory on server", "~")?;

    let _ = write_ssh_host(&default_home_dir(), &alias, &host, &port, &username);
    let mut cfg = Config::default();
    cfg.servers.push(Server {
        host: alias.clone(),
        color: "#89b4fa".into(),
        dir: project.clone(),
        projects: vec![Project {
            name: "Projects".into(),
            dir: project.clone(),
        }],
        scan_roots: vec![project],
        ..Default::default()
    });
    save_config_atomic(&cfg_path, &cfg)?;
    println!("Done. Test server access by running: ssh {alias}");
    Ok(())
}

pub fn run_setup_terminal(name: &str) -> Result<()> {
    let conf_root = default_config_path()
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_home_dir().join(".config"));
    let (dst, header, body) = match name {
        "alacritty" => (
            conf_root.join("alacritty").join("alacritty.toml"),
            "# Managed by srv setup\n",
            ALACRITTY_TMPL,
        ),
        "ghostty" => (
            conf_root.join("ghostty").join("config"),
            "# Managed by srv setup\n",
            GHOSTTY_TMPL,
        ),
        "wezterm" => (
            conf_root.join("wezterm").join("wezterm.lua"),
            "-- Managed by srv setup\n",
            WEZTERM_TMPL,
        ),
        _ => return Err(anyhow!("usage: srv setup wezterm | ghostty | alacritty")),
    };
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&dst, format!("{header}{body}"))?;
    println!("{}", dst.display());
    Ok(())
}

pub fn run_doctor() -> Result<()> {
    println!(
        "Engine · Pure-Rust SRV v{} ({}/{})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let home = default_home_dir();
    let cfg_path = default_config_path();
    let installed_agents: Vec<String> = default_agents()
        .into_iter()
        .filter(|a| probe_binary_installed_uncached(&a.command[0], &home))
        .map(|a| a.name)
        .collect();
    println!(
        "[✓] AI agent registry — {} presets · local: {}",
        default_agents().len(),
        if installed_agents.is_empty() {
            "none (available on remote nodes)".to_string()
        } else {
            installed_agents.join(", ")
        }
    );

    let ssh_ok = Command::new("ssh").arg("-V").output().is_ok();
    println!(
        "[{}] OpenSSH — {}",
        if ssh_ok { "✓" } else { "·" },
        if ssh_ok { "available" } else { "not found in PATH" }
    );

    match load_config(&cfg_path) {
        Ok(cfg) => {
            let nodes = cfg.servers.iter().filter(|s| s.is_node()).count();
            println!(
                "[✓] Config — {} ({} servers, {} HTTPS nodes)",
                cfg_path.display(),
                cfg.servers.len(),
                nodes
            );
        }
        Err(_) => {
            println!(
                "[·] Config — {} not initialized yet (run `srv join <link>` or `srv init`)",
                cfg_path.display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_host_writer_and_address_parser_work() {
        assert_eq!(
            parse_ssh_address("1.2.3.4:2222"),
            Some(("1.2.3.4".into(), "2222".into()))
        );
        assert_eq!(
            parse_ssh_address("example.com"),
            Some(("example.com".into(), "22".into()))
        );
        let tmp = std::env::temp_dir().join(format!("srv-ssh-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        write_ssh_host(&tmp, "box1", "10.0.0.5", "22", "root").unwrap();
        let managed = fs::read_to_string(tmp.join(".ssh/srv-hosts.conf")).unwrap();
        assert!(managed.contains("Host box1"));
        assert!(managed.contains("HostName 10.0.0.5"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
