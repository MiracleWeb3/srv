//! Pure-Rust Self-Updater (`srv update [--all|--desktop|--cli|--check]`).
//!
//! Races GitHub Releases `latest.json` against the fast VPS mirror, verifies SHA-256 digests,
//! and atomically replaces `srv` and/or `srv-desktop` across Linux, macOS, and Windows.

use crate::config::default_home_dir;
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Request, StatusCode};
use http_body_util::{BodyExt, Empty};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::{connect::HttpConnector, Client};
use hyper_util::rt::TokioExecutor;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_GITHUB_BASE: &str =
    "https://github.com/MiracleWeb3/srv/releases/latest/download";
pub const DEFAULT_MIRROR_BASE: &str = "https://get.95.133.236.222.sslip.io";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestAsset {
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LatestManifest {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub assets: HashMap<String, ManifestAsset>,
}

pub fn cli_asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64" | "amd64") => Some("srv-linux-amd64"),
        ("linux", "aarch64" | "arm64") => Some("srv-linux-arm64"),
        ("macos" | "darwin", "x86_64" | "amd64") => Some("srv-darwin-amd64"),
        ("macos" | "darwin", "aarch64" | "arm64") => Some("srv-darwin-arm64"),
        ("windows", "x86_64" | "amd64") => Some("srv-windows-amd64.exe"),
        _ => None,
    }
}

pub fn desktop_asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64" | "amd64") => Some("srv-desktop-linux-amd64"),
        ("windows", "x86_64" | "amd64") => Some("srv-desktop-windows-amd64.exe"),
        ("macos" | "darwin", "aarch64" | "arm64") => Some("srv-desktop-darwin-arm64"),
        _ => None,
    }
}

pub fn parse_semver(raw: &str) -> [u32; 3] {
    let s = raw.trim().trim_start_matches('v');
    let mut out = [0u32; 3];
    for (i, part) in s.split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        out[i] = digits.parse().unwrap_or(0);
    }
    out
}

pub fn release_bases() -> Vec<String> {
    if let Ok(custom) = std::env::var("SRV_RELEASE_URL") {
        let trimmed = custom.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return vec![trimmed.to_string()];
        }
    }
    vec![
        DEFAULT_GITHUB_BASE.to_string(),
        DEFAULT_MIRROR_BASE.to_string(),
    ]
}

#[allow(deprecated)]
fn https_client() -> Client<hyper_rustls::HttpsConnector<HttpConnector>, Empty<Bytes>> {
    let https = HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    Client::builder(TokioExecutor::new()).build(https)
}

/// Fetches a URL following up to 6 HTTPS redirects (required for GitHub release assets).
pub async fn http_get_bytes(url: &str, timeout: Duration) -> Result<Bytes> {
    let client = https_client();
    let mut current = url.to_string();
    for _ in 0..7 {
        let req = Request::builder()
            .uri(&current)
            .header(header::USER_AGENT, format!("srv/{CURRENT_VERSION}"))
            .body(Empty::new())?;
        let resp = tokio::time::timeout(timeout, client.request(req)).await??;
        let st = resp.status();
        if matches!(
            st,
            StatusCode::MOVED_PERMANENTLY
                | StatusCode::FOUND
                | StatusCode::SEE_OTHER
                | StatusCode::TEMPORARY_REDIRECT
                | StatusCode::PERMANENT_REDIRECT
        ) {
            if let Some(loc) = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()) {
                current = loc.to_string();
                continue;
            }
        }
        if !st.is_success() {
            return Err(anyhow!("HTTP {} for {}", st.as_u16(), current));
        }
        let body = tokio::time::timeout(timeout, resp.into_body().collect()).await??;
        return Ok(body.to_bytes());
    }
    Err(anyhow!("too many redirects fetching {url}"))
}

/// Races release feeds and returns the highest-version valid `(base_url, LatestManifest)`.
pub async fn fetch_best_manifest() -> Result<(String, LatestManifest)> {
    let mut best: Option<(String, LatestManifest)> = None;
    for base in release_bases() {
        let url = format!("{base}/latest.json");
        if let Ok(raw) = http_get_bytes(&url, Duration::from_secs(8)).await {
            if let Ok(m) = serde_json::from_slice::<LatestManifest>(&raw) {
                if !m.assets.is_empty() {
                    let take = match &best {
                        None => true,
                        Some((_, prev)) => parse_semver(&m.version) > parse_semver(&prev.version),
                    };
                    if take {
                        best = Some((base, m));
                    }
                }
            }
        }
    }
    best.ok_or_else(|| anyhow!("unable to reach SRV release feeds"))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let data = fs::read(path)?;
    Ok(hex::encode(Sha256::digest(&data)))
}

