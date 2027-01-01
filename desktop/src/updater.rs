use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use crate::transfer::io::{sha256_file, PositionalFile};

pub const DEFAULT_GITHUB_BASE: &str =
    "https://github.com/MiracleWeb3/srv/releases/latest/download";
pub const DEFAULT_MIRROR_BASE: &str = "https://get.95.133.236.222.sslip.io";
pub const RELEASE_PAGE_URL: &str = "https://github.com/MiracleWeb3/srv/releases/latest";

const MULTI_STREAM_MIN_BYTES: u64 = 1024 * 1024;
const RANGE_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
const MAX_RANGE_WORKERS: usize = 6;
const CHUNK_RETRIES: usize = 3;
/// Max time to wait for slower manifest mirrors once a newer/authoritative manifest arrives.
const PROBE_RACE_GRACE: Duration = Duration::from_millis(1500);
/// Extended wait when the first responder looks stale (<= running version or untagged),
/// so a fast stale mirror never cuts off GitHub before GitHub returns the newest release.
const PROBE_STALE_GRACE: Duration = Duration::from_millis(5500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSourcePref {
    Auto,
    MirrorFirst,
    GitHubFirst,
}

impl UpdateSourcePref {
    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mirror" | "mirror-first" => Self::MirrorFirst,
            "github" | "github-first" | "github-only" => Self::GitHubFirst,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Downloading {
        asset: String,
        version: Option<String>,
        bytes_done: u64,
        bytes_total: u64,
        speed_bps: f64,
        source: String,
    },
    Verifying {
        asset: String,
        version: Option<String>,
    },
    UpToDate {
        latest: Option<String>,
    },
    Applied {
        asset: String,
        version: Option<String>,
        cli_updated: bool,
        target_exe: PathBuf,
    },
    ManualAction {
        version: Option<String>,
        message: String,
        release_url: String,
    },
    Error(String),
}

impl UpdateStatus {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Verifying { .. }
        )
    }
}

pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn target_label() -> String {
    format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub fn current_exe_display() -> String {
    match std::env::current_exe() {
        Ok(p) => std::fs::canonicalize(&p).unwrap_or(p).display().to_string(),
        Err(_) => "srv-desktop".to_string(),
    }
}

/// Detects Cargo development build outputs (`target/debug/...`, `target/release/...`,
/// or `target/<triple>/{debug,release}/...`) so self-update never overwrites a local
/// developer build in place.
pub fn is_dev_build_path(exe: &Path) -> bool {
    let parts: Vec<&str> = exe
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    let is_profile =
        |s: &str| s.eq_ignore_ascii_case("debug") || s.eq_ignore_ascii_case("release");
    for (i, &seg) in parts.iter().enumerate() {
        if !seg.eq_ignore_ascii_case("target") {
            continue;
        }
        if parts.get(i + 1).is_some_and(|s| is_profile(s))
            || parts.get(i + 2).is_some_and(|s| is_profile(s))
        {
            return true;
        }
    }
    false
}

fn allow_dev_update_env() -> bool {
    std::env::var("SRV_ALLOW_DEV_UPDATE")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// True when the executable is a local debug/Cargo development build (unless `SRV_ALLOW_DEV_UPDATE=1`).
pub fn is_dev_build_exe(exe: &Path) -> bool {
    if allow_dev_update_env() {
        return false;
    }
    cfg!(debug_assertions) || is_dev_build_path(exe)
}

pub fn is_running_dev_build() -> bool {
    if allow_dev_update_env() {
        return false;
    }
    if cfg!(debug_assertions) {
        return true;
    }
    std::env::current_exe()
        .ok()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .is_some_and(|p| is_dev_build_path(&p))
}

pub fn manual_update_command() -> &'static str {
    "https://github.com/MiracleWeb3/srv/releases/latest"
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

pub fn cli_asset_name() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(("srv-linux-amd64", "srv")),
        ("linux", "aarch64") => Some(("srv-linux-arm64", "srv")),
        ("macos", "x86_64") => Some(("srv-darwin-amd64", "srv")),
        ("macos", "aarch64") => Some(("srv-darwin-arm64", "srv")),
        ("windows", "x86_64") => Some(("srv-windows-amd64.exe", "srv.exe")),
        _ => None,
    }
}

pub fn release_bases(pref: UpdateSourcePref, custom_url: &str) -> Vec<(String, String)> {
    if let Ok(env_custom) = std::env::var("SRV_RELEASE_URL") {
        let t = env_custom.trim().trim_end_matches('/');
        if !t.is_empty() {
            return vec![("Custom".into(), t.to_string())];
        }
    }
    let mut out = Vec::new();
    let trimmed_custom = custom_url.trim().trim_end_matches('/');
    if !trimmed_custom.is_empty() {
        out.push(("Custom".into(), trimmed_custom.to_string()));
    }
    match pref {
        UpdateSourcePref::MirrorFirst | UpdateSourcePref::Auto => {
            out.push(("Mirror".into(), DEFAULT_MIRROR_BASE.to_string()));
            out.push(("GitHub".into(), DEFAULT_GITHUB_BASE.to_string()));
        }
        UpdateSourcePref::GitHubFirst => {
            out.push(("GitHub".into(), DEFAULT_GITHUB_BASE.to_string()));
            out.push(("Mirror".into(), DEFAULT_MIRROR_BASE.to_string()));
        }
    }
    out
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

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = clean.split('.');
    let maj = parts.next()?.parse::<u64>().ok()?;
    let min = parts.next()?.parse::<u64>().ok()?;
    let pat = parts.next()?.parse::<u64>().ok()?;
    Some((maj, min, pat))
}

pub fn is_downgrade(remote_tag: Option<&str>, local_version: &str) -> bool {
    let Some(tag) = remote_tag else {
        return false;
    };
    match (parse_semver(tag), parse_semver(local_version)) {
        (Some(remote), Some(local)) => remote < local,
        _ => false,
    }
}

