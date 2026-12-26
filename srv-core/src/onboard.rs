//! Pure-Rust Smart Server Onboarding (`srv add-server`, `srv deploy-node`, `srv deploy-web`).
//!
//! Replaces Go `internal/onboard` + `deploy/embed.go`: probes target Linux hosts over SSH,
//! uploads the matching Rust `srv-linux-{amd64,arm64}` binary, executes the embedded
//! `deploy/srv-node.sh` or `deploy/mobile-zones.sh` bootstrap script, and saves the new
//! HTTPS node directly into `~/.config/srv/config.yaml`.

use crate::cli_client::parse_join_target;
use crate::config::{default_config_path, upsert_node_server, valid_alias, Server};
use crate::setup::add_ssh_host;
use crate::updater::{cli_asset_name, download_verified_asset, fetch_best_manifest};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub const NODE_DEPLOY_SCRIPT: &str = include_str!("../../deploy/srv-node.sh");
pub const MOBILE_ZONES_SCRIPT: &str = include_str!("../../deploy/mobile-zones.sh");

const PROBE_SCRIPT: &str = r#"set -u
os_id=unknown
os_pretty="$(uname -s)"
if [ -r /etc/os-release ]; then
  os_id=$(awk -F= '/^ID=/{gsub(/"/,"",$2); print $2; exit}' /etc/os-release)
  os_pretty=$(awk -F= '/^PRETTY_NAME=/{gsub(/"/,"",$2); print $2; exit}' /etc/os-release)
fi
printf 'OS_ID=%s\n' "$os_id"
printf 'OS_PRETTY=%s\n' "$os_pretty"
printf 'KERNEL=%s\n' "$(uname -s)"
printf 'MACHINE=%s\n' "$(uname -m)"
printf 'UID=%s\n' "$(id -u)"
if [ "$(id -u)" = "0" ] || (command -v sudo >/dev/null 2>&1 && sudo -n true >/dev/null 2>&1); then
  printf 'HAS_SUDO=1\n'
else
  printf 'HAS_SUDO=0\n'
fi
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
  printf 'HAS_SYSTEMD=1\n'
else
  printf 'HAS_SYSTEMD=0\n'
fi
command -v caddy >/dev/null 2>&1 && printf 'HAS_CADDY=1\n' || printf 'HAS_CADDY=0\n'
mem_mb=$(awk '/^MemTotal:/{printf "%d", $2/1024; exit}' /proc/meminfo 2>/dev/null || echo 0)
printf 'MEM_MB=%s\n' "${mem_mb:-0}"
cpus=$(nproc 2>/dev/null || echo 1)
printf 'CPUS=%s\n' "${cpus:-1}"
"#;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeResult {
    pub os_id: String,
    pub os_pretty: String,
    pub kernel: String,
    pub arch: String,
    pub uid: u32,
    pub has_sudo: bool,
    pub has_systemd: bool,
    pub has_caddy: bool,
    pub mem_mb: u64,
    pub cpus: u32,
    pub recommended_mode: String,
}

pub fn derive_alias(target: &str) -> String {
    let mut s = target.trim();
    if let Some((_, after)) = s.split_once('@') {
        s = after;
    }
    if let Some((host, _)) = s.rsplit_once(':') {
        if !host.contains(':') {
            s = host;
        }
    }
    s = s.trim_matches(|c| c == '[' || c == ']');
    let raw = if s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && s.contains('.') {
        format!("srv-{}", s.replace('.', "-"))
    } else {
        s.split('.').next().unwrap_or("server").to_string()
    };
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| matches!(c, '-' | '.' | '_'));
    if trimmed.is_empty() || !valid_alias(trimmed) {
        "server".into()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn ssh_base_args(target: &str) -> Vec<String> {
    let mut args = vec![
        "-T".into(),
        "-oBatchMode=yes".into(),
        "-oConnectTimeout=10".into(),
        "-oStrictHostKeyChecking=accept-new".into(),
    ];
    let (user_part, host_part) = match target.trim().split_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, target.trim()),
    };
    let (host, port) = match host_part.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.parse::<u16>().is_ok() => (h, Some(p)),
        _ => (host_part, None),
    };
    if let Some(p) = port {
        args.push("-p".into());
        args.push(p.into());
    }
    args.push("--".into());
    args.push(match user_part {
        Some(u) => format!("{u}@{host}"),
        None => host.into(),
    });
    args
}

