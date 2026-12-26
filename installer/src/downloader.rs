//! Parallel GitHub vs Fast Mirror racer, multi-stream HTTP Range downloader, and SHA-256 verifier.

use srv_arcade::sha256::Sha256;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn curl_command() -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("curl.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new("curl")
    }
}

fn install_downloaded_binary(tmp_dest: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let _ = fs::set_permissions(tmp_dest, fs::Permissions::from_mode(0o755));
        fs::rename(tmp_dest, dest)
    }
    #[cfg(windows)]
    {
        if !dest.exists() {
            return fs::rename(tmp_dest, dest);
        }
        // Windows locks running .exe files against overwrite, but allows renaming them aside.
        let mut backup = PathBuf::from(format!("{}.old", dest.display()));
        if backup.exists() && fs::remove_file(&backup).is_err() {
            backup = PathBuf::from(format!("{}.old.{}", dest.display(), std::process::id()));
            let _ = fs::remove_file(&backup);
        }
        fs::rename(dest, &backup)?;
        if let Err(e) = fs::rename(tmp_dest, dest) {
            let _ = fs::rename(&backup, dest);
            return Err(e);
        }
        let _ = fs::remove_file(&backup);
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AssetMeta {
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct HostManifest {
    pub base: String,
    pub label: String,
    pub version: String,
    pub assets: HashMap<String, AssetMeta>,
    pub latency_ms: u64,
}

pub struct ProbeState {
    pub done: bool,
    pub primary: Option<HostManifest>,
    pub alt: Option<HostManifest>,
}

pub struct AssetProgress {
    pub key: &'static str,
    pub label: &'static str,
    pub asset: String,
    pub dest: PathBuf,
    pub sha256: String,
    pub total: AtomicU64,
    pub final_bytes: AtomicU64,
    pub streams: usize,
    pub verified: AtomicBool,
    pub failed: AtomicBool,
    pub status: Mutex<String>,
    pub error: Mutex<String>,
    pub parts: Mutex<Vec<PathBuf>>,
}

impl AssetProgress {
    pub fn current_bytes(&self) -> u64 {
        if self.verified.load(Ordering::Relaxed) {
            let t = self.total.load(Ordering::Relaxed);
            return if t > 0 { t } else { self.final_bytes.load(Ordering::Relaxed) };
        }
        let parts = self.parts.lock().unwrap().clone();
        let mut got = 0u64;
        for p in parts {
            if let Ok(m) = fs::metadata(&p) {
                got += m.len();
            }
        }
        let t = self.total.load(Ordering::Relaxed);
        if t > 0 { got.min(t) } else { got }
    }
}

pub struct DownloadState {
    pub started: bool,
    pub started_at: Option<Instant>,
    pub phase: String,
    pub host_label: String,
    pub version: String,
    pub release_base: String,
    pub items: Vec<Arc<AssetProgress>>,
    pub done: bool,
    pub done_at: Option<Instant>,
    pub fatal: String,
    pub cli_installed: bool,
    pub desktop_installed: bool,
    pub icons_fetched: bool,
    pub streams: usize,
}

impl DownloadState {
    pub fn new(primary_url: &str) -> Self {
        Self {
            started: false,
            started_at: None,
            phase: "ожидание".into(),
            host_label: "поиск...".into(),
            version: String::new(),
            release_base: primary_url.to_string(),
            items: Vec::new(),
            done: false,
            done_at: None,
            fatal: String::new(),
            cli_installed: false,
            desktop_installed: false,
            icons_fetched: false,
            streams: 0,
        }
    }
}

#[derive(Clone)]
pub struct DownloadConfig {
    pub primary: String,
    pub fallback: String,
    pub explicit: bool,
    pub bin_dir: PathBuf,
    pub cli_asset: String,
    pub desktop_asset: String,
    pub os_name: String,
    pub icon_png: PathBuf,
    pub icon_svg: PathBuf,
}

pub fn spawn_manifest_probe(
    cfg: DownloadConfig,
    probe: Arc<(Mutex<ProbeState>, Condvar)>,
) {
    thread::spawn(move || {
        let (p, a) = race_manifests(&cfg);
        let (lock, cv) = &*probe;
        let mut st = lock.lock().unwrap();
        st.primary = p;
        st.alt = a;
        st.done = true;
        cv.notify_all();
    });
}

pub fn spawn_download(
    cfg: DownloadConfig,
    want_cli: bool,
    want_desktop: bool,
    probe: Arc<(Mutex<ProbeState>, Condvar)>,
    dl: Arc<Mutex<DownloadState>>,
    cancel: Arc<AtomicBool>,
) {
    {
        let mut s = dl.lock().unwrap();
        if s.started {
            return;
        }
        s.started = true;
        s.started_at = Some(Instant::now());
        s.phase = "поиск быстрого зеркала".into();
    }

    thread::spawn(move || {
        let (primary, alt) = {
            let (lock, cv) = &*probe;
            let mut st = lock.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(9);
            while !st.done {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (guard, _) = cv.wait_timeout(st, deadline - now).unwrap();
                st = guard;
            }
            (st.primary.clone(), st.alt.clone())
        };

        let primary = match primary {
            Some(p) => p,
            None => {
                let mut s = dl.lock().unwrap();
                s.fatal = format!("Не удалось получить манифест релиза с {}", cfg.primary);
                s.done = true;
                s.done_at = Some(Instant::now());
                return;
            }
        };

        let mut items = Vec::new();
        let cli_bin_name = if cfg.os_name == "windows" { "srv.exe" } else { "srv" };
        let desk_bin_name = if cfg.os_name == "windows" { "srv-desktop.exe" } else { "srv-desktop" };
        if want_cli {
            if let Some(m) = primary.assets.get(&cfg.cli_asset) {
                items.push(Arc::new(AssetProgress {
                    key: "cli",
                    label: "CLI",
                    asset: cfg.cli_asset.clone(),
                    dest: cfg.bin_dir.join(cli_bin_name),
                    sha256: m.sha256.clone(),
                    total: AtomicU64::new(m.size),
                    final_bytes: AtomicU64::new(0),
                    streams: 2,
                    verified: AtomicBool::new(false),
                    failed: AtomicBool::new(false),
                    status: Mutex::new("в очереди".into()),
                    error: Mutex::new(String::new()),
                    parts: Mutex::new(Vec::new()),
                }));
            }
        }
        if want_desktop && !cfg.desktop_asset.is_empty() {
            if let Some(m) = primary.assets.get(&cfg.desktop_asset) {
                items.push(Arc::new(AssetProgress {
                    key: "desktop",
                    label: "Desktop",
                    asset: cfg.desktop_asset.clone(),
                    dest: cfg.bin_dir.join(desk_bin_name),
                    sha256: m.sha256.clone(),
                    total: AtomicU64::new(m.size),
                    final_bytes: AtomicU64::new(0),
                    streams: 4,
                    verified: AtomicBool::new(false),
                    failed: AtomicBool::new(false),
                    status: Mutex::new("в очереди".into()),
                    error: Mutex::new(String::new()),
                    parts: Mutex::new(Vec::new()),
                }));
            }
        }

        if items.is_empty() {
            let mut s = dl.lock().unwrap();
            s.fatal = "Запрошенные бинарники не найдены в текущем релизе".into();
            s.done = true;
            s.done_at = Some(Instant::now());
            return;
        }

        let total_streams: usize = items.iter().map(|i| i.streams).sum();
        {
            let mut s = dl.lock().unwrap();
            s.phase = "загрузка".into();
            s.host_label = primary.label.clone();
            s.version = primary.version.clone();
            s.release_base = primary.base.clone();
            s.items = items.clone();
            s.streams = total_streams;
        }

        let _ = fs::create_dir_all(&cfg.bin_dir);
        let workdir = cfg.bin_dir.join(format!(".srv-dl-work-{}", std::process::id()));
        let _ = fs::create_dir_all(&workdir);

        // Fetch Linux icons in parallel
        let icon_handle = if cfg.os_name == "linux" && items.iter().any(|i| i.key == "desktop") {
            let base = primary.base.clone();
            let png = cfg.icon_png.clone();
            let svg = cfg.icon_svg.clone();
            let dl_c = dl.clone();
            Some(thread::spawn(move || {
                if let Some(p) = png.parent() { let _ = fs::create_dir_all(p); }
                if let Some(p) = svg.parent() { let _ = fs::create_dir_all(p); }
                let ok_png = run_curl_file(&format!("{}/srv-desktop.png", base), &png, None);
                let _ = run_curl_file(&format!("{}/srv-desktop.svg", base), &svg, None);
                if ok_png {
                    dl_c.lock().unwrap().icons_fetched = true;
                }
            }))
        } else {
            None
        };

        let alt_base = alt.as_ref().map(|a| a.base.clone());
        let mut handles = Vec::new();
        for item in &items {
            let it = item.clone();
            let b1 = primary.base.clone();
            let b2 = alt_base.clone();
            let wd = workdir.clone();
            let c_flag = cancel.clone();
            handles.push(thread::spawn(move || {
                download_one_asset(&it, &b1, b2.as_deref(), &wd, &c_flag)
            }));
        }

        let mut all_ok = true;
        let mut first_err = String::new();
        for (h, it) in handles.into_iter().zip(items.iter()) {
            let ok = h.join().unwrap_or(false);
            if !ok && all_ok {
                all_ok = false;
                first_err = it.error.lock().unwrap().clone();
            }
        }
        if let Some(ih) = icon_handle {
            let _ = ih.join();
        }
        let _ = fs::remove_dir_all(&workdir);

        if !all_ok {
            let mut s = dl.lock().unwrap();
            s.fatal = if first_err.is_empty() {
                "Ошибка загрузки файлов SRV".into()
            } else {
                format!("srv: {}", first_err)
            };
            s.done = true;
            s.done_at = Some(Instant::now());
            return;
        }

        let cli_ok = items.iter().any(|i| i.key == "cli" && i.verified.load(Ordering::Relaxed));
        let desk_ok = items.iter().any(|i| i.key == "desktop" && i.verified.load(Ordering::Relaxed));
        if desk_ok {
            let ver_file = cfg.bin_dir.join(".srv-desktop-version");
            if !primary.version.is_empty() {
                let _ = fs::write(&ver_file, format!("{}\n", primary.version));
            } else {
                let _ = fs::remove_file(&ver_file);
            }
        }

        let mut s = dl.lock().unwrap();
        s.cli_installed = cli_ok;
        s.desktop_installed = desk_ok;
        s.phase = "готово".into();
        s.done = true;
        s.done_at = Some(Instant::now());
    });
}

fn curl_text(url: &str, timeout_s: u32) -> Option<String> {
    let out = curl_command()
        .args([
            "-fsSL",
            "--compressed",
            "--proto", "=https",
            "--proto-redir", "=https",
            "--connect-timeout", "3",
            "--max-time", &timeout_s.to_string(),
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout).ok()
    } else {
        None
    }
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches('v');
    let mut parts = clean.split('.').map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_sums(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(h), Some(name)) = (it.next(), it.next()) {
            if is_hex64(h) {
                map.insert(name.trim_start_matches('*').to_string(), h.to_ascii_lowercase());
            }
        }
    }
    map
}

/// Zero-dependency targeted parser for SRV's flat `latest.json` manifest.
fn parse_latest_json(raw: &str) -> Option<(String, HashMap<String, AssetMeta>)> {
    let version = extract_json_str(raw, "\"version\"").unwrap_or_default();
    let assets_pos = raw.find("\"assets\"")?;
    let brace_start = raw[assets_pos..].find('{')? + assets_pos + 1;
    let slice = &raw[brace_start..];
    let mut assets = HashMap::new();
    let mut pos = 0usize;
    let bytes = slice.as_bytes();
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos] != b'"' && bytes[pos] != b'}' {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] == b'}' {
            break;
        }
        let key_start = pos + 1;
        let mut key_end = key_start;
        while key_end < bytes.len() && bytes[key_end] != b'"' {
            key_end += 1;
        }
        if key_end >= bytes.len() {
            break;
        }
        let name = &slice[key_start..key_end];
        let obj_start = match slice[key_end..].find('{') {
            Some(off) => key_end + off,
            None => break,
        };
        let obj_end = match slice[obj_start..].find('}') {
            Some(off) => obj_start + off + 1,
            None => break,
        };
        let obj = &slice[obj_start..obj_end];
        if let Some(sha) = extract_json_str(obj, "\"sha256\"") {
            let sha_low = sha.to_ascii_lowercase();
            if is_hex64(&sha_low) {
                let size = extract_json_u64(obj, "\"size\"").unwrap_or(0);
                assets.insert(name.to_string(), AssetMeta { sha256: sha_low, size });
            }
        }
        pos = obj_end;
    }
    Some((version.trim_start_matches('v').to_string(), assets))
}

