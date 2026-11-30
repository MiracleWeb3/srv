use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::transfer::io::sha256_file;

pub const DEFAULT_GITHUB_BASE: &str =
    "https://github.com/MiracleWeb3/srv/releases/latest/download";
pub const DEFAULT_MIRROR_BASE: &str = "https://get.95.133.236.222.sslip.io";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Applied { asset: String },
    Error(String),
}

pub fn desktop_asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("srv-desktop-linux-amd64"),
        ("linux", "aarch64") => Some("srv-desktop-linux-arm64"),
        ("macos", "x86_64") => Some("srv-desktop-darwin-amd64"),
        ("macos", "aarch64") => Some("srv-desktop-darwin-arm64"),
        ("windows", "x86_64") => Some("srv-desktop-windows-amd64.exe"),
        _ => None,
    }
}

pub fn release_bases() -> Vec<String> {
    if let Ok(custom) = std::env::var("SRV_RELEASE_URL") {
        let t = custom.trim().trim_end_matches('/');
        if !t.is_empty() {
            return vec![t.to_string()];
        }
    }
    vec![
        DEFAULT_GITHUB_BASE.to_string(),
        DEFAULT_MIRROR_BASE.to_string(),
    ]
}

pub fn parse_checksum(manifest: &str, asset: &str) -> Option<String> {
    for line in manifest.lines() {
        let mut parts = line.split_whitespace();
        let sum = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == asset
            && sum.len() == 64
            && sum.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(sum.to_ascii_lowercase());
        }
    }
    None
}

/// Checks GitHub Releases / mirror `SHA256SUMS` for a newer `srv-desktop` binary,
/// downloads and verifies SHA-256, and atomically replaces the current executable.
pub async fn check_and_apply_self_update() -> Result<Option<String>> {
    let Some(asset) = desktop_asset_name() else {
        return Ok(None);
    };
    let exe = std::env::current_exe()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let current_sum = tokio::task::spawn_blocking({
        let p = exe.clone();
        move || sha256_file(&p)
    })
    .await??;

    let client = reqwest::Client::builder()
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(60))
        .build()?;

    let mut matched: Option<(String, String)> = None;
    for base in release_bases() {
        for manifest_name in [format!("{asset}.sha256"), "SHA256SUMS".to_string()] {
            let url = format!("{base}/{manifest_name}");
            if let Ok(resp) = client
                .get(&url)
                .timeout(Duration::from_secs(6))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if let Some(expected) = parse_checksum(&text, asset) {
                            matched = Some((base.clone(), expected));
                            break;
                        }
                    }
                }
            }
        }
        if matched.is_some() {
            break;
        }
    }

    let Some((base, expected_sum)) = matched else {
        return Ok(None);
    };
    if current_sum.eq_ignore_ascii_case(&expected_sum) {
        return Ok(None);
    }

    // Download new binary to a temp file next to the current executable.
    let dl_url = format!("{base}/{asset}");
    let resp = client.get(&dl_url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("update download HTTP {}", resp.status().as_u16()));
    }
    let bytes = resp.bytes().await?;

    let dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let tmp_path = dir.join(format!(".srv-desktop-upd-{}", std::process::id()));

    tokio::task::spawn_blocking({
        let tmp = tmp_path.clone();
        let target = exe.clone();
        let expected = expected_sum.clone();
        move || -> Result<()> {
            std::fs::write(&tmp, &bytes)?;
            let got = sha256_file(&tmp)?;
            if !got.eq_ignore_ascii_case(&expected) {
                let _ = std::fs::remove_file(&tmp);
                return Err(anyhow!("update SHA-256 mismatch"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
            }
            #[cfg(windows)]
            {
                let old = target.with_extension("exe.old");
                let _ = std::fs::remove_file(&old);
                let _ = std::fs::rename(&target, &old);
            }
            std::fs::rename(&tmp, &target)?;
            Ok(())
        }
    })
    .await??;

    Ok(Some(asset.to_string()))
}

/// Spawns the newly replaced executable and exits the current process cleanly.
pub fn restart_self() -> Result<()> {
    let exe = std::env::current_exe()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::Command::new(exe).args(args).spawn()?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_sha256sums_manifest() {
        let manifest = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  srv-linux-amd64
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *srv-desktop-linux-amd64
";
        assert_eq!(
            parse_checksum(manifest, "srv-desktop-linux-amd64").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(parse_checksum(manifest, "missing"), None);
    }
}