fn run_ssh_script(target: &str, remote_cmd: &str, script: &[u8]) -> Result<String> {
    let mut args = ssh_base_args(target);
    args.push(remote_cmd.to_string());
    let mut child = Command::new("ssh")
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(script)?;
    }
    let out = child.wait_with_output()?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        return Err(anyhow!("ssh command failed: {}", combined.trim()));
    }
    Ok(combined)
}

pub fn probe_server(target: &str) -> Result<ProbeResult> {
    let out = run_ssh_script(target, "sh -s", PROBE_SCRIPT.as_bytes())?;
    let mut res = ProbeResult::default();
    for line in out.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "OS_ID" => res.os_id = v.trim().into(),
                "OS_PRETTY" => res.os_pretty = v.trim().into(),
                "KERNEL" => res.kernel = v.trim().into(),
                "MACHINE" => {
                    res.arch = match v.trim() {
                        "x86_64" | "amd64" => "amd64".into(),
                        "aarch64" | "arm64" => "arm64".into(),
                        other => other.into(),
                    };
                }
                "UID" => res.uid = v.trim().parse().unwrap_or(1000),
                "HAS_SUDO" => res.has_sudo = v.trim() == "1",
                "HAS_SYSTEMD" => res.has_systemd = v.trim() == "1",
                "HAS_CADDY" => res.has_caddy = v.trim() == "1",
                "MEM_MB" => res.mem_mb = v.trim().parse().unwrap_or(0),
                "CPUS" => res.cpus = v.trim().parse().unwrap_or(1),
                _ => {}
            }
        }
    }
    res.recommended_mode = if res.has_sudo && res.has_systemd {
        "full-node".into()
    } else {
        "ssh-only".into()
    };
    Ok(res)
}

fn parse_join_url(output: &str) -> Option<String> {
    for line in output.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("SRV_NODE_JOIN_URL=") {
            if rest.starts_with("https://") {
                return Some(rest.trim().to_string());
            }
        }
    }
    None
}

async fn upload_srv_binary(target: &str, arch: &str, sudo_prefix: &str, dst: &str) -> Result<()> {
    let bytes = if std::env::consts::OS == "linux"
        && ((std::env::consts::ARCH == "x86_64" && arch == "amd64")
            || (std::env::consts::ARCH == "aarch64" && arch == "arm64"))
    {
        std::fs::read(std::env::current_exe()?)?
    } else {
        let asset = cli_asset_name("linux", arch)
            .ok_or_else(|| anyhow!("unsupported remote Linux arch: {arch}"))?;
        let (base, manifest) = fetch_best_manifest().await?;
        let expected = manifest
            .assets
            .get(asset)
            .map(|a| a.sha256.as_str())
            .unwrap_or("");
        download_verified_asset(&base, asset, expected)
            .await?
            .to_vec()
    };
    let remote_cmd = format!(
        "{sudo_prefix}sh -c 'mkdir -p \"$(dirname \"{dst}\")\" && cat > \"{dst}.new\" && chmod 0755 \"{dst}.new\" && mv -f \"{dst}.new\" \"{dst}\"'"
    );
    run_ssh_script(target, &remote_cmd, &bytes)?;
    Ok(())
}