fn extract_json_str(hay: &str, key: &str) -> Option<String> {
    let idx = hay.find(key)? + key.len();
    let rest = &hay[idx..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return None;
    }
    let body = &after[1..];
    let end = body.find('"')?;
    Some(body[..end].to_string())
}

fn extract_json_u64(hay: &str, key: &str) -> Option<u64> {
    let idx = hay.find(key)? + key.len();
    let rest = &hay[idx..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn fetch_host_manifest(base: &str, label: &str, cfg: &DownloadConfig) -> Option<HostManifest> {
    let t0 = Instant::now();
    if let Some(raw) = curl_text(&format!("{}/latest.json", base), 6) {
        if let Some((version, assets)) = parse_latest_json(&raw) {
            if assets.contains_key(&cfg.cli_asset)
                || (!cfg.desktop_asset.is_empty() && assets.contains_key(&cfg.desktop_asset))
            {
                return Some(HostManifest {
                    base: base.to_string(),
                    label: label.to_string(),
                    version,
                    assets,
                    latency_ms: t0.elapsed().as_millis() as u64,
                });
            }
        }
    }
    let sums_raw = curl_text(&format!("{}/SHA256SUMS", base), 6)?;
    let sums = parse_sums(&sums_raw);
    if !sums.contains_key(&cfg.cli_asset) {
        return None;
    }
    let mut assets: HashMap<String, AssetMeta> = sums
        .into_iter()
        .map(|(k, v)| (k, AssetMeta { sha256: v, size: 0 }))
        .collect();
    if !cfg.desktop_asset.is_empty() {
        if let Some(d_txt) = curl_text(&format!("{}/{}.sha256", base, cfg.desktop_asset), 5) {
            if let Some(h) = parse_sums(&d_txt).remove(&cfg.desktop_asset) {
                assets.insert(cfg.desktop_asset.clone(), AssetMeta { sha256: h, size: 0 });
            }
        }
    }
    Some(HostManifest {
        base: base.to_string(),
        label: label.to_string(),
        version: String::new(),
        assets,
        latency_ms: t0.elapsed().as_millis() as u64,
    })
}

fn race_manifests(cfg: &DownloadConfig) -> (Option<HostManifest>, Option<HostManifest>) {
    let mut candidates = vec![(
        cfg.primary.clone(),
        if cfg.explicit { "Custom".to_string() } else { "GitHub".to_string() },
    )];
    if !cfg.explicit && !cfg.fallback.is_empty() && cfg.fallback != cfg.primary {
        candidates.push((cfg.fallback.clone(), "Fast Mirror".to_string()));
    }
    if candidates.len() == 1 {
        let r = fetch_host_manifest(&candidates[0].0, &candidates[0].1, cfg);
        return (r, None);
    }

    let results = Arc::new((Mutex::new(Vec::<HostManifest>::new()), Condvar::new()));
    let mut handles = Vec::new();
    for (url, lbl) in candidates {
        let r_c = results.clone();
        let c_c = cfg.clone();
        handles.push(thread::spawn(move || {
            if let Some(m) = fetch_host_manifest(&url, &lbl, &c_c) {
                let (lock, cv) = &*r_c;
                lock.lock().unwrap().push(m);
                cv.notify_all();
            }
        }));
    }

    {
        let (lock, cv) = &*results;
        let mut g = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(7);
        while g.is_empty() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (ng, _) = cv.wait_timeout(g, deadline - now).unwrap();
            g = ng;
        }
        if g.len() == 1 {
            // If Fast Mirror beat GitHub, give GitHub up to 3.5s so a stale mirror can never
            // cause `install.sh` / `srv-installer` to install an older release.
            let wait_ms = if g[0].label == "GitHub" { 850 } else { 3500 };
            let grace = Instant::now() + Duration::from_millis(wait_ms);
            while g.len() < 2 {
                let now = Instant::now();
                if now >= grace {
                    break;
                }
                let (ng, _) = cv.wait_timeout(g, grace - now).unwrap();
                g = ng;
            }
        }
    }

    let mut found = results.0.lock().unwrap().clone();
    if found.is_empty() {
        return (None, None);
    }
    found.sort_by(|a, b| {
        parse_semver(&b.version)
            .cmp(&parse_semver(&a.version))
            .then_with(|| a.latency_ms.cmp(&b.latency_ms))
    });
    let primary = found[0].clone();
    let alt = if found.len() > 1 && parse_semver(&found[1].version) == parse_semver(&primary.version) {
        Some(found[1].clone())
    } else {
        None
    };
    (Some(primary), alt)
}

fn probe_range_target(url: &str) -> (String, u64, bool) {
    let out = curl_command()
        .args([
            "-fsSL",
            "-I",
            "--proto", "=https",
            "--proto-redir", "=https",
            "--connect-timeout", "4",
            "--max-time", "6",
            "-w", "\n__EFF__%{url_effective}\n",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let out = match out {
        Ok(o) if o.status.success() => o,
        _ => return (url.to_string(), 0, false),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut eff = url.to_string();
    let mut size = 0u64;
    let mut can_range = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("__EFF__") {
            let t = rest.trim();
            if !t.is_empty() {
                eff = t.to_string();
            }
        } else {
            let low = line.to_ascii_lowercase();
            if low.starts_with("accept-ranges:") && low.contains("bytes") {
                can_range = true;
            } else if let Some(rest) = low.strip_prefix("content-length:") {
                if let Ok(v) = rest.trim().parse::<u64>() {
                    if v > 0 {
                        size = v;
                    }
                }
            }
        }
    }
    (eff, size, can_range)
}

fn run_curl_file(url: &str, out_path: &Path, byte_range: Option<(u64, u64)>) -> bool {
    let mut cmd = curl_command();
    cmd.args([
        "-fsSL",
        "--proto", "=https",
        "--proto-redir", "=https",
        "--connect-timeout", "8",
        "--speed-limit", "8192",
        "--speed-time", "14",
        "--retry", "2",
        "--retry-delay", "1",
    ]);
    if let Some((s, e)) = byte_range {
        cmd.args(["-r", &format!("{}-{}", s, e)]);
    }
    cmd.arg("-o").arg(out_path).arg(url);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.status().map(|st| st.success()).unwrap_or(false)
}

fn download_one_asset(
    item: &Arc<AssetProgress>,
    base_url: &str,
    alt_url: Option<&str>,
    workdir: &Path,
    cancel: &Arc<AtomicBool>,
) -> bool {
    let mut bases = vec![base_url.to_string()];
    if let Some(alt) = alt_url {
        if alt != base_url {
            bases.push(alt.to_string());
        }
    }
    let mut last_err = "download failed".to_string();

    for (host_idx, base) in bases.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let url = format!("{}/{}", base, item.asset);
        *item.status.lock().unwrap() = "загрузка".into();
        let (eff_url, head_size, can_range) = probe_range_target(&url);
        let known_total = item.total.load(Ordering::Relaxed);
        let size = if known_total > 0 { known_total } else { head_size };
        if size > 0 && known_total == 0 {
            item.total.store(size, Ordering::Relaxed);
        }

        let use_streams = if can_range && size >= 4 * 1024 * 1024 {
            item.streams
        } else {
            1
        };

        let mut ok = false;
        let mut part_paths = Vec::new();
        if use_streams > 1 {
            let chunk = (size + use_streams as u64 - 1) / use_streams as u64;
            let mut ranges = Vec::new();
            for i in 0..use_streams {
                let s = i as u64 * chunk;
                if s >= size {
                    break;
                }
                let e = (size - 1).min(s + chunk - 1);
                let pp = workdir.join(format!("{}.{}.part{}", item.key, host_idx, i));
                part_paths.push(pp.clone());
                ranges.push((s, e, pp));
            }
            *item.parts.lock().unwrap() = part_paths.clone();

            let mut handles = Vec::new();
            for (s, e, pp) in ranges {
                let u = eff_url.clone();
                handles.push(thread::spawn(move || {
                    let good = run_curl_file(&u, &pp, Some((s, e)));
                    let expected = e - s + 1;
                    let actual = fs::metadata(&pp).map(|m| m.len()).unwrap_or(0);
                    good && actual == expected
                }));
            }
            ok = true;
            for h in handles {
                if !h.join().unwrap_or(false) {
                    ok = false;
                }
            }
        }

        if !ok && !cancel.load(Ordering::Relaxed) {
            for p in &part_paths {
                let _ = fs::remove_file(p);
            }
            let single = workdir.join(format!("{}.{}.full", item.key, host_idx));
            part_paths = vec![single.clone()];
            *item.parts.lock().unwrap() = part_paths.clone();
            ok = run_curl_file(&url, &single, None);
        }

        if !ok {
            last_err = format!("не удалось скачать {} с {}", item.asset, base);
            for p in &part_paths {
                let _ = fs::remove_file(p);
            }
            continue;
        }

        *item.status.lock().unwrap() = "проверка SHA-256".into();
        let tmp_dest = item
            .dest
            .parent()
            .unwrap_or_else(|| Path::new("/tmp"))
            .join(format!(".srv-dl.{}.{}", item.key, std::process::id()));
        let mut hasher = Sha256::new();
        let mut written = 0u64;
        let assemble_res: std::io::Result<()> = (|| {
            let mut out_f = File::create(&tmp_dest)?;
            let mut buf = vec![0u8; 512 * 1024];
            for pp in &part_paths {
                let mut in_f = File::open(pp)?;
                loop {
                    let n = in_f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                    out_f.write_all(&buf[..n])?;
                    written += n as u64;
                }
            }
            out_f.flush()?;
            Ok(())
        })();

        for p in &part_paths {
            let _ = fs::remove_file(p);
        }

        match assemble_res {
            Ok(()) => {
                let digest = hasher.finalize_hex();
                if digest != item.sha256 {
                    let _ = fs::remove_file(&tmp_dest);
                    last_err = format!("ошибка SHA-256 для {}", item.asset);
                    continue;
                }
                if install_downloaded_binary(&tmp_dest, &item.dest).is_ok() {
                    item.final_bytes.store(written, Ordering::Relaxed);
                    if item.total.load(Ordering::Relaxed) == 0 {
                        item.total.store(written, Ordering::Relaxed);
                    }
                    item.verified.store(true, Ordering::Relaxed);
                    *item.status.lock().unwrap() = "готово".into();
                    return true;
                } else {
                    let _ = fs::remove_file(&tmp_dest);
                    last_err = format!("не удалось установить {}", item.dest.display());
                }
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp_dest);
                last_err = e.to_string();
            }
        }
    }

    item.failed.store(true, Ordering::Relaxed);
    *item.error.lock().unwrap() = last_err;
    *item.status.lock().unwrap() = "ошибка".into();
    false
}

pub fn detect_running_desktop_pids() -> Vec<u32> {
    let my_pid = std::process::id();
    #[cfg(windows)]
    {
        let mut cmd = Command::new("tasklist");
        cmd.args(["/FI", "IMAGENAME eq srv-desktop.exe", "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        let out = match cmd.output() {
            Ok(o) if o.status.success() => o,
            _ => return Vec::new(),
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut pids = Vec::new();
        for line in text.lines() {
            let mut cols = line.split(',');
            let img = cols.next().unwrap_or("").trim().trim_matches('"');
            if img.eq_ignore_ascii_case("srv-desktop.exe") {
                if let Some(pid_s) = cols.next() {
                    if let Ok(p) = pid_s.trim().trim_matches('"').parse::<u32>() {
                        if p > 1 && p != my_pid {
                            pids.push(p);
                        }
                    }
                }
            }
        }
        return pids;
    }
    #[cfg(not(windows))]
    {
        let out = match Command::new("pgrep")
            .args(["-x", "srv-desktop"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(o) if o.status.success() => o,
            _ => return Vec::new(),
        };
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .filter_map(|t| t.parse::<u32>().ok())
            .filter(|&p| p != my_pid)
            .collect()
    }
}

pub fn save_desktop_theme(theme_key: &str) {
    let cfg_dir = if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(home_dir)
            .join("srv")
    } else if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            PathBuf::from(xdg).join("srv")
        } else {
            home_dir().join(".config").join("srv")
        }
    } else {
        home_dir().join(".config").join("srv")
    };
    let _ = fs::create_dir_all(&cfg_dir);
    let path = cfg_dir.join("desktop.json");
    let content = if let Ok(old) = fs::read_to_string(&path) {
        if let Some(pos) = old.find("\"theme\"") {
            if let Some(colon) = old[pos..].find(':') {
                let val_start = pos + colon + 1;
                if let Some(q1) = old[val_start..].find('"') {
                    let q1_abs = val_start + q1;
                    if let Some(q2) = old[q1_abs + 1..].find('"') {
                        let q2_abs = q1_abs + 1 + q2;
                        format!("{}\"{}\"{}", &old[..q1_abs], theme_key, &old[q2_abs + 1..])
                    } else {
                        format!("{{\n  \"theme\": \"{}\"\n}}\n", theme_key)
                    }
                } else {
                    format!("{{\n  \"theme\": \"{}\"\n}}\n", theme_key)
                }
            } else {
                format!("{{\n  \"theme\": \"{}\"\n}}\n", theme_key)
            }
        } else if let Some(brace) = old.rfind('}') {
            let trimmed = old[..brace].trim_end();
            let sep = if trimmed.ends_with('{') || trimmed.ends_with(',') { "" } else { "," };
            format!("{}{}\n  \"theme\": \"{}\"\n}}\n", trimmed, sep, theme_key)
        } else {
            format!("{{\n  \"theme\": \"{}\"\n}}\n", theme_key)
        }
    } else {
        format!("{{\n  \"theme\": \"{}\"\n}}\n", theme_key)
    };
    let tmp = cfg_dir.join(format!("desktop.json.{}.tmp", std::process::id()));
    if fs::write(&tmp, content).is_ok() {
        #[cfg(windows)]
        let _ = fs::remove_file(&path);
        let _ = fs::rename(&tmp, &path);
    }
}

pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        return std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
    }
}

pub fn current_username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "друг".to_string())
}
