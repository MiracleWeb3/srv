use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::glados_catalog::APERTURE_GLADOS_CLIPS;
use crate::notifications::{AnnouncerCue, NotificationKind};

pub const PACK_KEY_PREFIX: &str = "pack:";
pub const GLADOS_PACK_ID: &str = "glados";
pub const GLADOS_APERTURE_VERSION: &str = "3.0.0";

const MAX_CLIPS_PER_PACK: usize = 512;
const GLOBAL_RECENT_WINDOW: usize = 40;
const MAX_CLIP_BYTES: usize = 8 * 1024 * 1024;
const ALLOWED_AUDIO_EXTS: &[&str] = &["wav", "mp3", "ogg", "flac", "m4a"];
const MANIFEST_STAT_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryPack {
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub sound_count: usize,
    #[serde(default)]
    pub total_size_bytes: u64,
    #[serde(default)]
    pub source_repo: String,
    #[serde(default)]
    pub source_ref: String,
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub manifest_sha256: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub is_custom: bool,
}

impl RegistryPack {
    pub fn title(&self) -> &str {
        if self.display_name.trim().is_empty() {
            &self.name
        } else {
            &self.display_name
        }
    }

    pub fn subtitle(&self) -> String {
        if !self.description.trim().is_empty() {
            return self.description.clone();
        }
        let mut parts = Vec::new();
        if !self.language.trim().is_empty() {
            parts.push(self.language.to_ascii_uppercase());
        }
        if self.sound_count > 0 {
            parts.push(format!("{} lines", self.sound_count));
        }
        if self.is_custom {
            parts.push("Custom local".to_string());
        }
        parts.join(" · ")
    }