pub async fn run_add_server_cli(args: &[String]) -> Result<()> {
    let mut target = String::new();
    let mut alias = String::new();
    let mut domain = String::new();
    let mut mode = String::new();
    let mut probe_only = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--alias" | "-alias" if i + 1 < args.len() => {
                alias = args[i + 1].clone();
                i += 2;
            }
            "--domain" | "-domain" if i + 1 < args.len() => {
                domain = args[i + 1].clone();
                i += 2;
            }
            "--mode" | "-mode" if i + 1 < args.len() => {
                mode = args[i + 1].clone();
                i += 2;
            }
            "--probe" | "-probe" => {
                probe_only = true;
                i += 1;
            }
            other if !other.starts_with('-') && target.is_empty() => {
                target = other.to_string();
                i += 1;
            }
            _ => i += 1,
        }
    }
    if target.is_empty() {
        return Err(anyhow!(
            "usage: srv add-server <user@host[:port]> [--alias NAME] [--domain D] [--mode full-node|ssh-only] [--probe]"
        ));
    }
    if alias.is_empty() {
        alias = derive_alias(&target);
    }
    let _ = add_ssh_host(&alias, &target);
    let probe = probe_server(&target)?;
    if probe_only {
        println!("{}", serde_json::to_string_pretty(&probe)?);
        return Ok(());
    }
    let chosen_mode = if mode.is_empty() {
        probe.recommended_mode.clone()
    } else {
        mode
    };
    println!(
        "Probed {alias}: {} ({}) · {} CPU · {} MB RAM · mode={chosen_mode}",
        probe.os_pretty, probe.arch, probe.cpus, probe.mem_mb
    );
    let cfg_path = default_config_path();
    if chosen_mode == "full-node" {
        let sudo_prefix = if probe.uid == 0 { "" } else { "sudo -n " };
        println!("Uploading pure-Rust srv binary (linux/{})...", probe.arch);
        upload_srv_binary(&target, &probe.arch, sudo_prefix, "/usr/local/lib/srv-web/srv").await?;
        let cmd = if domain.trim().is_empty() {
            format!("{sudo_prefix}sh -s")
        } else {
            format!("{sudo_prefix}sh -s -- '{}'", domain.trim().replace('\'', "'\\''"))
        };
        println!("Running srv-node bootstrap...");
        let out = run_ssh_script(&target, &cmd, NODE_DEPLOY_SCRIPT.as_bytes())?;
        if let Some(join_url) = parse_join_url(&out) {
            let parsed = parse_join_target(&join_url)?;
            upsert_node_server(
                &cfg_path,
                Server {
                    host: alias.clone(),
                    url: parsed.base_url.clone(),
                    token: parsed.token,
                    mode: "full-node".into(),
                    os: probe.os_id,
                    arch: probe.arch,
                    ..Default::default()
                },
            )?;
            println!("Added HTTPS node '{alias}' -> {}", parsed.base_url);
            return Ok(());
        }
        println!("{out}");
    } else {
        upsert_node_server(
            &cfg_path,
            Server {
                host: alias.clone(),
                mode: "ssh-only".into(),
                os: probe.os_id,
                arch: probe.arch,
                ..Default::default()
            },
        )?;
        println!("Added SSH server '{alias}' to {}", cfg_path.display());
    }
    Ok(())
}

pub fn run_deploy_script(script: &str, args: &[String]) -> Result<()> {
    let Some(target) = args.first() else {
        return Err(anyhow!("usage: srv deploy-node|deploy-web <user@host> [domain]"));
    };
    let domain = args.get(1).map(String::as_str).unwrap_or("");
    let cmd = if domain.is_empty() {
        "sh -s".to_string()
    } else {
        format!("sh -s -- '{}'", domain.replace('\'', "'\\''"))
    };
    let out = run_ssh_script(target, &cmd, script.as_bytes())?;
    print!("{out}");
    let _ = Path::new(".");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_derivation_and_join_parse_work() {
        assert_eq!(derive_alias("root@95.133.236.222:2222"), "srv-95-133-236-222");
        assert_eq!(derive_alias("ubuntu@prod.example.com"), "prod");
        assert_eq!(
            parse_join_url("hello\nSRV_NODE_JOIN_URL=https://srv.example.com/?key=abc123\n"),
            Some("https://srv.example.com/?key=abc123".into())
        );
    }
}