pub fn extract_release_tag_from_url(url: &str) -> Option<String> {
    let marker = "/releases/download/";
    let idx = url.find(marker)?;
    let rest = &url[idx + marker.len()..];
    let tag = rest.split('/').next()?.trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

#[derive(Debug, Clone, Deserialize)]
struct LatestManifest {
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    assets: HashMap<String, LatestAssetEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct LatestAssetEntry {
    sha256: String,
    #[serde(default)]
    #[allow(dead_code)]
    size: u64,
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_release_tag(raw: Option<&str>) -> Option<String> {
    let clean = raw?.trim();
    if clean.is_empty() {
        return None;
    }
    if clean.starts_with('v') {
        Some(clean.to_string())
    } else if parse_semver(clean).is_some() {
        Some(format!("v{clean}"))
    } else {
        Some(clean.to_string())
    }
}

fn parse_latest_manifest_json(
    text: &str,
    asset: &str,
    cli_asset: Option<&str>,
) -> Option<(String, Option<String>, Option<String>)> {
    let parsed: LatestManifest = serde_json::from_str(text).ok()?;
    let entry = parsed.assets.get(asset)?;
    let sum = entry.sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&sum) {
        return None;
    }
    let tag = normalize_release_tag(parsed.tag.as_deref())
        .or_else(|| normalize_release_tag(parsed.version.as_deref()));
    let cli_sum = cli_asset
        .and_then(|name| parsed.assets.get(name))
        .map(|e| e.sha256.trim().to_ascii_lowercase())
        .filter(|s| is_valid_sha256_hex(s));
    Some((sum, tag, cli_sum))
}

#[derive(Debug, Clone)]
struct ManifestHit {
    label: String,
    base: String,
    expected_sum: String,
    release_tag: Option<String>,
    all_sums_text: Option<String>,
    cli_expected_sum: Option<String>,
}

async fn probe_single_base(label: String, base: String, asset: String) -> Option<ManifestHit> {
    let observed_tag: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let tag_sink = observed_tag.clone();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 6 {
            return attempt.stop();
        }
        if let Some(tag) = extract_release_tag_from_url(attempt.url().as_str()) {
            if let Ok(mut g) = tag_sink.lock() {
                if g.is_none() {
                    *g = Some(tag);
                }
            }
        }
        attempt.follow()
    });

    let client = reqwest::Client::builder()
        .http1_only()
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .redirect(policy)
        .build()
        .ok()?;

    let cli_name = cli_asset_name().map(|(a, _)| a);

    // Fast path: 1 tiny `latest.json` GET carrying version + all asset SHA-256s.
    let latest_url = format!("{base}/latest.json");
    if let Ok(resp) = client.get(&latest_url).send().await {
        if let Some(tag) = extract_release_tag_from_url(resp.url().as_str()) {
            if let Ok(mut g) = observed_tag.lock() {
                if g.is_none() {
                    *g = Some(tag);
                }
            }
        }
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                if let Some((sum, json_tag, cli_sum)) =
                    parse_latest_manifest_json(&text, &asset, cli_name)
                {
                    let release_tag = json_tag
                        .or_else(|| observed_tag.lock().ok().and_then(|g| g.clone()));
                    return Some(ManifestHit {
                        label,
                        base,
                        expected_sum: sum,
                        release_tag,
                        all_sums_text: None,
                        cli_expected_sum: cli_sum,
                    });
                }
            }
        }
    }

    // Legacy fallback: `{asset}.sha256` then `SHA256SUMS`.
    let mut expected_sum: Option<String> = None;
    let mut all_sums_text: Option<String> = None;

    for manifest_name in [format!("{asset}.sha256"), "SHA256SUMS".to_string()] {
        let url = format!("{base}/{manifest_name}");
        if let Ok(resp) = client.get(&url).send().await {
            if let Some(tag) = extract_release_tag_from_url(resp.url().as_str()) {
                if let Ok(mut g) = observed_tag.lock() {
                    if g.is_none() {
                        *g = Some(tag);
                    }
                }
            }
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    if manifest_name == "SHA256SUMS" {
                        all_sums_text = Some(text.clone());
                    }
                    if let Some(sum) = parse_checksum(&text, &asset) {
                        expected_sum = Some(sum);
                        break;
                    }
                }
            }
        }
    }

    let expected_sum = expected_sum?;
    let release_tag = observed_tag.lock().ok().and_then(|g| g.clone());
    let cli_expected_sum = cli_name
        .and_then(|name| all_sums_text.as_deref().and_then(|t| parse_checksum(t, name)));
    Some(ManifestHit {
        label,
        base,
        expected_sum,
        release_tag,
        all_sums_text,
        cli_expected_sum,
    })
}

fn select_manifest_plan(
    hits: Vec<ManifestHit>,
    pref: UpdateSourcePref,
) -> Option<(
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<ManifestHit>,
)> {
    if hits.is_empty() {
        return None;
    }

    // When multiple sources report semver tags, never let a stale mirror hide a newer release.
    // Untagged legacy hits (e.g. `{asset}.sha256` / `SHA256SUMS`) are only kept if their SHA-256
    // matches a verified newest-semver hit — never allowing a stale untagged mirror to hijack a
    // newer release tag or overwrite a newer binary.
    let newest_semver = hits
        .iter()
        .filter_map(|h| h.release_tag.as_deref().and_then(parse_semver))
        .max();
    let fresh_hits: Vec<ManifestHit> = if let Some(max_ver) = newest_semver {
        let newest_sums: Vec<&str> = hits
            .iter()
            .filter(|h| h.release_tag.as_deref().and_then(parse_semver) == Some(max_ver))
            .map(|h| h.expected_sum.as_str())
            .collect();
        let filtered: Vec<ManifestHit> = hits
            .iter()
            .filter(|h| match h.release_tag.as_deref().and_then(parse_semver) {
                Some(v) => v == max_ver,
                None => newest_sums
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&h.expected_sum)),
            })
            .cloned()
            .collect();
        if filtered.is_empty() { hits } else { filtered }
    } else {
        hits
    };

    // Authoritative checksum/tag comes from Custom > GitHub (unless MirrorFirst explicitly chosen).
    let auth = match pref {
        UpdateSourcePref::MirrorFirst => fresh_hits
            .iter()
            .find(|h| h.label == "Custom")
            .or_else(|| fresh_hits.iter().find(|h| h.label == "Mirror"))
            .or_else(|| fresh_hits.first()),
        UpdateSourcePref::Auto | UpdateSourcePref::GitHubFirst => fresh_hits
            .iter()
            .find(|h| h.label == "Custom")
            .or_else(|| fresh_hits.iter().find(|h| h.label == "GitHub"))
            .or_else(|| fresh_hits.first()),
    }?;

    let expected_sum = auth.expected_sum.clone();
    let version_tag = auth
        .release_tag
        .clone()
        .or_else(|| fresh_hits.iter().find_map(|h| h.release_tag.clone()));
    let sums_text = fresh_hits
        .iter()
        .filter(|h| h.expected_sum.eq_ignore_ascii_case(&expected_sum))
        .find_map(|h| h.all_sums_text.clone());
    let cli_sum = fresh_hits
        .iter()
        .filter(|h| h.expected_sum.eq_ignore_ascii_case(&expected_sum))
        .find_map(|h| h.cli_expected_sum.clone());

    // Download only from sources carrying the exact matching SHA-256.
    let mut matching: Vec<ManifestHit> = fresh_hits
        .into_iter()
        .filter(|h| h.expected_sum.eq_ignore_ascii_case(&expected_sum))
        .collect();

    matching.sort_by_key(|h| match pref {
        UpdateSourcePref::GitHubFirst => match h.label.as_str() {
            "Custom" => 0,
            "GitHub" => 1,
            _ => 2,
        },
        UpdateSourcePref::Auto | UpdateSourcePref::MirrorFirst => match h.label.as_str() {
            "Custom" => 0,
            "Mirror" => 1,
            _ => 2,
        },
    });

    Some((expected_sum, version_tag, sums_text, cli_sum, matching))
}