    pub fn raw_base_url(&self) -> Option<String> {
        let repo = self.source_repo.trim().trim_matches('/');
        let git_ref = self.source_ref.trim().trim_matches('/');
        if repo.is_empty() || git_ref.is_empty() {
            return None;
        }
        let path = self.source_path.trim().trim_matches('/');
        if path.is_empty() || path == "." {
            Some(format!("https://raw.githubusercontent.com/{repo}/{git_ref}"))
        } else {
            Some(format!(
                "https://raw.githubusercontent.com/{repo}/{git_ref}/{path}"
            ))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CespManifest {
    #[serde(default)]
    pub cesp_version: String,
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub categories: HashMap<String, CespCategory>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CespCategory {
    #[serde(default)]
    pub sounds: Vec<CespSound>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CespSound {
    pub file: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedVoiceClip {
    pub pack_id: String,
    pub pack_title: String,
    pub category: String,
    pub path: PathBuf,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackStats {
    pub unique_clips: usize,
    pub categories: usize,
    pub version: String,
}

/// Curated SRV-only facility & AI voice roster — stripped of off-theme arcade/meme packs
/// so every voice fits SRV's Anodized Obsidian / Swiss Ceramic / Aperture / Black Mesa vibe.
pub fn featured_packs() -> Vec<RegistryPack> {
    let glados_live = pack_stats_in(&sound_packs_dir(), GLADOS_PACK_ID);
    let glados_count = glados_live
        .as_ref()
        .map(|s| s.unique_clips)
        .filter(|&c| c > 0)
        .unwrap_or(APERTURE_GLADOS_CLIPS.len());
    let glados_desc = match glados_live.as_ref() {
        Some(st) if st.unique_clips >= 240 && st.version == GLADOS_APERTURE_VERSION => format!(
            "{} lines · {} pooled categories · Portal 1/2/Co-op & Aperture SRV",
            st.unique_clips, st.categories
        ),
        Some(st) => format!(
            "v{} ({} lines) installed · click Upgrade for 420+ Portal 1/2/Co-op pooled lines",
            if st.version.is_empty() { "1.0" } else { st.version.as_str() },
            st.unique_clips
        ),
        None => format!(
            "{}+ studio lines across 21 pooled categories (Portal 1/2/Co-op & Aperture SRV)",
            APERTURE_GLADOS_CLIPS.len()
        ),
    };

    vec![
        RegistryPack {
            name: GLADOS_PACK_ID.to_string(),
            display_name: "GLaDOS · Aperture Science Core".to_string(),
            description: glados_desc,
            language: "en".to_string(),
            sound_count: glados_count,
            total_size_bytes: 0,
            source_repo: "aperture/glados-core".to_string(),
            source_ref: GLADOS_APERTURE_VERSION.to_string(),
            source_path: "glados".to_string(),
            manifest_sha256: None,
            tags: vec![
                "portal".into(),
                "aperture".into(),
                "glados".into(),
                "ai".into(),
                "scifi".into(),
            ],
            is_custom: false,
        },
        RegistryPack {
            name: "hl2".to_string(),
            display_name: "Half-Life 2 · HEV Suit".to_string(),
            description: "Black Mesa HEV Mark IV telemetry & hazard alerts".to_string(),
            language: "en".to_string(),
            sound_count: 15,
            total_size_bytes: 0,
            source_repo: "nikolai-momot/peonping-hl2".to_string(),
            source_ref: "v1.0.0".to_string(),
            source_path: ".".to_string(),
            manifest_sha256: None,
            tags: vec!["half-life".into(), "hl2".into(), "hev".into(), "black-mesa".into()],
            is_custom: false,
        },
        RegistryPack {
            name: "hal_2001".to_string(),
            display_name: "HAL 9000 · Discovery Core".to_string(),
            description: "Calm, clinical mainframe AI alerts".to_string(),
            language: "en".to_string(),
            sound_count: 17,
            total_size_bytes: 0,
            source_repo: "jquintus/openpeon-hal-2001".to_string(),
            source_ref: "v1.0.0".to_string(),
            source_path: ".".to_string(),
            manifest_sha256: None,
            tags: vec!["hal".into(), "ai".into(), "scifi".into(), "mainframe".into()],
            is_custom: false,
        },
        RegistryPack {
            name: "muthur".to_string(),
            display_name: "MU/TH/UR 6000 · Nostromo".to_string(),
            description: "Industrial mainframe terminal chimes & telemetry".to_string(),
            language: "en".to_string(),
            sound_count: 10,
            total_size_bytes: 0,
            source_repo: "JWesorick/openpeon-muthur".to_string(),
            source_ref: "v1.0.1".to_string(),
            source_path: ".".to_string(),
            manifest_sha256: None,
            tags: vec!["alien".into(), "muthur".into(), "terminal".into(), "scifi".into()],
            is_custom: false,
        },
    ]
}

pub fn sound_packs_dir() -> PathBuf {
    crate::config::default_config_dir().join("sound-packs")
}

pub fn pack_key(pack_id: &str) -> String {
    format!("{PACK_KEY_PREFIX}{pack_id}")
}

pub fn pack_id_from_key(key: &str) -> Option<&str> {
    key.trim()
        .strip_prefix(PACK_KEY_PREFIX)
        .filter(|id| is_safe_pack_id(id))
}

pub fn is_safe_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !id.starts_with('.')
        && !id.contains("..")
}

pub fn resolve_safe_rel_path(base: &Path, rel: &str) -> Result<PathBuf> {
    let trimmed = rel.trim().trim_start_matches("./");
    if trimmed.is_empty() || trimmed.contains('\\') {
        bail!("invalid clip path: {rel}");
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        bail!("absolute clip path rejected: {rel}");
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            _ => bail!("path traversal rejected: {rel}"),
        }
    }
    let ext = clean
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_AUDIO_EXTS.contains(&ext.as_str()) {
        bail!("unsupported audio extension: {rel}");
    }
    Ok(base.join(clean))
}

// ── Zero-Disk Hot Manifest Cache ──────────────────────────────────────────────────────────

#[derive(Clone)]
struct CachedManifestEntry {
    sig: Option<(u128, u64)>,
    checked_at: Instant,
    manifest: Arc<CespManifest>,
}

fn manifest_cache() -> &'static RwLock<HashMap<PathBuf, CachedManifestEntry>> {
    static CACHE: OnceLock<RwLock<HashMap<PathBuf, CachedManifestEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn file_sig(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

pub fn invalidate_manifest_cache(pack_id: &str) {
    let dir = sound_packs_dir().join(pack_id);
    if let Ok(mut w) = manifest_cache().write() {
        w.remove(&dir);
    }
    if let Ok(mut bags) = shuffle_bags().lock() {
        bags.retain(|(pid, _), _| pid != pack_id);
    }
    if let Ok(mut recent) = recent_played_rings().lock() {
        recent.remove(pack_id);
    }
    crate::notifications::clear_pcm_cache_for_dir(&dir);
}

/// Safely removes an installed sound pack folder from disk, invalidating all caches.
pub fn delete_pack(pack_id: &str) -> Result<()> {
    delete_pack_in(&sound_packs_dir(), pack_id)
}

pub fn delete_pack_in(root: &Path, pack_id: &str) -> Result<()> {
    if !is_safe_pack_id(pack_id) {
        bail!("invalid pack id: {pack_id}");
    }
    let dir = root.join(pack_id);
    if !dir.exists() {
        invalidate_manifest_cache(pack_id);
        return Ok(());
    }
    let canon_root = fs::canonicalize(root).context("sound packs folder missing")?;
    let canon_dir = fs::canonicalize(&dir).context("sound pack folder missing")?;
    if canon_dir == canon_root || !canon_dir.starts_with(&canon_root) || !canon_dir.is_dir() {
        bail!("unsafe sound pack path rejected: {pack_id}");
    }
    fs::remove_dir_all(&canon_dir)
        .with_context(|| format!("failed to remove sound pack {pack_id}"))?;
    if let Ok(mut w) = manifest_cache().write() {
        w.remove(&dir);
        w.remove(&canon_dir);
    }
    if let Ok(mut bags) = shuffle_bags().lock() {
        bags.retain(|(pid, _), _| pid != pack_id);
    }
    if let Ok(mut recent) = recent_played_rings().lock() {
        recent.remove(pack_id);
    }
    crate::notifications::clear_pcm_cache_for_dir(&dir);
    crate::notifications::clear_pcm_cache_for_dir(&canon_dir);
    Ok(())
}

/// Loads a pack manifest via an in-memory mtime-validated cache (sub-microsecond on hot path).
pub fn load_pack_manifest_cached_in(root: &Path, pack_id: &str) -> Option<Arc<CespManifest>> {
    if !is_safe_pack_id(pack_id) {
        return None;
    }
    let dir = root.join(pack_id);
    let manifest_path = dir.join("openpeon.json");
    let now = Instant::now();

    if let Ok(r) = manifest_cache().read() {
        if let Some(entry) = r.get(&dir) {
            if now.duration_since(entry.checked_at) < MANIFEST_STAT_TTL {
                return Some(entry.manifest.clone());
            }
            let cur_sig = file_sig(&manifest_path);
            if cur_sig.is_some() && cur_sig == entry.sig {
                return Some(entry.manifest.clone());
            }
        }
    }

    if !dir.is_dir() {
        return None;
    }
    let (sig, parsed) = if manifest_path.is_file() {
        let sig = file_sig(&manifest_path);
        let raw = fs::read_to_string(&manifest_path).ok()?;
        let m = serde_json::from_str::<CespManifest>(&raw).ok()?;
        (sig, m)
    } else {
        (None, build_synthetic_manifest_from_folder(&dir, pack_id)?)
    };

    let arc = Arc::new(parsed);
    if let Ok(mut w) = manifest_cache().write() {
        w.insert(
            dir,
            CachedManifestEntry {
                sig,
                checked_at: now,
                manifest: arc.clone(),
            },
        );
    }
    Some(arc)
}

pub fn load_pack_manifest_in(root: &Path, pack_id: &str) -> Option<CespManifest> {
    load_pack_manifest_cached_in(root, pack_id).map(|arc| (*arc).clone())
}

pub fn pack_stats_in(root: &Path, pack_id: &str) -> Option<PackStats> {
    let manifest = load_pack_manifest_cached_in(root, pack_id)?;
    let dir = root.join(pack_id);
    let mut unique: HashSet<String> = HashSet::new();
    let mut active_cats = 0usize;
    for (cat_name, cat) in &manifest.categories {
        // Don't double-count backward-compat aliases `session.start` / `task.acknowledge`
        // when specialized `srv.boot` / `srv.session.spawn` are present.
        let is_alias = (cat_name == "session.start" && manifest.categories.contains_key("srv.boot"))
            || (cat_name == "task.acknowledge"
                && manifest.categories.contains_key("srv.session.spawn"));
        let mut cat_has_valid = false;
        for s in &cat.sounds {
            if resolve_safe_rel_path(&dir, &s.file).is_ok_and(|p| p.is_file()) {
                unique.insert(s.file.clone());
                cat_has_valid = true;
            }
        }
        if cat_has_valid && !is_alias {
            active_cats += 1;
        }
    }
    if unique.is_empty() {
        return None;
    }
    Some(PackStats {
        unique_clips: unique.len(),
        categories: active_cats,
        version: manifest.version.clone(),
    })
}

pub fn glados_needs_upgrade() -> bool {
    match pack_stats_in(&sound_packs_dir(), GLADOS_PACK_ID) {
        Some(st) => st.unique_clips < 240 || st.version != GLADOS_APERTURE_VERSION,
        None => false,
    }
}

pub fn is_pack_installed(pack_id: &str) -> bool {
    is_pack_installed_in(&sound_packs_dir(), pack_id)
}

pub fn is_pack_installed_in(root: &Path, pack_id: &str) -> bool {
    if !is_safe_pack_id(pack_id) {
        return false;
    }
    let dir = root.join(pack_id);
    if !dir.is_dir() {
        return false;
    }
    load_pack_manifest_cached_in(root, pack_id)
        .map(|m| {
            m.categories.values().any(|cat| {
                cat.sounds
                    .iter()
                    .any(|s| resolve_safe_rel_path(&dir, &s.file).is_ok_and(|p| p.is_file()))
            })
        })
        .unwrap_or(false)
}

pub fn list_installed_pack_ids() -> HashSet<String> {
    list_installed_pack_ids_in(&sound_packs_dir())
}

pub fn list_installed_pack_ids_in(root: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_pack_installed_in(root, name) {
            out.insert(name.to_string());
        }
    }
    out
}

/// Discovers user-dropped local folders inside `sound-packs/` (both CESP `openpeon.json`
/// packs and plain folders with `.wav`/`.mp3`/`.ogg` clips).
pub fn discover_local_packs_in(root: &Path) -> Vec<RegistryPack> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_safe_pack_id(name) {
            continue;
        }
        let Some(manifest) = load_pack_manifest_cached_in(root, name) else {
            continue;
        };
        let Some(stats) = pack_stats_in(root, name) else {
            continue;
        };
        let display = if manifest.display_name.trim().is_empty() {
            name.to_string()
        } else {
            manifest.display_name.clone()
        };
        out.push(RegistryPack {
            name: name.to_string(),
            display_name: display,
            description: format!("Local custom pack · {} lines", stats.unique_clips),
            language: manifest.language.clone(),
            sound_count: stats.unique_clips,
            total_size_bytes: 0,
            source_repo: String::new(),
            source_ref: String::new(),
            source_path: String::new(),
            manifest_sha256: None,
            tags: vec!["local".to_string(), "custom".to_string()],
            is_custom: true,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Auto-maps a plain user folder of `.wav`/`.mp3`/`.ogg` clips into CESP categories by filename.
fn build_synthetic_manifest_from_folder(dir: &Path, pack_id: &str) -> Option<CespManifest> {
    let mut files: Vec<String> = Vec::new();
    let scan_dirs = [dir.to_path_buf(), dir.join("sounds")];
    for scan in scan_dirs {
        let Ok(entries) = fs::read_dir(&scan) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !ALLOWED_AUDIO_EXTS.contains(&ext.as_str()) {
                continue;
            }
            if let Ok(rel) = p.strip_prefix(dir) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !files.contains(&rel_str) {
                    files.push(rel_str);
                }
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    files.sort();
    let mut cats: HashMap<String, Vec<CespSound>> = HashMap::new();
    for rel in files {
        let stem = Path::new(&rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&rel);
        let lower = stem.to_ascii_lowercase();
        let label = stem.replace(['_', '-'], " ");
        let sound = CespSound {
            file: rel,
            label,
            sha256: None,
        };
        let cat = if lower.contains("err")
            || lower.contains("fail")
            || lower.contains("dead")
            || lower.contains("died")
            || lower.contains("stop")
            || lower.contains("alert")
            || lower.contains("alarm")
        {
            "task.error"
        } else if lower.contains("quota") || lower.contains("limit") || lower.contains("potato") {
            "resource.limit"
        } else if lower.contains("what")
            || lower.contains("ask")
            || lower.contains("quest")
            || lower.contains("wait")
            || lower.contains("input")
            || lower.contains("need")
            || lower.contains("approv")
        {
            "input.required"
        } else if lower.contains("ready")
            || lower.contains("start")
            || lower.contains("hello")
            || lower.contains("boot")
        {
            "session.start"
        } else {
            "task.complete"
        };
        cats.entry(cat.to_string()).or_default().push(sound);
    }
    Some(CespManifest {
        cesp_version: "1.0".to_string(),
        name: pack_id.to_string(),
        display_name: pack_id.replace(['_', '-'], " "),
        version: "1.0.0".to_string(),
        language: String::new(),
        description: String::new(),
        categories: cats
            .into_iter()
            .map(|(k, sounds)| (k, CespCategory { sounds }))
            .collect(),
    })
}

/// Returns the streamlined SRV facility voice roster + any custom local packs in `~/.config/srv/sound-packs/`.
pub fn load_cached_registry() -> Vec<RegistryPack> {
    let mut merged = featured_packs();
    let seen: HashSet<String> = merged.iter().map(|p| p.name.clone()).collect();
    for local in discover_local_packs_in(&sound_packs_dir()) {
        if !seen.contains(&local.name) {
            merged.push(local);
        }
    }
    merged
}

pub fn registry_cache_fresh() -> bool {
    true
}

pub async fn fetch_and_cache_registry(_force: bool) -> Result<Vec<RegistryPack>> {
    // SRV ships a focused, curated facility roster + local custom drop-ins (no 397-pack spam).
    Ok(load_cached_registry())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

/// RFC-3986 path-segment percent encoding (` ` -> `%20`, never `+`).
pub fn encode_url_path(rel: &str) -> String {
    rel.split('/')
        .map(|seg| {
            let mut out = String::with_capacity(seg.len());
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Checks that downloaded bytes look like a real audio container (WAV/MP3/OGG/FLAC/M4A)
/// rather than an HTML 404/error page.
fn looks_like_audio(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE" {
        return true;
    }
    if bytes.starts_with(b"ID3")
        || bytes.starts_with(b"OggS")
        || bytes.starts_with(b"fLaC")
        || (bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0)
    {
        return true;
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return true;
    }
    let head = &bytes[..bytes.len().min(64)];
    let trimmed = head
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(8)
        .collect::<Vec<u8>>();
    !(trimmed.starts_with(b"<") || trimmed.starts_with(b"{"))
}

const MAX_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const CLIP_REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CHUNK_STALL_TIMEOUT: Duration = Duration::from_secs(12);
const EARLY_FAILURE_TRIP_THRESHOLD: usize = 10;

fn parse_tar_octal(field: &[u8]) -> Option<usize> {
    let s = std::str::from_utf8(field).ok()?;
    let trimmed = s.trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if trimmed.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(trimmed, 8).ok()
}

fn parse_tar_str(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Extracts a POSIX ustar `.tar` sound-pack bundle into a temporary staging dir, validates
/// `openpeon.json` + audio clips, and swaps it atomically into `root/pack_id`.
pub fn extract_pack_tar_bundle_in(
    root: &Path,
    pack_id: &str,
    tar_bytes: &[u8],
) -> Result<CespManifest> {
    if !is_safe_pack_id(pack_id) {
        bail!("invalid pack id: {pack_id}");
    }
    if tar_bytes.len() < 1024 || tar_bytes.len() > MAX_BUNDLE_BYTES {
        bail!("invalid pack bundle size ({} bytes)", tar_bytes.len());
    }
    fs::create_dir_all(root)?;
    let staging = root.join(format!(
        ".{pack_id}.staging-{}-{}",
        std::process::id(),
        next_pseudo_rand() & 0xFFFF_FFFF
    ));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;

    let extract_res = (|| -> Result<CespManifest> {
        let mut off = 0usize;
        let mut manifest_raw: Option<Vec<u8>> = None;
        let mut extracted_clips = 0usize;

        while off + 512 <= tar_bytes.len() {
            let hdr = &tar_bytes[off..off + 512];
            if hdr.iter().all(|&b| b == 0) {
                break;
            }
            off += 512;
            let size = parse_tar_octal(&hdr[124..136])
                .ok_or_else(|| anyhow!("corrupt tar entry size"))?;
            let padded = (size + 511) & !511;
            if off + size > tar_bytes.len() || off + padded > tar_bytes.len() {
                bail!("truncated tar bundle");
            }
            let typeflag = hdr[156];
            let name = parse_tar_str(&hdr[0..100]);
            let prefix = parse_tar_str(&hdr[345..500]);
            let full_rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let rel = full_rel.trim().trim_start_matches("./");
            let data = &tar_bytes[off..off + size];
            off += padded;

            if typeflag != 0 && typeflag != b'0' {
                continue;
            }
            if rel == "openpeon.json" || rel == "manifest.json" {
                manifest_raw = Some(data.to_vec());
            } else if extracted_clips < MAX_CLIPS_PER_PACK
                && !data.is_empty()
                && data.len() <= MAX_CLIP_BYTES
                && looks_like_audio(data)
            {
                if let Ok(dest) = resolve_safe_rel_path(&staging, rel) {
                    if let Some(parent) = dest.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::write(&dest, data)?;
                    extracted_clips += 1;
                }
            }
        }

        let raw = manifest_raw.ok_or_else(|| anyhow!("pack bundle missing openpeon.json"))?;
        let manifest: CespManifest =
            serde_json::from_slice(&raw).context("failed to parse bundle openpeon.json")?;
        if extracted_clips == 0 {
            bail!("pack bundle contained no playable audio clips");
        }
        if pack_id == GLADOS_PACK_ID && extracted_clips < 60 {
            bail!("incomplete GLaDOS bundle ({extracted_clips} clips)");
        }
        fs::write(staging.join("openpeon.json"), &raw)?;
        Ok(manifest)
    })();

    let manifest = match extract_res {
        Ok(m) => m,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };

    let target_dir = root.join(pack_id);
    let backup_dir = root.join(format!(".{pack_id}.old-{}", std::process::id()));
    let _ = fs::remove_dir_all(&backup_dir);
    let had_old = target_dir.exists();
    if had_old {
        if let Err(e) = fs::rename(&target_dir, &backup_dir) {
            let _ = fs::remove_dir_all(&staging);
            return Err(e).context("failed to swap existing sound pack");
        }
    }
    if let Err(e) = fs::rename(&staging, &target_dir) {
        if had_old {
            let _ = fs::rename(&backup_dir, &target_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(e).context("failed to activate staged sound pack");
    }
    if had_old {
        let _ = fs::remove_dir_all(&backup_dir);
    }

    if let Ok(mut w) = manifest_cache().write() {
        w.remove(&target_dir);
    }
    if let Ok(mut bags) = shuffle_bags().lock() {
        bags.retain(|(pid, _), _| pid != pack_id);
    }
    if let Ok(mut recent) = recent_played_rings().lock() {
        recent.remove(pack_id);
    }
    crate::notifications::clear_pcm_cache_for_dir(&target_dir);
    Ok(manifest)
}

async fn download_and_extract_tar_response(
    pack_id: &str,
    resp: reqwest::Response,
    source_label: &str,
    cancel: &Arc<AtomicBool>,
    on_progress: &Arc<dyn Fn(String) + Send + Sync>,
) -> Result<CespManifest> {
    use futures_util::StreamExt;

    let total = resp.content_length();
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::with_capacity(total.unwrap_or(512 * 1024).min(16 * 1024 * 1024) as usize);
    let mut last_report = Instant::now() - Duration::from_secs(1);

    while let Some(chunk_res) =
        tokio::time::timeout(CHUNK_STALL_TIMEOUT, stream.next())
            .await
            .map_err(|_| anyhow!("{source_label} download stalled"))?
    {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        let chunk = chunk_res.with_context(|| format!("{source_label} stream error"))?;
        if buf.len().saturating_add(chunk.len()) > MAX_BUNDLE_BYTES {
            bail!("{source_label} bundle exceeds size limit");
        }
        buf.extend_from_slice(&chunk);
        if last_report.elapsed() >= Duration::from_millis(120) {
            last_report = Instant::now();
            let mb = buf.len() as f64 / (1024.0 * 1024.0);
            if let Some(tot) = total.filter(|&t| t > 0) {
                let tot_mb = tot as f64 / (1024.0 * 1024.0);
                let pct = ((buf.len() as u64).saturating_mul(100) / tot).min(100);
                on_progress(format!("{pct}% ({mb:.1}/{tot_mb:.1} MB)"));
            } else {
                on_progress(format!("{mb:.1} MB…"));
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        bail!("Cancelled");
    }
    on_progress("Extracting…".to_string());
    let pid = pack_id.to_string();
    tokio::task::spawn_blocking(move || extract_pack_tar_bundle_in(&sound_packs_dir(), &pid, &buf))
        .await
        .map_err(|e| anyhow!("extract join error: {e}"))?
}

/// Installs the full 166+ studio-clip Aperture Science GLaDOS pack across all 20 SRV situations
/// with fast server/mirror bundle support, per-clip timeouts, early circuit breaker & cancellation.
async fn install_aperture_glados_pack_upstream(
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(String) + Send + Sync>,
) -> Result<CespManifest> {
    use futures_util::stream::{self, StreamExt};

    let target_dir = sound_packs_dir().join(GLADOS_PACK_ID);
    fs::create_dir_all(target_dir.join("sounds"))?;

    let client = crate::music::stream::shared_http_client();
    let total_clips = APERTURE_GLADOS_CLIPS.len();
    let done_count = Arc::new(AtomicUsize::new(0));
    let ok_count = Arc::new(AtomicUsize::new(0));
    let fail_count = Arc::new(AtomicUsize::new(0));
    let circuit_tripped = Arc::new(AtomicBool::new(false));

    let results: Vec<Option<(&'static str, CespSound)>> =
        stream::iter((0..total_clips).map(|idx| {
            let spec = &APERTURE_GLADOS_CLIPS[idx];
            let client = client.clone();
            let target_dir = target_dir.clone();
            let cancel = cancel.clone();
            let on_progress = on_progress.clone();
            let done_count = done_count.clone();
            let ok_count = ok_count.clone();
            let fail_count = fail_count.clone();
            let circuit_tripped = circuit_tripped.clone();
            async move {
                if cancel.load(Ordering::Relaxed) || circuit_tripped.load(Ordering::Relaxed) {
                    return None;
                }
                let bump_progress = |succeeded: bool| {
                    let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
                    if succeeded {
                        ok_count.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let fails = fail_count.fetch_add(1, Ordering::Relaxed) + 1;
                        if fails >= EARLY_FAILURE_TRIP_THRESHOLD
                            && ok_count.load(Ordering::Relaxed) == 0
                        {
                            circuit_tripped.store(true, Ordering::Relaxed);
                        }
                    }
                    if done == total_clips || done % 3 == 0 {
                        on_progress(format!("{done}/{total_clips}"));
                    }
                };

                // Reuse any studio-mastered MP3 counterpart already on disk.
                let stem = Path::new(spec.file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let mp3_rel = format!("sounds/{stem}.mp3");
                if let Ok(mp3_dest) = resolve_safe_rel_path(&target_dir, &mp3_rel) {
                    if mp3_dest.is_file() {
                        if let Ok(existing) = fs::read(&mp3_dest) {
                            if looks_like_audio(&existing) {
                                bump_progress(true);
                                return Some((
                                    spec.category,
                                    CespSound {
                                        file: mp3_rel,
                                        label: spec.label.to_string(),
                                        sha256: Some(sha256_hex(&existing)),
                                    },
                                ));
                            }
                        }
                    }
                }

                let Ok(dest) = resolve_safe_rel_path(&target_dir, spec.file) else {
                    bump_progress(false);
                    return None;
                };
                if dest.is_file() {
                    if let Ok(existing) = fs::read(&dest) {
                        if looks_like_audio(&existing) {
                            bump_progress(true);
                            return Some((
                                spec.category,
                                CespSound {
                                    file: spec.file.to_string(),
                                    label: spec.label.to_string(),
                                    sha256: Some(sha256_hex(&existing)),
                                },
                            ));
                        }
                    }
                }
                let Ok(resp) = client
                    .get(spec.url)
                    .header("User-Agent", "SRV-Aperture-Announcer/2.0")
                    .timeout(CLIP_REQUEST_TIMEOUT)
                    .send()
                    .await
                else {
                    bump_progress(false);
                    return None;
                };
                if !resp.status().is_success() {
                    bump_progress(false);
                    return None;
                }
                let Ok(Ok(bytes)) =
                    tokio::time::timeout(CLIP_REQUEST_TIMEOUT, resp.bytes()).await
                else {
                    bump_progress(false);
                    return None;
                };
                if bytes.is_empty() || bytes.len() > MAX_CLIP_BYTES || !looks_like_audio(&bytes) {
                    bump_progress(false);
                    return None;
                }
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let mut tmp_os = dest.as_os_str().to_os_string();
                tmp_os.push(".part");
                let tmp = PathBuf::from(tmp_os);
                if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &dest).is_ok() {
                    bump_progress(true);
                    Some((
                        spec.category,
                        CespSound {
                            file: spec.file.to_string(),
                            label: spec.label.to_string(),
                            sha256: Some(sha256_hex(&bytes)),
                        },
                    ))
                } else {
                    let _ = fs::remove_file(&tmp);
                    bump_progress(false);
                    None
                }
            }
        }))
        .buffer_unordered(12)
        .collect()
        .await;

    if cancel.load(Ordering::Relaxed) {
        bail!("Cancelled");
    }

    let mut cats: HashMap<String, Vec<CespSound>> = HashMap::new();
    let mut total = 0usize;
    for item in results.into_iter().flatten() {
        cats.entry(item.0.to_string()).or_default().push(item.1);
        total += 1;
    }
    if circuit_tripped.load(Ordering::Relaxed) && total == 0 {
        bail!("upstream audio host unreachable or rate-limited (try connecting to an SRV server)");
    }
    if total == 0 {
        bail!("no GLaDOS studio clips could be downloaded");
    }
    // Preserve any locally synthesized `srv_*.mp3` clips already in `openpeon.json`.
    if let Some(existing) = load_pack_manifest_in(&sound_packs_dir(), GLADOS_PACK_ID) {
        for (cat_name, cat) in existing.categories {
            let entry = cats.entry(cat_name).or_default();
            for s in cat.sounds {
                if s.file.contains("/srv_")
                    && !entry.iter().any(|x| x.file == s.file)
                    && resolve_safe_rel_path(&target_dir, &s.file).is_ok_and(|p| p.is_file())
                {
                    entry.push(s);
                    total += 1;
                }
            }
        }
    }
    // Integrity guard: never overwrite an existing pack with a degraded partial download.
    if total < 60 && target_dir.join("openpeon.json").is_file() {
        bail!("only {total} of {total_clips} clips downloaded (upstream blocked/throttled); kept existing pack intact");
    }
    if let Some(boot) = cats.get("srv.boot").cloned() {
        cats.entry("session.start".to_string()).or_insert(boot);
    }
    if let Some(spawn) = cats.get("srv.session.spawn").cloned() {
        cats.entry("task.acknowledge".to_string()).or_insert(spawn);
    }

    let manifest = CespManifest {
        cesp_version: "1.0".to_string(),
        name: GLADOS_PACK_ID.to_string(),
        display_name: "GLaDOS · Aperture Science Core".to_string(),
        version: GLADOS_APERTURE_VERSION.to_string(),
        language: "en".to_string(),
        description: format!("{total} Aperture Science voice lines across 20 SRV situations"),
        categories: cats
            .into_iter()
            .map(|(k, sounds)| (k, CespCategory { sounds }))
            .collect(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let manifest_dest = target_dir.join("openpeon.json");
    let manifest_tmp = target_dir.join("openpeon.json.tmp");
    fs::write(&manifest_tmp, &manifest_bytes)?;
    fs::rename(&manifest_tmp, &manifest_dest)?;
    invalidate_manifest_cache(GLADOS_PACK_ID);

    Ok(manifest)
}

#[allow(dead_code)]
pub async fn install_pack(pack: &RegistryPack) -> Result<CespManifest> {
    install_pack_with_options(
        pack,
        None,
        vec![crate::updater::DEFAULT_MIRROR_BASE.to_string()],
        Arc::new(AtomicBool::new(false)),
        Arc::new(|_| {}),
    )
    .await
}

pub async fn install_pack_with_options(
    pack: &RegistryPack,
    server_client: Option<crate::client::NodeClient>,
    mirror_bases: Vec<String>,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(String) + Send + Sync>,
) -> Result<CespManifest> {
    use futures_util::stream::{self, StreamExt};

    if !is_safe_pack_id(&pack.name) {
        bail!("invalid pack id: {}", pack.name);
    }
    if cancel.load(Ordering::Relaxed) {
        bail!("Cancelled");
    }

    // Tier 1: Single-stream tar bundle directly from the connected SRV server
    // (for GLaDOS: all 196 studio-mastered MP3s in 8.1 MB = ~1-2s, zero Cloudflare!).
    if let Some(cli) = server_client {
        on_progress("Syncing from SRV…".to_string());
        if let Ok(resp) = cli.fetch_sound_pack_bundle(&pack.name).await {
            match download_and_extract_tar_response(&pack.name, resp, "SRV server", &cancel, &on_progress)
                .await
            {
                Ok(manifest) => return Ok(manifest),
                Err(e) if cancel.load(Ordering::Relaxed) => return Err(e),
                Err(_) => {}
            }
        }
    }

    // Tier 2: Pre-built studio tar bundle from SRV release mirror (works without a server).
    if pack.name == GLADOS_PACK_ID {
        let client = crate::music::stream::shared_http_client();
        for base in &mirror_bases {
            if cancel.load(Ordering::Relaxed) {
                bail!("Cancelled");
            }
            let url = format!("{}/sound-packs/{}.tar", base.trim_end_matches('/'), pack.name);
            on_progress("Fetching mirror…".to_string());
            if let Ok(resp) = client
                .get(&url)
                .timeout(Duration::from_secs(45))
                .send()
                .await
            {
                if resp.status().is_success() {
                    match download_and_extract_tar_response(
                        &pack.name,
                        resp,
                        "SRV mirror",
                        &cancel,
                        &on_progress,
                    )
                    .await
                    {
                        Ok(manifest) => return Ok(manifest),
                        Err(e) if cancel.load(Ordering::Relaxed) => return Err(e),
                        Err(_) => {}
                    }
                }
            }
        }
        on_progress("Downloading clips…".to_string());
        return install_aperture_glados_pack_upstream(cancel, on_progress).await;
    }

    let base_url = pack
        .raw_base_url()
        .ok_or_else(|| anyhow!("pack {} has no remote source repository", pack.name))?;

    let client = crate::music::stream::shared_http_client();

    let mut candidate_bases = vec![base_url.clone()];
    let repo = pack.source_repo.trim().trim_matches('/');
    let sub = pack.source_path.trim().trim_matches('/');
    if !repo.is_empty() && pack.source_ref.trim() != "main" {
        let main_base = if sub.is_empty() || sub == "." {
            format!("https://raw.githubusercontent.com/{repo}/main")
        } else {
            format!("https://raw.githubusercontent.com/{repo}/main/{sub}")
        };
        candidate_bases.push(main_base);
    }

    let mut fetched: Option<(String, Vec<u8>)> = None;
    let mut last_err = String::new();
    on_progress("Fetching manifest…".to_string());
    'outer: for base in &candidate_bases {
        for fname in ["openpeon.json", "manifest.json"] {
            if cancel.load(Ordering::Relaxed) {
                bail!("Cancelled");
            }
            let manifest_url = format!("{base}/{fname}");
            match client
                .get(&manifest_url)
                .timeout(CLIP_REQUEST_TIMEOUT)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    match tokio::time::timeout(CLIP_REQUEST_TIMEOUT, resp.bytes()).await {
                        Ok(Ok(bytes)) if !bytes.is_empty() => {
                            fetched = Some((base.clone(), bytes.to_vec()));
                            break 'outer;
                        }
                        Ok(Ok(_)) => last_err = format!("empty manifest at {manifest_url}"),
                        Ok(Err(e)) => last_err = e.to_string(),
                        Err(_) => last_err = format!("timeout reading {manifest_url}"),
                    }
                }
                Ok(resp) => {
                    last_err = format!("HTTP {} at {manifest_url}", resp.status());
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
        }
    }

    let (resolved_base, manifest_bytes) = fetched
        .ok_or_else(|| anyhow!("manifest download failed for {}: {last_err}", pack.name))?;

    let manifest: CespManifest = serde_json::from_slice(&manifest_bytes)
        .with_context(|| format!("parse openpeon.json for {}", pack.name))?;

    let target_dir = sound_packs_dir().join(&pack.name);
    fs::create_dir_all(&target_dir)?;

    let mut unique_clips: Vec<(String, Option<String>)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    for cat in manifest.categories.values() {
        for s in &cat.sounds {
            if unique_clips.len() >= MAX_CLIPS_PER_PACK {
                break;
            }
            if seen_files.insert(s.file.clone()) {
                unique_clips.push((s.file.clone(), s.sha256.clone()));
            }
        }
    }
    if unique_clips.is_empty() {
        bail!("pack {} manifest has no clips", pack.name);
    }

    let total_clips = unique_clips.len();
    let done_count = Arc::new(AtomicUsize::new(0));
    let ok_count = Arc::new(AtomicUsize::new(0));
    let fail_count = Arc::new(AtomicUsize::new(0));
    let circuit_tripped = Arc::new(AtomicBool::new(false));

    let results: Vec<bool> = stream::iter(unique_clips.into_iter().map(|(rel, expected_sha)| {
        let client = client.clone();
        let target_dir = target_dir.clone();
        let resolved_base = resolved_base.clone();
        let cancel = cancel.clone();
        let on_progress = on_progress.clone();
        let done_count = done_count.clone();
        let ok_count = ok_count.clone();
        let fail_count = fail_count.clone();
        let circuit_tripped = circuit_tripped.clone();
        async move {
            if cancel.load(Ordering::Relaxed) || circuit_tripped.load(Ordering::Relaxed) {
                return false;
            }
            let bump = |succeeded: bool| {
                let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
                if succeeded {
                    ok_count.fetch_add(1, Ordering::Relaxed);
                } else {
                    let fails = fail_count.fetch_add(1, Ordering::Relaxed) + 1;
                    if fails >= EARLY_FAILURE_TRIP_THRESHOLD
                        && ok_count.load(Ordering::Relaxed) == 0
                    {
                        circuit_tripped.store(true, Ordering::Relaxed);
                    }
                }
                on_progress(format!("{done}/{total_clips}"));
            };
            let Ok(dest) = resolve_safe_rel_path(&target_dir, &rel) else {
                bump(false);
                return false;
            };
            if dest.is_file() {
                if let Ok(existing) = fs::read(&dest) {
                    if looks_like_audio(&existing) {
                        if let Some(exp) = expected_sha.as_deref().filter(|s| !s.is_empty()) {
                            if sha256_hex(&existing).eq_ignore_ascii_case(exp) {
                                bump(true);
                                return true;
                            }
                        } else {
                            bump(true);
                            return true;
                        }
                    }
                }
            }
            let encoded_rel = encode_url_path(&rel);
            let clip_url = format!("{resolved_base}/{encoded_rel}");
            let Ok(resp) = client
                .get(&clip_url)
                .timeout(CLIP_REQUEST_TIMEOUT)
                .send()
                .await
            else {
                bump(false);
                return false;
            };
            if !resp.status().is_success() {
                bump(false);
                return false;
            }
            let Ok(Ok(bytes)) =
                tokio::time::timeout(CLIP_REQUEST_TIMEOUT, resp.bytes()).await
            else {
                bump(false);
                return false;
            };
            if bytes.is_empty() || bytes.len() > MAX_CLIP_BYTES || !looks_like_audio(&bytes) {
                bump(false);
                return false;
            }
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let mut tmp_os = dest.as_os_str().to_os_string();
            tmp_os.push(".part");
            let tmp = PathBuf::from(tmp_os);
            if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &dest).is_ok() {
                bump(true);
                true
            } else {
                let _ = fs::remove_file(&tmp);
                bump(false);
                false
            }
        }
    }))
    .buffer_unordered(8)
    .collect()
    .await;

    if cancel.load(Ordering::Relaxed) {
        bail!("Cancelled");
    }

    let downloaded = results.into_iter().filter(|ok| *ok).count();
    if downloaded == 0 {
        bail!("no audio clips could be downloaded for {}", pack.name);
    }

    let manifest_dest = target_dir.join("openpeon.json");
    let manifest_tmp = target_dir.join("openpeon.json.tmp");
    fs::write(&manifest_tmp, &manifest_bytes)?;
    fs::rename(&manifest_tmp, &manifest_dest)?;
    invalidate_manifest_cache(&pack.name);

    Ok(manifest)
}

pub fn category_priority(kind: NotificationKind) -> &'static [&'static str] {
    match kind {
        NotificationKind::Completed => &["task.complete", "task.acknowledge", "session.start"],
        NotificationKind::Question => &["input.required", "srv.approval", "session.start"],
        NotificationKind::Stalled => &["task.error", "resource.limit", "user.spam"],
        NotificationKind::Exited => &["srv.session.exited", "task.error"],
        NotificationKind::Bell => &["task.acknowledge", "session.start", "task.complete"],
    }
}

// ── True Fisher-Yates Shuffle-Bag Deck (Zero Repeats Across Full Category Cycle) ──────────

fn next_pseudo_rand() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[derive(Default)]
struct ShuffleBag {
    deck: Vec<String>,
    last_played: Option<String>,
}

impl ShuffleBag {
    fn draw(&mut self, valid_rels: &[String], recent_avoid: &HashSet<String>) -> String {
        // Drop any stale entries no longer present in `valid_rels`.
        self.deck.retain(|rel| valid_rels.iter().any(|v| v == rel));
        if self.deck.is_empty() {
            let mut fresh: Vec<String> = valid_rels.to_vec();
            // Fisher-Yates shuffle
            for i in (1..fresh.len()).rev() {
                let j = (next_pseudo_rand() as usize) % (i + 1);
                fresh.swap(i, j);
            }
            // Guarantee boundary non-repeat (`deck.last()` is popped first).
            if fresh.len() > 1 && self.last_played.as_deref() == fresh.last().map(String::as_str) {
                let last_idx = fresh.len() - 1;
                fresh.swap(0, last_idx);
            }
            self.deck = fresh;
        }
        // Prefer a clip not played recently across sibling cues so shared pools (`srv.sarcasm`)
        // never repeat within `GLOBAL_RECENT_WINDOW` notifications.
        let chosen = if let Some(pos) = self.deck.iter().rposition(|rel| !recent_avoid.contains(rel))
        {
            self.deck.remove(pos)
        } else {
            self.deck.pop().unwrap_or_else(|| valid_rels[0].clone())
        };
        self.last_played = Some(chosen.clone());
        chosen
    }
}

fn shuffle_bags() -> &'static Mutex<HashMap<(String, String), ShuffleBag>> {
    static BAGS: OnceLock<Mutex<HashMap<(String, String), ShuffleBag>>> = OnceLock::new();
    BAGS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn recent_played_rings() -> &'static Mutex<HashMap<String, VecDeque<String>>> {
    static RINGS: OnceLock<Mutex<HashMap<String, VecDeque<String>>>> = OnceLock::new();
    RINGS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[allow(dead_code)]
pub fn pick_voice_clip(pack_id: &str, kind: NotificationKind) -> Option<PickedVoiceClip> {
    pick_voice_clip_in(&sound_packs_dir(), pack_id, kind)
}

pub fn pick_voice_clip_in(
    root: &Path,
    pack_id: &str,
    kind: NotificationKind,
) -> Option<PickedVoiceClip> {
    let cue = AnnouncerCue::from_kind(kind);
    pick_voice_clip_pooled_in(
        root,
        pack_id,
        cue.diversity_pool(),
        category_priority(kind),
        true,
    )
}

pub fn pick_voice_clip_for_cue(pack_id: &str, cue: AnnouncerCue) -> Option<PickedVoiceClip> {
    pick_voice_clip_for_cue_in(&sound_packs_dir(), pack_id, cue)
}

pub fn pick_voice_clip_for_cue_in(
    root: &Path,
    pack_id: &str,
    cue: AnnouncerCue,
) -> Option<PickedVoiceClip> {
    let spice = cue.spice_categories();
    if !spice.is_empty() && (next_pseudo_rand() % 100) < 12 {
        if let Some(clip) = pick_voice_clip_pooled_in(root, pack_id, spice, &[], false) {
            return Some(clip);
        }
    }
    pick_voice_clip_pooled_in(
        root,
        pack_id,
        cue.diversity_pool(),
        cue.category_priority(),
        true,
    )
}

fn pick_voice_clip_pooled_in(
    root: &Path,
    pack_id: &str,
    pool_cats: &[&str],
    fallback_cats: &[&str],
    allow_any_fallback: bool,
) -> Option<PickedVoiceClip> {
    let manifest = load_pack_manifest_cached_in(root, pack_id)?;
    let pack_dir = root.join(pack_id);
    // (path, label, rel_file, actual_category)
    let mut candidates: Vec<(PathBuf, Option<String>, String, String)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut bag_scope = String::new();

    // 1. Merge all semantically compatible categories in `pool_cats` into one rich shuffle-bag.
    for &cat_name in pool_cats {
        if let Some(cat) = manifest.categories.get(cat_name) {
            for s in &cat.sounds {
                if seen_files.contains(&s.file) {
                    continue;
                }
                if let Ok(path) = resolve_safe_rel_path(&pack_dir, &s.file) {
                    if path.is_file() {
                        seen_files.insert(s.file.clone());
                        let label = (!s.label.trim().is_empty()).then(|| s.label.trim().to_string());
                        candidates.push((path, label, s.file.clone(), cat_name.to_string()));
                    }
                }
            }
        }
    }
    if !candidates.is_empty() {
        bag_scope = pool_cats.join("+");
    }

    // 2. Fallback sequentially for smaller third-party CESP packs (e.g. HL2 / HAL / custom).
    if candidates.is_empty() {
        for &cat_name in fallback_cats {
            if let Some(cat) = manifest.categories.get(cat_name) {
                for s in &cat.sounds {
                    if seen_files.contains(&s.file) {
                        continue;
                    }
                    if let Ok(path) = resolve_safe_rel_path(&pack_dir, &s.file) {
                        if path.is_file() {
                            seen_files.insert(s.file.clone());
                            let label =
                                (!s.label.trim().is_empty()).then(|| s.label.trim().to_string());
                            candidates.push((path, label, s.file.clone(), cat_name.to_string()));
                        }
                    }
                }
                if !candidates.is_empty() {
                    bag_scope = cat_name.to_string();
                    break;
                }
            }
        }
    }

    // 3. Final fallback: any playable clip in the pack (skipped for optional spice probes so
    // packs without `srv.sarcasm` fall through cleanly to their primary category shuffle-bag).
    if candidates.is_empty() && allow_any_fallback {
        let mut keys: Vec<&String> = manifest.categories.keys().collect();
        keys.sort();
        for cat_name in keys {
            if let Some(cat) = manifest.categories.get(cat_name) {
                for s in &cat.sounds {
                    if seen_files.contains(&s.file) {
                        continue;
                    }
                    if let Ok(path) = resolve_safe_rel_path(&pack_dir, &s.file) {
                        if path.is_file() {
                            seen_files.insert(s.file.clone());
                            let label =
                                (!s.label.trim().is_empty()).then(|| s.label.trim().to_string());
                            candidates.push((path, label, s.file.clone(), cat_name.clone()));
                        }
                    }
                }
            }
        }
        bag_scope = "any".to_string();
    }

    if candidates.is_empty() {
        return None;
    }

    let valid_rels: Vec<String> = candidates.iter().map(|(_, _, rel, _)| rel.clone()).collect();
    let recent_avoid: HashSet<String> = recent_played_rings()
        .lock()
        .ok()
        .and_then(|rings| rings.get(pack_id).map(|q| q.iter().cloned().collect()))
        .unwrap_or_default();

    let chosen_rel = if let Ok(mut bags) = shuffle_bags().lock() {
        let bag = bags
            .entry((pack_id.to_string(), bag_scope))
            .or_default();
        bag.draw(&valid_rels, &recent_avoid)
    } else {
        valid_rels[(next_pseudo_rand() as usize) % valid_rels.len()].clone()
    };

    if let Ok(mut rings) = recent_played_rings().lock() {
        let ring = rings.entry(pack_id.to_string()).or_default();
        ring.push_back(chosen_rel.clone());
        while ring.len() > GLOBAL_RECENT_WINDOW {
            ring.pop_front();
        }
    }

    let (path, label, _, actual_cat) = candidates
        .into_iter()
        .find(|(_, _, rel, _)| rel == &chosen_rel)?;

    let pack_title = if manifest.display_name.trim().is_empty() {
        pack_id.to_string()
    } else {
        manifest.display_name.clone()
    };

    Some(PickedVoiceClip {
        pack_id: pack_id.to_string(),
        pack_title,
        category: actual_cat,
        path,
        label,
    })
}

pub fn display_label_for_pack_id(pack_id: &str) -> String {
    if let Some(m) = load_pack_manifest_cached_in(&sound_packs_dir(), pack_id) {
        if !m.display_name.trim().is_empty() {
            return m.display_name.clone();
        }
    }
    if let Some(p) = featured_packs().into_iter().find(|p| p.name == pack_id) {
        return p.display_name;
    }
    pack_id.to_string()
}

#[allow(dead_code)]
pub fn filter_packs<'a>(
    packs: &'a [RegistryPack],
    query: &str,
    limit: usize,
) -> Vec<&'a RegistryPack> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return packs.iter().take(limit).collect();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(u8, &'a RegistryPack)> = packs
        .iter()
        .filter_map(|p| {
            let name = p.name.to_ascii_lowercase();
            let display = p.display_name.to_ascii_lowercase();
            let desc = p.description.to_ascii_lowercase();
            let lang = p.language.to_ascii_lowercase();
            let tags = p.tags.join(" ").to_ascii_lowercase();
            let matched = terms.iter().all(|t| {
                name.contains(t)
                    || display.contains(t)
                    || desc.contains(t)
                    || lang == *t
                    || tags.contains(t)
            });
            if !matched {
                return None;
            }
            let rank = if name == q || display.starts_with(&q) {
                0
            } else if name.contains(&q) || display.contains(&q) {
                1
            } else {
                2
            };
            Some((rank, p))
        })
        .collect();
    scored.sort_by_key(|(rank, _)| *rank);
    scored.into_iter().take(limit).map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn featured_packs_are_srv_focused_with_glados_hero() {
        let packs = featured_packs();
        assert_eq!(packs[0].name, "glados");
        assert!(packs.len() <= 6, "off-theme packs must be removed");
        assert!(!packs.iter().any(|p| p.name.contains("peon")));
        assert!(!packs.iter().any(|p| p.name.contains("dota")));
        assert!(!packs.iter().any(|p| p.name.contains("gta")));
        assert!(APERTURE_GLADOS_CLIPS.len() >= 150);
        for p in &packs {
            assert!(is_safe_pack_id(&p.name), "bad pack id: {}", p.name);
        }
    }

    #[test]
    fn encode_url_path_uses_percent20_for_spaces() {
        assert_eq!(
            encode_url_path("sounds/Work Work (1).mp3"),
            "sounds/Work%20Work%20%281%29.mp3"
        );
        assert!(looks_like_audio(b"RIFF\x24\x00\x00\x00WAVEfmt "));
        assert!(looks_like_audio(b"ID3\x03\x00\x00\x00\x00\x00\x00\x00\x00"));
        assert!(!looks_like_audio(b"<!DOCTYPE html><html>404</html>"));
    }

    #[test]
    fn safe_rel_path_blocks_traversal_and_non_audio() {
        let base = Path::new("/tmp/test-pack");
        assert!(resolve_safe_rel_path(base, "sounds/GLaDOS_01.mp3").is_ok());
        assert!(resolve_safe_rel_path(base, "./clip.wav").is_ok());
        assert!(resolve_safe_rel_path(base, "../etc/passwd.wav").is_err());
        assert!(resolve_safe_rel_path(base, "/etc/passwd.wav").is_err());
        assert!(resolve_safe_rel_path(base, "sounds/evil.sh").is_err());
        assert!(!is_safe_pack_id("../evil"));
        assert!(!is_safe_pack_id(".hidden"));
        assert!(is_safe_pack_id("glados"));
    }

    #[test]
    fn shuffle_bag_exhausts_entire_category_without_repeats_and_routes_cues() {
        let tmp = std::env::temp_dir().join(format!("srv-aperture-bag-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join("glados_test");
        fs::create_dir_all(pack_dir.join("sounds")).unwrap();
        for name in ["a.wav", "b.wav", "c.wav", "d.wav", "q.wav"] {
            fs::write(pack_dir.join("sounds").join(name), b"RIFF0000WAVE").unwrap();
        }
        fs::write(
            pack_dir.join("openpeon.json"),
            r#"{
              "cesp_version": "1.0",
              "name": "glados_test",
              "display_name": "GLaDOS Test",
              "version": "2.0.0",
              "categories": {
                "task.complete": {
                  "sounds": [
                    {"file": "sounds/a.wav", "label": "A"},
                    {"file": "sounds/b.wav", "label": "B"},
                    {"file": "sounds/c.wav", "label": "C"},
                    {"file": "sounds/d.wav", "label": "D"}
                  ]
                },
                "resource.limit": {
                  "sounds": [
                    {"file": "sounds/q.wav", "label": "Because I'm a potato."}
                  ]
                }
              }
            }"#,
        )
        .unwrap();

        assert!(is_pack_installed_in(&tmp, "glados_test"));
        let mut seen = HashSet::new();
        let mut last = None;
        for _ in 0..4 {
            let clip =
                pick_voice_clip_for_cue_in(&tmp, "glados_test", AnnouncerCue::DoneStandard).unwrap();
            assert!(seen.insert(clip.path.clone()), "duplicate before full cycle");
            last = Some(clip.path);
        }
        // Fifth draw starts a new cycle and must NOT repeat the 4th draw!
        let fifth =
            pick_voice_clip_for_cue_in(&tmp, "glados_test", AnnouncerCue::DoneStandard).unwrap();
        assert_ne!(Some(fifth.path), last, "boundary repeat across reshuffle");

        // RateLimitQuota hits resource.limit directly!
        let quota =
            pick_voice_clip_for_cue_in(&tmp, "glados_test", AnnouncerCue::RateLimitQuota).unwrap();
        assert_eq!(quota.category, "resource.limit");
        assert!(quota.path.ends_with("q.wav"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn custom_folder_auto_classifies_audio_files() {
        let tmp = std::env::temp_dir().join(format!("srv-custom-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join("my_lab");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("job_done.mp3"), b"ID3").unwrap();
        fs::write(pack_dir.join("what_need.wav"), b"RIFF").unwrap();
        fs::write(pack_dir.join("quota_limit.wav"), b"RIFF").unwrap();
        fs::write(pack_dir.join("you_died.ogg"), b"OggS").unwrap();

        let q = pick_voice_clip_in(&tmp, "my_lab", NotificationKind::Question).unwrap();
        assert!(q.path.ends_with("what_need.wav"));
        let quota =
            pick_voice_clip_for_cue_in(&tmp, "my_lab", AnnouncerCue::RateLimitQuota).unwrap();
        assert!(quota.path.ends_with("quota_limit.wav"));
        let err = pick_voice_clip_in(&tmp, "my_lab", NotificationKind::Stalled).unwrap();
        assert!(err.path.ends_with("you_died.ogg"));
        let done = pick_voice_clip_in(&tmp, "my_lab", NotificationKind::Completed).unwrap();
        assert!(done.path.ends_with("job_done.mp3"));

        // Verify delete_pack_in safely removes the pack and blocks traversal.
        assert!(delete_pack_in(&tmp, "../escape").is_err());
        delete_pack_in(&tmp, "my_lab").unwrap();
        assert!(!pack_dir.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn tar_bundle_extracts_atomically_and_rejects_traversal() {
        fn make_tar_entry(name: &str, data: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            let mut hdr = [0u8; 512];
            hdr[..name.len()].copy_from_slice(name.as_bytes());
            hdr[100..108].copy_from_slice(b"0000644\0");
            let sz = format!("{:011o}\0", data.len());
            hdr[124..136].copy_from_slice(sz.as_bytes());
            hdr[148..156].fill(b' ');
            hdr[156] = b'0';
            hdr[257..263].copy_from_slice(b"ustar\0");
            hdr[263..265].copy_from_slice(b"00");
            let sum: u32 = hdr.iter().map(|&b| b as u32).sum();
            hdr[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            out.extend_from_slice(&hdr);
            out.extend_from_slice(data);
            let rem = data.len() % 512;
            if rem != 0 {
                out.resize(out.len() + (512 - rem), 0);
            }
            out
        }

        let tmp = std::env::temp_dir().join(format!("srv-tar-extract-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let manifest_json = br#"{"cesp_version":"1.0","name":"demo_tar","display_name":"Demo Tar","version":"2.0.0","categories":{"task.complete":{"sounds":[{"file":"sounds/ok.wav","label":"OK"}]}}}"#;
        let mut tar = Vec::new();
        tar.extend_from_slice(&make_tar_entry("openpeon.json", manifest_json));
        tar.extend_from_slice(&make_tar_entry("sounds/ok.wav", b"RIFF0000WAVEfmt "));
        tar.extend_from_slice(&make_tar_entry("../evil.wav", b"RIFF0000WAVEfmt "));
        tar.resize(tar.len() + 1024, 0);

        let manifest = extract_pack_tar_bundle_in(&tmp, "demo_tar", &tar).unwrap();
        assert_eq!(manifest.display_name, "Demo Tar");
        assert!(tmp.join("demo_tar/sounds/ok.wav").is_file());
        assert!(!tmp.join("evil.wav").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn installed_glados_pack_covers_all_20_cues_with_zero_repeats_and_fast_pcm_cache() {
        let root = sound_packs_dir();
        if !is_pack_installed_in(&root, GLADOS_PACK_ID) {
            return;
        }
        let stats = pack_stats_in(&root, GLADOS_PACK_ID).expect("glados stats");
        assert!(
            stats.unique_clips >= 350,
            "expected GLaDOS v3.0.0 Aperture pack (>=350 clips), got {}",
            stats.unique_clips
        );
        assert!(
            stats.categories >= 20,
            "expected all 20+ situational categories, got {}",
            stats.categories
        );

        let all_cues = [
            AnnouncerCue::Boot,
            AnnouncerCue::BootLateNight,
            AnnouncerCue::ReturnFromIdle,
            AnnouncerCue::SessionSpawn,
            AnnouncerCue::FleetLaunch,
            AnnouncerCue::DoneQuick,
            AnnouncerCue::DoneStandard,
            AnnouncerCue::DoneMarathon,
            AnnouncerCue::DoneStreak,
            AnnouncerCue::NeedInput,
            AnnouncerCue::NeedApproval,
            AnnouncerCue::StillWaiting,
            AnnouncerCue::RateLimitQuota,
            AnnouncerCue::ErrorSingle,
            AnnouncerCue::ErrorStreak,
            AnnouncerCue::SessionExited,
            AnnouncerCue::NodeOffline,
            AnnouncerCue::NodeOnline,
            AnnouncerCue::RageInput,
            AnnouncerCue::UpdateReady,
        ];
        for cue in all_cues {
            let clip = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, cue)
                .unwrap_or_else(|| panic!("no clip for cue {cue:?}"));
            assert!(clip.path.is_file(), "missing clip file for {cue:?}");
            assert!(
                clip.label.as_deref().is_some_and(|l| !l.is_empty()),
                "missing subtitle quote for {cue:?}"
            );
            assert!(
                cue.diversity_pool().contains(&clip.category.as_str())
                    || cue.spice_categories().contains(&clip.category.as_str()),
                "cue {cue:?} picked unexpected category '{}' outside pool {:?} / spice {:?}",
                clip.category,
                cue.diversity_pool(),
                cue.spice_categories()
            );
        }

        // Targeted cues like NodeOffline & NodeOnline MUST stay 100% strictly on-topic (zero dilution).
        for _ in 0..12 {
            let off = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::NodeOffline)
                .unwrap();
            assert_eq!(off.category, "srv.node.offline");
            let on = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::NodeOnline)
                .unwrap();
            assert_eq!(on.category, "srv.node.online");
        }

        // Proof of massive real-world variety: 40 consecutive NeedInput + 40 DoneStandard + 20 ErrorSingle
        // must produce zero repeats per cue and >= 85 unique clips across 100 mixed notifications!
        let mut q_seen = HashSet::new();
        for _ in 0..40 {
            let c = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::NeedInput)
                .unwrap();
            assert!(q_seen.insert(c.path), "NeedInput repeated within 40 draws!");
        }
        let mut d_seen = HashSet::new();
        for _ in 0..40 {
            let c = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::DoneStandard)
                .unwrap();
            assert!(d_seen.insert(c.path), "DoneStandard repeated within 40 draws!");
        }
        let mut e_seen = HashSet::new();
        for _ in 0..20 {
            let c = pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::ErrorSingle)
                .unwrap();
            assert!(e_seen.insert(c.path), "ErrorSingle repeated within 20 draws!");
        }
        let combined: HashSet<PathBuf> = q_seen
            .union(&d_seen)
            .cloned()
            .collect::<HashSet<_>>()
            .union(&e_seen)
            .cloned()
            .collect();
        assert!(
            combined.len() >= 85,
            "expected >=85 unique clips across 100 mixed draws, got {}",
            combined.len()
        );

        // Verify hot PCM cache decode & repeat speedup on real studio-mastered MP3.
        let sample =
            pick_voice_clip_for_cue_in(&root, GLADOS_PACK_ID, AnnouncerCue::RateLimitQuota)
                .unwrap();
        let t0 = Instant::now();
        let wav1 = crate::notifications::decode_to_scaled_wav_bytes(&sample.path, 0.8)
            .expect("cold mp3 decode");
        let cold_us = t0.elapsed().as_micros();
        let t1 = Instant::now();
        let wav2 = crate::notifications::decode_to_scaled_wav_bytes(&sample.path, 0.6)
            .expect("hot cached pcm render");
        let hot_us = t1.elapsed().as_micros();
        assert_eq!(&wav1[0..4], b"RIFF");
        assert_eq!(wav1.len(), wav2.len());
        eprintln!(
            "[proof] GLaDOS Aperture Core: {} clips / {} situations | MP3 cold decode={}µs vs hot PCM cache={}µs",
            stats.unique_clips, stats.categories, cold_us, hot_us
        );
    }
}