fn replace_binary_atomic(dst: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension(format!("new.{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
        fs::rename(&tmp, dst)?;
    }
    #[cfg(windows)]
    {
        let backup = dst.with_extension("old");
        let _ = fs::remove_file(&backup);
        if dst.exists() {
            fs::rename(dst, &backup)?;
        }
        if let Err(e) = fs::rename(&tmp, dst) {
            let _ = fs::rename(&backup, dst);
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        let _ = fs::remove_file(&backup);
    }
    Ok(())
}

pub async fn download_verified_asset(
    base: &str,
    asset: &str,
    expected_sha256: &str,
) -> Result<Bytes> {
    let url = format!("{base}/{asset}");
    let bytes = http_get_bytes(&url, Duration::from_secs(120)).await?;
    let got = hex::encode(Sha256::digest(&bytes));
    if !expected_sha256.is_empty() && !got.eq_ignore_ascii_case(expected_sha256) {
        return Err(anyhow!(
            "SHA-256 mismatch for {asset}: expected {expected_sha256}, got {got}"
        ));
    }
    Ok(bytes)
}

fn default_desktop_bin_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("SRV").join("srv-desktop.exe");
        }
        default_home_dir().join("AppData\\Local\\SRV\\srv-desktop.exe")
    }
    #[cfg(not(windows))]
    {
        default_home_dir().join(".local/bin/srv-desktop")
    }
}

pub async fn run_update_cli(args: &[String]) -> Result<()> {
    let mut check_only = false;
    let mut want_cli = false;
    let mut want_desktop = false;
    for a in args {
        match a.as_str() {
            "--check" | "-check" => check_only = true,
            "--cli" | "-cli" => want_cli = true,
            "--desktop" | "-desktop" => want_desktop = true,
            "--all" | "-all" => {
                want_cli = true;
                want_desktop = true;
            }
            _ => {}
        }
    }
    if !want_cli && !want_desktop {
        want_cli = true;
    }

    let (base, manifest) = fetch_best_manifest().await?;
    let remote_ver = manifest.version.trim_start_matches('v');
    println!("Current: v{CURRENT_VERSION} · Latest: v{remote_ver} ({base})");
    if check_only {
        if parse_semver(remote_ver) > parse_semver(CURRENT_VERSION) {
            println!("Update available: v{remote_ver}");
        } else {
            println!("Up to date.");
        }
        return Ok(());
    }

    if want_cli {
        let asset = cli_asset_name(std::env::consts::OS, std::env::consts::ARCH)
            .ok_or_else(|| anyhow!("unsupported OS/arch for CLI update"))?;
        let meta = manifest
            .assets
            .get(asset)
            .ok_or_else(|| anyhow!("asset {asset} missing in manifest"))?;
        let exe = std::env::current_exe()?;
        let cur_sha = sha256_file(&exe).unwrap_or_default();
        if cur_sha.eq_ignore_ascii_case(&meta.sha256) {
            println!("CLI ({}) already matches v{remote_ver}.", exe.display());
        } else {
            println!("Downloading {asset}...");
            let bytes = download_verified_asset(&base, asset, &meta.sha256).await?;
            replace_binary_atomic(&exe, &bytes)?;
            println!("Updated CLI -> {} (v{remote_ver})", exe.display());
        }
    }

    if want_desktop {
        if let Some(asset) = desktop_asset_name(std::env::consts::OS, std::env::consts::ARCH) {
            if let Some(meta) = manifest.assets.get(asset) {
                let dst = default_desktop_bin_path();
                let cur_sha = sha256_file(&dst).unwrap_or_default();
                if cur_sha.eq_ignore_ascii_case(&meta.sha256) {
                    println!("Desktop ({}) already matches v{remote_ver}.", dst.display());
                } else {
                    println!("Downloading {asset}...");
                    let bytes = download_verified_asset(&base, asset, &meta.sha256).await?;
                    replace_binary_atomic(&dst, &bytes)?;
                    println!("Updated Desktop -> {} (v{remote_ver})", dst.display());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_and_asset_mapping_work() {
        assert!(parse_semver("v0.9.36") > parse_semver("0.9.35"));
        assert_eq!(cli_asset_name("linux", "x86_64"), Some("srv-linux-amd64"));
        assert_eq!(cli_asset_name("windows", "x86_64"), Some("srv-windows-amd64.exe"));
        assert_eq!(cli_asset_name("macos", "aarch64"), Some("srv-darwin-arm64"));
        assert_eq!(
            desktop_asset_name("windows", "x86_64"),
            Some("srv-desktop-windows-amd64.exe")
        );
    }
}