fn check_install_writable(target_exe: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    if target_exe.to_string_lossy().contains("/AppTranslocation/") {
        return Err(anyhow!(
            "SRV.app is running from read-only macOS App Translocation. Move SRV.app to /Applications or update via install.sh."
        ));
    }

    let dir = target_exe
        .parent()
        .ok_or_else(|| anyhow!("Cannot determine application folder"))?;
    let probe = dir.join(format!(".srv-upd-probe-{}", std::process::id()));
    match OpenOptions::new().create_new(true).write(true).open(&probe) {
        Ok(mut f) => {
            let _ = f.write_all(b"ok");
            drop(f);
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(anyhow!(
            "Install folder '{}' is not writable ({e}). Update with the system package or installer.",
            dir.display()
        )),
    }
}

#[cfg(any(target_os = "linux", test))]
fn should_handoff_user_version(running_ver: &str, user_ver: &str) -> bool {
    match (parse_semver(user_ver), parse_semver(running_ver)) {
        (Some(u), Some(r)) => u > r,
        _ => false,
    }
}

#[cfg(any(target_os = "linux", test))]
fn render_linux_desktop_entry(exec_path: &Path) -> String {
    let exec_str = exec_path.display();
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=SRV\n\
GenericName=Remote AI Agent Workspace\n\
Comment=Native GPU Workspace for Remote AI Agents, Code Editing & SSH Servers\n\
Exec={exec_str} %u\n\
Icon=srv-desktop\n\
Terminal=false\n\
Categories=Development;System;TerminalEmulator;\n\
MimeType=x-scheme-handler/srv;\n\
StartupWMClass=srv-desktop\n\
StartupNotify=true\n\
Keywords=ssh;terminal;ai;agent;remote;ide;srv;\n"
    )
}

#[cfg(target_os = "linux")]
fn linux_user_bin_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local").join("bin").join("srv-desktop"))
}

#[cfg(target_os = "linux")]
fn linux_user_version_file(user_bin: &Path) -> PathBuf {
    user_bin
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(".srv-desktop-version")
}

#[cfg(target_os = "linux")]
fn is_same_executable(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let ac = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let bc = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    if ac == bc {
        return true;
    }
    match (std::fs::metadata(&ac), std::fs::metadata(&bc)) {
        (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
        _ => false,
    }
}

/// On Linux `.deb` installs (`/usr/bin/srv-desktop`), seamlessly hands off execution to a newer
/// user-local self-updated binary in `~/.local/bin/srv-desktop` before GUI initialization.
pub fn maybe_handoff_to_user_update() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;

        if std::env::var_os("SRV_NO_USER_HANDOFF").is_some() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        if is_dev_build_exe(&exe) || check_install_writable(&exe).is_ok() {
            return;
        }
        let Some(user_bin) = linux_user_bin_path() else {
            return;
        };
        if is_same_executable(&user_bin, &exe) {
            return;
        }
        let Ok(meta) = std::fs::metadata(&user_bin) else {
            return;
        };
        if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
            return;
        }
        let ver_path = linux_user_version_file(&user_bin);
        let Ok(user_ver) = std::fs::read_to_string(&ver_path) else {
            return;
        };
        if !should_handoff_user_version(app_version(), user_ver.trim()) {
            return;
        }
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let _ = std::process::Command::new(&user_bin)
            .args(&args)
            .env("SRV_NO_USER_HANDOFF", "1")
            .exec();
    }
}

/// Checks whether an external installer (e.g. `install.sh`) placed a strictly newer
/// `srv-desktop` binary in `~/.local/bin/srv-desktop` while this older process is running.
pub fn detect_newer_installed_version() -> Option<(String, PathBuf)> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let user_bin = linux_user_bin_path()?;
        // Never prompt the user to restart into the exact executable already running
        // (prevents an infinite restart loop if `.srv-desktop-version` is ever stale).
        if let Ok(cur_exe) = std::env::current_exe() {
            let cur_exe = normalize_restart_exe(&cur_exe);
            if is_same_executable(&cur_exe, &user_bin) {
                return None;
            }
        }
        let meta = std::fs::metadata(&user_bin).ok()?;
        if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
            return None;
        }
        let ver_path = linux_user_version_file(&user_bin);
        let user_ver = std::fs::read_to_string(&ver_path).ok()?;
        let trimmed = user_ver.trim();
        if should_handoff_user_version(app_version(), trimmed) {
            return Some((trimmed.trim_start_matches('v').to_string(), user_bin));
        }
    }
    None
}

/// Resolves where the updated binary should be written. On Linux, when running from a root-owned
/// system directory like `/usr/bin` (e.g. `.deb` install), redirects cleanly into `~/.local/bin`
/// so 1-click self-updates work without `sudo` or password prompts.
fn resolve_writable_install_target(exe: &Path) -> Result<PathBuf> {
    match check_install_writable(exe) {
        Ok(()) => Ok(exe.to_path_buf()),
        Err(orig_err) => {
            #[cfg(target_os = "linux")]
            if let Some(user_bin) = linux_user_bin_path() {
                if let Some(dir) = user_bin.parent() {
                    if std::fs::create_dir_all(dir).is_ok() && check_install_writable(&user_bin).is_ok() {
                        return Ok(user_bin);
                    }
                }
            }
            Err(orig_err)
        }
    }
}

#[cfg(target_os = "linux")]
fn finalize_linux_user_overlay(target_exe: &Path, version: Option<&str>) {
    let Some(user_bin) = linux_user_bin_path() else {
        return;
    };
    if !is_same_executable(target_exe, &user_bin) {
        return;
    }
    let ver_file = linux_user_version_file(&user_bin);
    if let Some(ver) = version
        .map(|v| v.trim().trim_start_matches('v'))
        .filter(|v| parse_semver(v).is_some())
    {
        let _ = std::fs::write(&ver_file, format!("{ver}\n"));
    } else {
        // Never leave a stale version marker from an older release on disk.
        let _ = std::fs::remove_file(&ver_file);
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let app_dir = home.join(".local").join("share").join("applications");
    if std::fs::create_dir_all(&app_dir).is_ok() {
        let desktop_entry = render_linux_desktop_entry(target_exe);
        let _ = std::fs::write(app_dir.join("srv-desktop.desktop"), &desktop_entry);
        let desktop_shortcut = home.join("Desktop").join("srv-desktop.desktop");
        if desktop_shortcut.exists() {
            let _ = std::fs::write(&desktop_shortcut, &desktop_entry);
        }
        let _ = std::process::Command::new("update-desktop-database")
            .arg("-q")
            .arg(&app_dir)
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", "srv-desktop.desktop", "x-scheme-handler/srv"])
            .status();
    }
}

pub fn cleanup_stale_update_artifacts() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    // Keep `~/.local/bin/.srv-desktop-version` strictly synchronized with the actual
    // running `~/.local/bin/srv-desktop` binary so a stale marker can never trigger a
    // phantom restart loop or false handoff.
    #[cfg(target_os = "linux")]
    if let Some(user_bin) = linux_user_bin_path() {
        if is_same_executable(&exe, &user_bin) {
            let ver_file = linux_user_version_file(&user_bin);
            let cur = app_version();
            let matches = std::fs::read_to_string(&ver_file)
                .ok()
                .is_some_and(|s| s.trim().trim_start_matches('v') == cur);
            if !matches {
                let _ = std::fs::write(&ver_file, format!("{cur}\n"));
            }
        }
    }
    let Some(dir) = exe.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_stale_tmp = name.starts_with(".srv-desktop-upd-") || name.starts_with(".srv-cli-upd-");
        let is_stale_old = name.starts_with("srv-desktop") && name.contains(".exe.old")
            || name.starts_with("srv.exe.old");
        if is_stale_tmp || is_stale_old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn build_download_client(max_pool: usize) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .http1_only()
        .tcp_nodelay(true)
        .pool_max_idle_per_host(max_pool)
        .connect_timeout(Duration::from_secs(6))
        .read_timeout(Duration::from_secs(15))
        .build()?)
}

fn parse_total_from_content_range(hdr: &str) -> Option<u64> {
    let (_, total_str) = hdr.trim().rsplit_once('/')?;
    if total_str == "*" {
        return None;
    }
    total_str.trim().parse::<u64>().ok()
}

#[derive(Clone, Copy)]
struct RangeChunk {
    offset: u64,
    len: u64,
}

async fn download_from_url_to_file(
    url: &str,
    tmp_path: &Path,
    source_label: &str,
    asset: &str,
    version: &Option<String>,
    tx: &mpsc::UnboundedSender<UpdateStatus>,
    cancel: &Arc<AtomicBool>,
) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Update cancelled"));
    }

    let probe_client = build_download_client(MAX_RANGE_WORKERS)?;
    let probe = probe_client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await?;

    let status = probe.status();
    let started = Instant::now();

    if status == reqwest::StatusCode::PARTIAL_CONTENT {
        let total = probe
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_total_from_content_range)
            .ok_or_else(|| anyhow!("missing Content-Range total size"))?;
        drop(probe);

        if total >= MULTI_STREAM_MIN_BYTES {
            let tmp_buf = tmp_path.to_path_buf();
            let pf = tokio::task::spawn_blocking(move || PositionalFile::open_for_write(&tmp_buf, total))
                .await??;

            let chunk_size = RANGE_CHUNK_BYTES.max((total / 12).max(512 * 1024));
            let mut queue = VecDeque::new();
            let mut offset = 0u64;
            while offset < total {
                let len = chunk_size.min(total - offset);
                queue.push_back(RangeChunk { offset, len });
                offset += len;
            }
            let workers = MAX_RANGE_WORKERS.min(queue.len().max(1));
            let shared_q = Arc::new(Mutex::new(queue));
            let bytes_done = Arc::new(AtomicU64::new(0));
            let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

            // Progress ticker task while workers download concurrently.
            let stop_tick = Arc::new(AtomicBool::new(false));
            let tick_done = bytes_done.clone();
            let tick_stop = stop_tick.clone();
            let tick_cancel = cancel.clone();
            let tick_tx = tx.clone();
            let asset_s = asset.to_string();
            let ver_s = version.clone();
            let src_s = source_label.to_string();
            let ticker = tokio::spawn(async move {
                loop {
                    let done = tick_done.load(Ordering::Relaxed);
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let _ = tick_tx.send(UpdateStatus::Downloading {
                        asset: asset_s.clone(),
                        version: ver_s.clone(),
                        bytes_done: done,
                        bytes_total: total,
                        speed_bps: (done as f64) / elapsed,
                        source: src_s.clone(),
                    });
                    if tick_stop.load(Ordering::Relaxed) || tick_cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
            });

            let url_arc = Arc::new(url.to_string());
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                let client = build_download_client(1)?;
                let q = shared_q.clone();
                let pf_c = pf.clone();
                let done_c = bytes_done.clone();
                let cancel_c = cancel.clone();
                let err_c = first_err.clone();
                let u = url_arc.clone();

                handles.push(tokio::spawn(async move {
                    loop {
                        if cancel_c.load(Ordering::Relaxed) || err_c.lock().unwrap().is_some() {
                            return;
                        }
                        let chunk = { q.lock().unwrap().pop_front() };
                        let Some(chunk) = chunk else {
                            return;
                        };
                        let end_inclusive = chunk.offset + chunk.len - 1;
                        let range_hdr = format!("bytes={}-{end_inclusive}", chunk.offset);

                        let mut last_err: Option<String> = None;
                        for attempt in 0..CHUNK_RETRIES {
                            if cancel_c.load(Ordering::Relaxed) {
                                return;
                            }
                            let resp = match client
                                .get(u.as_str())
                                .header(reqwest::header::RANGE, &range_hdr)
                                .send()
                                .await
                            {
                                Ok(r) if r.status().is_success() => r,
                                Ok(r) => {
                                    last_err = Some(format!("HTTP {}", r.status().as_u16()));
                                    tokio::time::sleep(Duration::from_millis(200 * (attempt as u64 + 1))).await;
                                    continue;
                                }
                                Err(e) => {
                                    last_err = Some(e.to_string());
                                    tokio::time::sleep(Duration::from_millis(200 * (attempt as u64 + 1))).await;
                                    continue;
                                }
                            };

                            let mut stream = resp.bytes_stream();
                            let mut cur_off = chunk.offset;
                            let mut chunk_written = 0u64;
                            let mut failed = false;

                            loop {
                                if cancel_c.load(Ordering::Relaxed) {
                                    return;
                                }
                                let item = match tokio::time::timeout(
                                    Duration::from_secs(15),
                                    stream.next(),
                                )
                                .await
                                {
                                    Ok(Some(v)) => v,
                                    Ok(None) => break,
                                    Err(_) => {
                                        last_err = Some("stream read timeout".to_string());
                                        failed = true;
                                        break;
                                    }
                                };
                                match item {
                                    Ok(bytes) => {
                                        if bytes.is_empty() {
                                            continue;
                                        }
                                        let len = bytes.len() as u64;
                                        let pf_w = pf_c.clone();
                                        let data = bytes.to_vec();
                                        match tokio::task::spawn_blocking(move || pf_w.write_at(cur_off, &data))
                                            .await
                                        {
                                            Ok(Ok(())) => {
                                                cur_off += len;
                                                chunk_written += len;
                                                done_c.fetch_add(len, Ordering::Relaxed);
                                            }
                                            Ok(Err(e)) => {
                                                last_err = Some(e.to_string());
                                                failed = true;
                                                break;
                                            }
                                            Err(e) => {
                                                last_err = Some(e.to_string());
                                                failed = true;
                                                break;
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        last_err = Some(e.to_string());
                                        failed = true;
                                        break;
                                    }
                                }
                            }

                            if !failed && chunk_written == chunk.len {
                                last_err = None;
                                break;
                            }
                            if chunk_written > 0 {
                                done_c.fetch_sub(chunk_written, Ordering::Relaxed);
                            }
                            if !failed {
                                last_err = Some("truncated chunk".to_string());
                            }
                            tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
                        }

                        if let Some(msg) = last_err {
                            let mut g = err_c.lock().unwrap();
                            if g.is_none() {
                                *g = Some(msg);
                            }
                            return;
                        }
                    }
                }));
            }

            for h in handles {
                let _ = h.await;
            }
            stop_tick.store(true, Ordering::Relaxed);
            let _ = ticker.await;

            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("Update cancelled"));
            }
            if let Some(e) = first_err.lock().unwrap().take() {
                return Err(anyhow!("{source_label}: {e}"));
            }
            return Ok(());
        }
    }

    // Fallback: single HTTP/1.1 streaming download directly to tmp file (no total timeout ceiling).
    let resp = probe_client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("{} HTTP {}", source_label, resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(tmp_path)?;
    let mut stream = resp.bytes_stream();
    let mut done = 0u64;
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("Update cancelled"));
        }
        let next_item = tokio::time::timeout(Duration::from_secs(15), stream.next())
            .await
            .map_err(|_| anyhow!("{source_label}: stream stalled (15s timeout)"))?;
        let Some(chunk_res) = next_item else {
            break;
        };
        let chunk = chunk_res?;
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let _ = tx.send(UpdateStatus::Downloading {
                asset: asset.to_string(),
                version: version.clone(),
                bytes_done: done,
                bytes_total: total.max(done),
                speed_bps: (done as f64) / elapsed,
                source: source_label.to_string(),
            });
        }
    }
    file.flush()?;
    Ok(())
}

fn atomic_replace_binary(tmp_path: &Path, target: &Path, version: Option<&str>) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp_path, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(tmp_path, target)?;
        #[cfg(target_os = "macos")]
        {
            fixup_macos_app_bundle(target, version);
        }
        let _ = version;
        Ok(())
    }

    #[cfg(windows)]
    {
        let _ = version;
        let mut backup = target.with_extension("exe.old");
        let _ = std::fs::remove_file(&backup);
        if backup.exists() {
            backup = target.with_extension(format!("exe.old.{}", std::process::id()));
        }

        // Retry briefly around Windows Defender / SmartScreen transient file locks.
        let mut moved_old = false;
        if target.exists() {
            for attempt in 0..12 {
                match std::fs::rename(target, &backup) {
                    Ok(()) => {
                        moved_old = true;
                        break;
                    }
                    Err(_) if attempt < 11 => std::thread::sleep(Duration::from_millis(250)),
                    Err(e) => return Err(anyhow!("cannot move running binary aside: {e}")),
                }
            }
        }

        for attempt in 0..12 {
            match std::fs::rename(tmp_path, target) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&backup);
                    return Ok(());
                }
                Err(_) if attempt < 11 => std::thread::sleep(Duration::from_millis(250)),
                Err(e) => {
                    if moved_old {
                        let _ = std::fs::rename(&backup, target);
                    }
                    return Err(anyhow!("cannot place updated binary: {e}"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn fixup_macos_app_bundle(target_exe: &Path, version: Option<&str>) {
    // Detect `<App>.app/Contents/MacOS/srv-desktop`.
    let Some(macos_dir) = target_exe.parent() else {
        return;
    };
    if macos_dir.file_name().and_then(|s| s.to_str()) != Some("MacOS") {
        return;
    }
    let Some(contents_dir) = macos_dir.parent() else {
        return;
    };
    if contents_dir.file_name().and_then(|s| s.to_str()) != Some("Contents") {
        return;
    }
    let Some(app_dir) = contents_dir.parent() else {
        return;
    };
    if app_dir.extension().and_then(|s| s.to_str()) != Some("app") {
        return;
    }

    if let Some(ver) = version.map(|v| v.trim_start_matches('v')) {
        if parse_semver(ver).is_some() {
            let plist_path = contents_dir.join("Info.plist");
            if let Ok(raw) = std::fs::read_to_string(&plist_path) {
                let mut updated = patch_plist_key(&raw, "CFBundleShortVersionString", ver);
                updated = patch_plist_key(&updated, "CFBundleVersion", ver);
                if updated != raw {
                    let _ = std::fs::write(&plist_path, updated);
                }
            }
        }
    }

    let _ = std::process::Command::new("xattr")
        .args(["-d", "-r", "com.apple.quarantine"])
        .arg(app_dir)
        .status();

    let ok = std::process::Command::new("codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(app_dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let _ = std::process::Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(target_exe)
            .status();
    }
}

#[cfg(any(target_os = "macos", test))]
fn patch_plist_key(plist: &str, key: &str, new_val: &str) -> String {
    let needle = format!("<key>{key}</key>");
    let Some(kpos) = plist.find(&needle) else {
        return plist.to_string();
    };
    let rest = &plist[kpos + needle.len()..];
    let Some(s_start) = rest.find("<string>") else {
        return plist.to_string();
    };
    let val_start = kpos + needle.len() + s_start + "<string>".len();
    let Some(s_end) = plist[val_start..].find("</string>") else {
        return plist.to_string();
    };
    let val_end = val_start + s_end;
    format!("{}{new_val}{}", &plist[..val_start], &plist[val_end..])
}

async fn try_update_sibling_cli(
    desktop_dir: &Path,
    candidates: &[ManifestHit],
    sums_text: Option<&str>,
    precomputed_cli_sum: Option<&str>,
    install_if_missing: bool,
    cancel: &Arc<AtomicBool>,
) -> bool {
    let Some((cli_asset, cli_bin_name)) = cli_asset_name() else {
        return false;
    };
    let cli_target = desktop_dir.join(cli_bin_name);
    if !install_if_missing && !cli_target.exists() {
        return false;
    }

    let mut expected = precomputed_cli_sum
        .map(str::to_string)
        .or_else(|| sums_text.and_then(|txt| parse_checksum(txt, cli_asset)));
    if expected.is_none() {
        if let Ok(client) = build_download_client(1) {
            for hit in candidates {
                let url = format!("{}/SHA256SUMS", hit.base);
                if let Ok(resp) = client.get(&url).timeout(Duration::from_secs(6)).send().await {
                    if resp.status().is_success() {
                        if let Ok(txt) = resp.text().await {
                            if let Some(sum) = parse_checksum(&txt, cli_asset) {
                                expected = Some(sum);
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    let Some(expected_sum) = expected else {
        return false;
    };
    if let Ok(Ok(sum)) = tokio::task::spawn_blocking({
        let p = cli_target.clone();
        move || sha256_file(&p)
    })
    .await
    {
        if sum.eq_ignore_ascii_case(&expected_sum) {
            return false;
        }
    }

    let tmp_cli = desktop_dir.join(format!(".srv-cli-upd-{}", std::process::id()));
    let (noop_tx, _noop_rx) = mpsc::unbounded_channel();
    for hit in candidates {
        let dl_url = format!("{}/{cli_asset}", hit.base);
        if download_from_url_to_file(
            &dl_url,
            &tmp_cli,
            &hit.label,
            cli_asset,
            &hit.release_tag,
            &noop_tx,
            cancel,
        )
        .await
        .is_ok()
        {
            let ok = tokio::task::spawn_blocking({
                let tmp = tmp_cli.clone();
                let target = cli_target.clone();
                let exp = expected_sum.clone();
                move || -> Result<()> {
                    let got = sha256_file(&tmp)?;
                    if !got.eq_ignore_ascii_case(&exp) {
                        return Err(anyhow!("cli sha mismatch"));
                    }
                    atomic_replace_binary(&tmp, &target, None)
                }
            })
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false);
            if ok {
                return true;
            }
        }
        let _ = std::fs::remove_file(&tmp_cli);
    }
    false
}

/// Checks GitHub Releases & mirror concurrently, streams download over 4-6 parallel HTTP Range
/// streams with live progress updates, verifies SHA-256, and atomically replaces the executable.
pub async fn check_and_apply_self_update_stream(
    source_pref: UpdateSourcePref,
    custom_url: String,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<UpdateStatus>,
) -> UpdateStatus {
    let Some(asset) = desktop_asset_name() else {
        return UpdateStatus::Error("Unsupported platform for self-update".into());
    };

    let exe = match std::env::current_exe() {
        Ok(p) => std::fs::canonicalize(&p).unwrap_or(p),
        Err(e) => return UpdateStatus::Error(format!("cannot locate executable: {e}")),
    };
    if is_dev_build_exe(&exe) {
        return UpdateStatus::ManualAction {
            version: None,
            message: "Self-update is disabled for local development builds".into(),
            release_url: RELEASE_PAGE_URL.to_string(),
        };
    }
    let current_sum = match tokio::task::spawn_blocking({
        let p = exe.clone();
        move || sha256_file(&p)
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return UpdateStatus::Error(format!("cannot hash executable: {e}")),
        Err(e) => return UpdateStatus::Error(format!("hashing task failed: {e}")),
    };

    let bases = release_bases(source_pref, &custom_url);
    let total_probes = bases.len();
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel::<Option<ManifestHit>>();
    let mut probe_handles = Vec::with_capacity(total_probes);
    for (label, base) in bases {
        let ptx = probe_tx.clone();
        let asset_s = asset.to_string();
        probe_handles.push(tokio::spawn(async move {
            let hit = probe_single_base(label, base, asset_s).await;
            let _ = ptx.send(hit);
        }));
    }
    drop(probe_tx);

    // Collect hits with an adaptive grace window after the first valid hit:
    // - If a source reports a strictly newer version, wait up to 1.5s for a faster mirror.
    // - If the first hit looks stale (<= running version or untagged), wait up to 5.5s so an
    //   authoritative GitHub/Custom manifest can beat a fast stale mirror.
    let mut hits = Vec::new();
    let mut finished = 0usize;
    let mut grace_deadline: Option<tokio::time::Instant> = None;
    let local_semver = parse_semver(app_version());
    while finished < total_probes {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let next = if let Some(deadline) = grace_deadline {
            match tokio::time::timeout_at(deadline, probe_rx.recv()).await {
                Ok(v) => v,
                Err(_) => break,
            }
        } else {
            probe_rx.recv().await
        };
        let Some(opt_hit) = next else {
            break;
        };
        finished += 1;
        if let Some(hit) = opt_hit {
            let hit_is_newer = hit
                .release_tag
                .as_deref()
                .and_then(parse_semver)
                .zip(local_semver)
                .is_some_and(|(remote, local)| remote > local);
            hits.push(hit);
            if finished < total_probes {
                let target_grace = if hit_is_newer {
                    PROBE_RACE_GRACE
                } else {
                    PROBE_STALE_GRACE
                };
                let candidate_deadline = tokio::time::Instant::now() + target_grace;
                grace_deadline = Some(match grace_deadline {
                    Some(existing) if hit_is_newer => existing.min(candidate_deadline),
                    Some(existing) => existing,
                    None => candidate_deadline,
                });
            }
        }
    }
    for h in probe_handles {
        h.abort();
    }
    if cancel.load(Ordering::Relaxed) {
        return UpdateStatus::Idle;
    }

    let Some((expected_sum, version_tag, sums_text, cli_sum, candidates)) =
        select_manifest_plan(hits, source_pref)
    else {
        return UpdateStatus::Error(
            "Unable to reach GitHub Releases or mirror (check internet/VPN)".into(),
        );
    };

    if !is_safe_to_apply_manifest(version_tag.as_deref(), app_version(), &candidates) {
        return UpdateStatus::UpToDate {
            latest: version_tag,
        };
    }

    if is_downgrade(version_tag.as_deref(), app_version()) {
        return UpdateStatus::UpToDate {
            latest: version_tag,
        };
    }

    if current_sum.eq_ignore_ascii_case(&expected_sum) {
        return UpdateStatus::UpToDate {
            latest: version_tag,
        };
    }

    let target_exe = match resolve_writable_install_target(&exe) {
        Ok(p) => p,
        Err(reason) => {
            return UpdateStatus::ManualAction {
                version: version_tag,
                message: reason.to_string(),
                release_url: RELEASE_PAGE_URL.to_string(),
            };
        }
    };
    let redirected = target_exe != exe;

    let dir = target_exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    // If a redirected user-local binary already has the exact expected SHA-256, activate it directly.
    if redirected && target_exe.exists() {
        if let Ok(Ok(existing_sum)) = tokio::task::spawn_blocking({
            let p = target_exe.clone();
            move || sha256_file(&p)
        })
        .await
        {
            if existing_sum.eq_ignore_ascii_case(&expected_sum) {
                #[cfg(target_os = "linux")]
                finalize_linux_user_overlay(&target_exe, version_tag.as_deref());
                let cli_updated = try_update_sibling_cli(
                    &dir,
                    &candidates,
                    sums_text.as_deref(),
                    cli_sum.as_deref(),
                    true,
                    &cancel,
                )
                .await;
                return UpdateStatus::Applied {
                    asset: asset.to_string(),
                    version: version_tag,
                    cli_updated,
                    target_exe,
                };
            }
        }
    }

    let tmp_path = dir.join(format!(".srv-desktop-upd-{}", std::process::id()));

    let mut last_dl_err: Option<String> = None;
    let mut downloaded = false;

    for hit in &candidates {
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&tmp_path);
            return UpdateStatus::Idle;
        }
        let dl_url = format!("{}/{asset}", hit.base);
        match download_from_url_to_file(
            &dl_url,
            &tmp_path,
            &hit.label,
            asset,
            &version_tag,
            &tx,
            &cancel,
        )
        .await
        {
            Ok(()) => {
                let _ = tx.send(UpdateStatus::Verifying {
                    asset: asset.to_string(),
                    version: version_tag.clone(),
                });
                let verify_res = tokio::task::spawn_blocking({
                    let tmp = tmp_path.clone();
                    let target = target_exe.clone();
                    let expected = expected_sum.clone();
                    let ver = version_tag.clone();
                    move || -> Result<()> {
                        let got = sha256_file(&tmp)?;
                        if !got.eq_ignore_ascii_case(&expected) {
                            return Err(anyhow!("SHA-256 mismatch (got {got:.12}, expected {expected:.12})"));
                        }
                        atomic_replace_binary(&tmp, &target, ver.as_deref())
                    }
                })
                .await;

                match verify_res {
                    Ok(Ok(())) => {
                        downloaded = true;
                        break;
                    }
                    Ok(Err(e)) => {
                        last_dl_err = Some(format!("{}: {e}", hit.label));
                        let _ = std::fs::remove_file(&tmp_path);
                    }
                    Err(e) => {
                        last_dl_err = Some(format!("{}: {e}", hit.label));
                        let _ = std::fs::remove_file(&tmp_path);
                    }
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                if cancel.load(Ordering::Relaxed) {
                    return UpdateStatus::Idle;
                }
                last_dl_err = Some(e.to_string());
            }
        }
    }

    if !downloaded {
        let _ = std::fs::remove_file(&tmp_path);
        return UpdateStatus::Error(
            last_dl_err.unwrap_or_else(|| "Download failed from all sources".into()),
        );
    }

    #[cfg(target_os = "linux")]
    finalize_linux_user_overlay(&target_exe, version_tag.as_deref());

    let cli_updated = try_update_sibling_cli(
        &dir,
        &candidates,
        sums_text.as_deref(),
        cli_sum.as_deref(),
        redirected,
        &cancel,
    )
    .await;

    UpdateStatus::Applied {
        asset: asset.to_string(),
        version: version_tag,
        cli_updated,
        target_exe,
    }
}

/// Refuses blind downgrades from untagged fallback manifests (`SHA256SUMS` / `.sha256` without
/// `latest.json`) served solely by a mirror — an untagged mirror can never silently overwrite a
/// newer installed release.
fn is_safe_to_apply_manifest(
    version_tag: Option<&str>,
    local_version: &str,
    candidates: &[ManifestHit],
) -> bool {
    if is_downgrade(version_tag, local_version) {
        return false;
    }
    if version_tag.is_none()
        && !candidates
            .iter()
            .any(|c| c.label == "GitHub" || c.label == "Custom")
    {
        return false;
    }
    true
}

/// Cleans up `/proc/self/exe`'s `" (deleted)"` suffix after Linux atomic binary replacement.
fn normalize_restart_exe(raw: &Path) -> PathBuf {
    let s = raw.to_string_lossy();
    if let Some(stripped) = s.strip_suffix(" (deleted)") {
        PathBuf::from(stripped)
    } else {
        raw.to_path_buf()
    }
}

/// Detects `<App>.app` root if `exe` lives at `<App>.app/Contents/MacOS/<bin>`.
#[cfg(any(target_os = "macos", test))]
fn macos_app_bundle_root(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|s| s.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|s| s.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if app_dir.extension().and_then(|s| s.to_str()) != Some("app") {
        return None;
    }
    Some(app_dir.to_path_buf())
}

/// Spawns the newly replaced executable (or macOS `.app` bundle) and exits cleanly.
pub fn restart_self(target_exe: Option<&Path>) -> Result<()> {
    let exe = match target_exe {
        Some(p) => normalize_restart_exe(p),
        None => {
            #[cfg(target_os = "linux")]
            let fallback = detect_newer_installed_version().map(|(_, p)| p);
            #[cfg(not(target_os = "linux"))]
            let fallback: Option<PathBuf> = None;
            match fallback {
                Some(p) => normalize_restart_exe(&p),
                None => normalize_restart_exe(&std::env::current_exe()?),
            }
        }
    };
    let args: Vec<_> = std::env::args_os().skip(1).collect();

    #[cfg(target_os = "macos")]
    if let Some(app_dir) = macos_app_bundle_root(&exe) {
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-n").arg(&app_dir);
        if !args.is_empty() {
            cmd.arg("--args").args(&args);
        }
        if cmd.spawn().is_ok() {
            std::process::exit(0);
        }
    }

    std::process::Command::new(&exe)
        .args(&args)
        // Never leak `SRV_NO_USER_HANDOFF=1` across restarts so system-bin -> user-bin handoff stays live.
        .env_remove("SRV_NO_USER_HANDOFF")
        .spawn()?;
    std::process::exit(0);
}

/// Opens a local file or folder with the operating system's default application.
pub fn open_local_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(anyhow!("Local file does not exist: {}", path.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        return Ok(());
    }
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

    #[test]
    fn parses_semver_extracts_redirect_tag_and_prevents_downgrade() {
        assert_eq!(parse_semver("v0.8.0"), Some((0, 8, 0)));
        assert_eq!(parse_semver("0.8.1-rc1"), Some((0, 8, 1)));
        assert_eq!(
            extract_release_tag_from_url(
                "https://github.com/MiracleWeb3/srv/releases/download/v0.8.0/srv-desktop-windows-amd64.exe"
            )
            .as_deref(),
            Some("v0.8.0")
        );
        assert!(is_downgrade(Some("v0.8.0"), "0.8.1"));
        assert!(!is_downgrade(Some("v0.8.1"), "0.8.0"));
        assert!(!is_downgrade(Some("v0.8.0"), "0.8.0"));
        assert!(!is_downgrade(Some("latest"), "0.8.0"));
    }

    #[test]
    fn selects_mirror_when_matching_and_ignores_stale_mirror() {
        let fresh_sum = "a".repeat(64);
        let stale_sum = "b".repeat(64);

        // Mirror synced with GitHub: Auto picks Mirror first for speed, keeps GitHub fallback.
        let hits = vec![
            ManifestHit {
                label: "GitHub".into(),
                base: DEFAULT_GITHUB_BASE.into(),
                expected_sum: fresh_sum.clone(),
                release_tag: Some("v0.8.1".into()),
                all_sums_text: None,
                cli_expected_sum: None,
            },
            ManifestHit {
                label: "Mirror".into(),
                base: DEFAULT_MIRROR_BASE.into(),
                expected_sum: fresh_sum.clone(),
                release_tag: None,
                all_sums_text: Some("sums".into()),
                cli_expected_sum: None,
            },
        ];
        let (sum, ver, _, _, order) = select_manifest_plan(hits, UpdateSourcePref::Auto).unwrap();
        assert_eq!(sum, fresh_sum);
        assert_eq!(ver.as_deref(), Some("v0.8.1"));
        assert_eq!(order.len(), 2);
        assert_eq!(order[0].label, "Mirror");
        assert_eq!(order[1].label, "GitHub");

        // Mirror stale: Auto discards stale mirror and downloads only from GitHub.
        let hits = vec![
            ManifestHit {
                label: "GitHub".into(),
                base: DEFAULT_GITHUB_BASE.into(),
                expected_sum: fresh_sum.clone(),
                release_tag: Some("v0.8.4".into()),
                all_sums_text: None,
                cli_expected_sum: None,
            },
            ManifestHit {
                label: "Mirror".into(),
                base: DEFAULT_MIRROR_BASE.into(),
                expected_sum: stale_sum,
                release_tag: Some("v0.8.3".into()),
                all_sums_text: None,
                cli_expected_sum: None,
            },
        ];
        let (sum, ver, _, _, order) =
            select_manifest_plan(hits, UpdateSourcePref::MirrorFirst).unwrap();
        assert_eq!(sum, fresh_sum);
        assert_eq!(ver.as_deref(), Some("v0.8.4"));
        assert_eq!(order.len(), 1);
        assert_eq!(order[0].label, "GitHub");

        // Untagged stale mirror (e.g. legacy `.sha256` fallback) MUST NOT hijack GitHub's newer tag,
        // even under `MirrorFirst`.
        let hits = vec![
            ManifestHit {
                label: "GitHub".into(),
                base: DEFAULT_GITHUB_BASE.into(),
                expected_sum: fresh_sum.clone(),
                release_tag: Some("v0.9.31".into()),
                all_sums_text: None,
                cli_expected_sum: None,
            },
            ManifestHit {
                label: "Mirror".into(),
                base: DEFAULT_MIRROR_BASE.into(),
                expected_sum: "c".repeat(64),
                release_tag: None,
                all_sums_text: None,
                cli_expected_sum: None,
            },
        ];
        let (sum, ver, _, _, order) =
            select_manifest_plan(hits, UpdateSourcePref::MirrorFirst).unwrap();
        assert_eq!(sum, fresh_sum);
        assert_eq!(ver.as_deref(), Some("v0.9.31"));
        assert_eq!(order.len(), 1);
        assert_eq!(order[0].label, "GitHub");

        // Untagged mirror-only fallback must never silently downgrade a newer installed version.
        let untagged_mirror = vec![ManifestHit {
            label: "Mirror".into(),
            base: DEFAULT_MIRROR_BASE.into(),
            expected_sum: "d".repeat(64),
            release_tag: None,
            all_sums_text: None,
            cli_expected_sum: None,
        }];
        assert!(!is_safe_to_apply_manifest(None, "0.9.30", &untagged_mirror));
        assert!(!is_safe_to_apply_manifest(Some("v0.9.25"), "0.9.30", &order));
        assert!(is_safe_to_apply_manifest(Some("v0.9.31"), "0.9.30", &order));
    }

    #[test]
    fn parses_latest_json_manifest_and_restart_paths() {
        let sum_desk = "a".repeat(64);
        let sum_cli = "b".repeat(64);
        let json = format!(
            r#"{{"tag":"v0.8.4","version":"0.8.4","assets":{{"srv-desktop-linux-amd64":{{"sha256":"{sum_desk}","size":123}},"srv-linux-amd64":{{"sha256":"{sum_cli}","size":45}}}}}}"#
        );
        let (desk, tag, cli) =
            parse_latest_manifest_json(&json, "srv-desktop-linux-amd64", Some("srv-linux-amd64"))
                .unwrap();
        assert_eq!(desk, sum_desk);
        assert_eq!(tag.as_deref(), Some("v0.8.4"));
        assert_eq!(cli.as_deref(), Some(sum_cli.as_str()));

        assert_eq!(
            normalize_restart_exe(Path::new("/home/u/.local/bin/srv-desktop (deleted)")),
            PathBuf::from("/home/u/.local/bin/srv-desktop")
        );
        assert_eq!(
            macos_app_bundle_root(Path::new("/Applications/SRV.app/Contents/MacOS/srv-desktop")),
            Some(PathBuf::from("/Applications/SRV.app"))
        );
        assert_eq!(
            macos_app_bundle_root(Path::new("/Users/u/.local/bin/srv-desktop")),
            None
        );
        assert!(should_handoff_user_version("0.8.4", "0.8.5"));
        assert!(!should_handoff_user_version("0.8.5", "0.8.5"));
        assert!(!should_handoff_user_version("0.9.0", "0.8.5"));
        let entry = render_linux_desktop_entry(Path::new("/home/u/.local/bin/srv-desktop"));
        assert!(entry.contains("Exec=/home/u/.local/bin/srv-desktop %u"));
        assert!(entry.contains("MimeType=x-scheme-handler/srv;"));
        assert!(entry.contains("StartupWMClass=srv-desktop"));
    }

    #[test]
    fn detects_local_cargo_dev_build_paths_and_allows_installed_paths() {
        assert!(is_dev_build_path(Path::new(
            "/root/srv/desktop/target/debug/srv-desktop"
        )));
        assert!(is_dev_build_path(Path::new(
            "/root/srv/desktop/target/release/srv-desktop"
        )));
        assert!(is_dev_build_path(Path::new(
            "/Users/dev/srv/desktop/target/debug/srv-desktop"
        )));
        assert!(is_dev_build_path(Path::new(
            "/root/srv/desktop/target/x86_64-unknown-linux-gnu/release/srv-desktop"
        )));
        assert!(is_dev_build_path(Path::new(
            "/Users/dev/srv/desktop/target/aarch64-apple-darwin/debug/srv-desktop"
        )));
        assert!(!is_dev_build_path(Path::new("/usr/local/bin/srv-desktop")));
        assert!(!is_dev_build_path(Path::new("/home/u/.local/bin/srv-desktop")));
        assert!(!is_dev_build_path(Path::new(
            "/Applications/SRV.app/Contents/MacOS/srv-desktop"
        )));
        // Under debug_assertions, is_dev_build_exe blocks self-replacement even on installed paths;
        // under --release it must allow installed paths while still blocking target/ paths.
        assert_eq!(
            is_dev_build_exe(Path::new("/usr/local/bin/srv-desktop")),
            cfg!(debug_assertions)
        );
        assert!(is_dev_build_exe(Path::new(
            "/root/srv/desktop/target/release/srv-desktop"
        )));
    }

    #[test]
    fn patches_macos_plist_versions_cleanly() {
        let src = "<key>CFBundleShortVersionString</key>\n  <string>0.7.0</string>\n<key>CFBundleVersion</key>\n  <string>0.7.0</string>";
        let p1 = patch_plist_key(src, "CFBundleShortVersionString", "0.8.0");
        let p2 = patch_plist_key(&p1, "CFBundleVersion", "0.8.0");
        assert!(p2.contains("<key>CFBundleShortVersionString</key>\n  <string>0.8.0</string>"));
        assert!(p2.contains("<key>CFBundleVersion</key>\n  <string>0.8.0</string>"));
    }

    #[test]
    fn downloads_multistream_range_and_verifies_sha256() {
        use sha2::{Digest, Sha256};
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // > 1 MiB payload to trigger multi-stream Range worker pool.
        let payload: Arc<Vec<u8>> = Arc::new(
            (0..(1_300_000usize))
                .map(|i| ((i * 31 + 7) % 251) as u8)
                .collect(),
        );
        let expected_sum = hex::encode(Sha256::digest(payload.as_slice()));

        let srv_payload = payload.clone();
        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_srv_c = stop_srv.clone();
        listener.set_nonblocking(true).unwrap();
        let srv_handle = std::thread::spawn(move || {
            while !stop_srv_c.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let data = srv_payload.clone();
                        std::thread::spawn(move || {
                            // BSD/macOS sockets inherit O_NONBLOCK from a nonblocking TcpListener.
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let mut buf = Vec::new();
                            let mut chunk = [0u8; 2048];
                            loop {
                                match stream.read(&mut chunk) {
                                    Ok(0) | Err(_) => return,
                                    Ok(n) => {
                                        buf.extend_from_slice(&chunk[..n]);
                                        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
                                            break;
                                        }
                                    }
                                }
                            }
                            let req = String::from_utf8_lossy(&buf);
                            let is_head = req.starts_with("HEAD ");
                            let range_hdr = req.lines().find_map(|l| {
                                let lower = l.to_ascii_lowercase();
                                lower.strip_prefix("range:").map(|v| v.trim().to_string())
                            });
                            let total = data.len();
                            if let Some(rh) = range_hdr.and_then(|r| r.strip_prefix("bytes=").map(str::to_string)) {
                                let (s, e) = rh.split_once('-').unwrap();
                                let start: usize = s.parse().unwrap();
                                let end: usize = e.parse().unwrap_or(total - 1).min(total - 1);
                                let slice = &data[start..=end];
                                let hdr = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                    slice.len()
                                );
                                let _ = stream.write_all(hdr.as_bytes());
                                if !is_head {
                                    let _ = stream.write_all(slice);
                                }
                            } else {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                                );
                                let _ = stream.write_all(hdr.as_bytes());
                                if !is_head {
                                    let _ = stream.write_all(&data);
                                }
                            }
                            let _ = stream.flush();
                            let _ = stream.shutdown(std::net::Shutdown::Write);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("srv-upd-dl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_file = dir.join("srv-desktop-test.bin");

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let url = format!("http://{addr}/srv-desktop-test");

        rt.block_on(async {
            download_from_url_to_file(
                &url,
                &out_file,
                "TestMirror",
                "srv-desktop-test",
                &Some("v0.8.0".into()),
                &tx,
                &cancel,
            )
            .await
            .unwrap();
        });
        drop(tx);
        let mut saw_progress = false;
        while let Ok(st) = rx.try_recv() {
            if matches!(st, UpdateStatus::Downloading { bytes_total, .. } if bytes_total == 1_300_000) {
                saw_progress = true;
            }
        }
        assert!(saw_progress);
        assert_eq!(sha256_file(&out_file).unwrap(), expected_sum);

        // Cancelled download returns cleanly without leaving orphaned complete file.
        let cancelled = Arc::new(AtomicBool::new(true));
        let (tx2, _rx2) = mpsc::unbounded_channel();
        let cancel_file = dir.join("srv-desktop-cancel.bin");
        let cancel_res = rt.block_on(async {
            download_from_url_to_file(
                &url,
                &cancel_file,
                "TestMirror",
                "srv-desktop-test",
                &None,
                &tx2,
                &cancelled,
            )
            .await
        });
        assert!(cancel_res.is_err());

        stop_srv.store(true, Ordering::Relaxed);
        let _ = srv_handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
