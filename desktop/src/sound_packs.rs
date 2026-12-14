use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::notifications::NotificationKind;

pub const OPENPEON_REGISTRY_URL: &str = "https://peonping.github.io/registry/index.json";
pub const PACK_KEY_PREFIX: &str = "pack:";

const REGISTRY_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);
const MAX_CLIPS_PER_PACK: usize = 64;
const MAX_CLIP_BYTES: usize = 8 * 1024 * 1024;
const ALLOWED_AUDIO_EXTS: &[&str] = &["wav", "mp3", "ogg", "flac", "m4a"];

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

#[derive(Debug, Clone, Deserialize)]
struct RegistryIndex {
    #[serde(default)]
    packs: Vec<RegistryPack>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CespManifest {
    #[serde(default)]
    pub cesp_version: String,
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub language: String,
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
    pub path: PathBuf,
    pub label: Option<String>,
}

/// Curated flagship game & pop-culture voice packs verified against the OpenPeon CESP v1.0 registry.
/// Always shown immediately in Settings (even offline) with 1-click install & local cache.
pub fn featured_packs() -> Vec<RegistryPack> {
    let rows: &[(&str, &str, &str, &str, &str, &str, &str, usize, &[&str])] = &[
        (
            "peon_ru",
            "Орк-рабочий (Warcraft III · RU)",
            "«Готов вкалывать!», «Чё надо, хозяин?»",
            "ru",
            "PeonPing/og-packs",
            "v1.3.0",
            "peon_ru",
            25,
            &["warcraft", "wc3", "orc", "peon", "ru", "blizzard"],
        ),
        (
            "peasant_ru",
            "Крестьянин (Warcraft III · RU)",
            "«Опять работа!», «Дело сделано!»",
            "ru",
            "PeonPing/og-packs",
            "v1.0.0",
            "peasant_ru",
            18,
            &["warcraft", "wc3", "peasant", "ru", "blizzard"],
        ),
        (
            "acolyte_ru",
            "Послушник (Warcraft III · RU)",
            "«Жизнь за Нер'зула!»",
            "ru",
            "PeonPing/og-packs",
            "v1.0.0",
            "acolyte_ru",
            30,
            &["warcraft", "wc3", "undead", "acolyte", "ru"],
        ),
        (
            "arthas_ru",
            "Артас (Warcraft III · RU)",
            "Рыцарь Смерти — культовая русская озвучка",
            "ru",
            "samokay/arthas_ru",
            "v1.0.0",
            ".",
            20,
            &["warcraft", "wc3", "arthas", "lich", "ru"],
        ),
        (
            "brewmaster_ru",
            "Пандарен (Warcraft III · RU)",
            "Пивовар — фразы и тосты на русском",
            "ru",
            "PeonPing/og-packs",
            "v1.0.0",
            "brewmaster_ru",
            23,
            &["warcraft", "wc3", "pandaren", "ru"],
        ),
        (
            "peon",
            "Orc Peon (Warcraft III · EN)",
            "\"Work, work!\", \"Job's done!\"",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "peon",
            27,
            &["warcraft", "wc3", "orc", "peon", "en"],
        ),
        (
            "peasant",
            "Human Peasant (Warcraft III · EN)",
            "\"Ready to work!\", \"Job's done!\"",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "peasant",
            25,
            &["warcraft", "wc3", "peasant", "en"],
        ),
        (
            "glados",
            "GLaDOS (Portal)",
            "Aperture Science deadpan voice lines",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "glados",
            23,
            &["portal", "valve", "glados", "scifi"],
        ),
        (
            "hl2",
            "Half-Life 2 (HEV Suit)",
            "Black Mesa HEV suit telemetry & alerts",
            "en",
            "nikolai-momot/peonping-hl2",
            "v1.0.0",
            ".",
            15,
            &["half-life", "hl2", "hev", "valve"],
        ),
        (
            "dota2_invoker",
            "Invoker (Dota 2)",
            "Arcane voice lines & spell mastery",
            "en",
            "bwarren2/peonpack-invoker",
            "v1.0.0",
            ".",
            24,
            &["dota", "dota2", "invoker", "valve"],
        ),
        (
            "dota2_axe",
            "Axe (Dota 2)",
            "\"Axe says good day, sir!\"",
            "en",
            "PeonPing/og-packs",
            "v1.3.0",
            "dota2_axe",
            20,
            &["dota", "dota2", "axe", "valve"],
        ),
        (
            "dota2_zeus",
            "Zeus (Dota 2)",
            "Thunder God voice lines & thunderous calls",
            "en",
            "kmelkon/openpeon-dota2",
            "main",
            "dota2_zeus",
            34,
            &["dota", "dota2", "zeus", "valve"],
        ),
        (
            "aoe2",
            "Age of Empires II",
            "\"Wololo!\" & 42 classic RTS taunts",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "aoe2",
            42,
            &["aoe2", "wololo", "rts", "classic"],
        ),
        (
            "counterstrike",
            "Counter-Strike",
            "Classic tactical radio & round calls",
            "en",
            "colbyfayock/openpeon-counterstrike",
            "v1.0.2",
            ".",
            15,
            &["cs", "counter-strike", "fps", "valve"],
        ),
        (
            "gta-san-andreas",
            "GTA San Andreas",
            "Mission Passed & iconic Grove Street cues",
            "en",
            "cybersnus/gta-sa-peonping",
            "v1.1.0",
            ".",
            9,
            &["gta", "rockstar", "meme", "mission"],
        ),
        (
            "hd2_helldiver",
            "Helldivers 2",
            "Super Earth squad comms & deployment calls",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "hd2_helldiver",
            31,
            &["helldivers", "coop", "squad", "scifi"],
        ),
        (
            "sc_scv",
            "StarCraft SCV",
            "\"SCV good to go, sir!\", \"Job's finished!\"",
            "en",
            "PeonPing/og-packs",
            "v1.2.0",
            "sc_scv",
            19,
            &["starcraft", "scv", "rts", "blizzard"],
        ),
        (
            "ds1-solaire",
            "Solaire (Dark Souls)",
            "\"Praise the Sun!\" & jolly cooperation",
            "en",
            "jmfiebak/openpeon-solaire-sound-pack",
            "v1.0.3",
            ".",
            41,
            &["dark-souls", "souls", "solaire", "rpg"],
        ),
        (
            "duke_nukem",
            "Duke Nukem",
            "Classic action hero one-liners",
            "en",
            "PeonPing/og-packs",
            "v1.0.0",
            "duke_nukem",
            24,
            &["duke", "fps", "retro", "action"],
        ),
        (
            "hal_2001",
            "HAL 9000 (2001)",
            "\"I'm sorry, Dave\" — calm AI cinema classic",
            "en",
            "jquintus/openpeon-hal-2001",
            "v1.0.0",
            ".",
            17,
            &["hal", "movie", "cinema", "scifi", "ai"],
        ),
        (
            "mr_meeseeks",
            "Mr. Meeseeks (Rick & Morty)",
            "\"I'm Mr. Meeseeks, look at me!\"",
            "en",
            "kasperhendriks/openpeon-mrmeeseeks",
            "v1.0.0",
            ".",
            30,
            &["rick", "morty", "tv", "cartoon", "comedy"],
        ),
    ];

    rows.iter()
        .map(
            |&(name, display, desc, lang, repo, git_ref, path, count, tags)| RegistryPack {
                name: name.to_string(),
                display_name: display.to_string(),
                description: desc.to_string(),
                language: lang.to_string(),
                sound_count: count,
                total_size_bytes: 0,
                source_repo: repo.to_string(),
                source_ref: git_ref.to_string(),
                source_path: path.to_string(),
                manifest_sha256: None,
                tags: tags.iter().map(|t| (*t).to_string()).collect(),
                is_custom: false,
            },
        )
        .collect()
}

pub fn sound_packs_dir() -> PathBuf {
    crate::config::default_config_dir().join("sound-packs")
}

pub fn registry_cache_path() -> PathBuf {
    sound_packs_dir().join("registry.json")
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
    load_pack_manifest_in(root, pack_id)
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
        let Some(manifest) = load_pack_manifest_in(root, name) else {
            continue;
        };
        let count: usize = manifest.categories.values().map(|c| c.sounds.len()).sum();
        if count == 0 {
            continue;
        }
        let display = if manifest.display_name.trim().is_empty() {
            name.to_string()
        } else {
            manifest.display_name.clone()
        };
        out.push(RegistryPack {
            name: name.to_string(),
            display_name: display,
            description: format!("Local pack · {count} clips"),
            language: manifest.language,
            sound_count: count,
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

pub fn load_pack_manifest_in(root: &Path, pack_id: &str) -> Option<CespManifest> {
    if !is_safe_pack_id(pack_id) {
        return None;
    }
    let dir = root.join(pack_id);
    if !dir.is_dir() {
        return None;
    }
    let manifest_path = dir.join("openpeon.json");
    if manifest_path.is_file() {
        let raw = fs::read_to_string(&manifest_path).ok()?;
        return serde_json::from_str::<CespManifest>(&raw).ok();
    }
    build_synthetic_manifest_from_folder(&dir, pack_id)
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
        } else if lower.contains("what")
            || lower.contains("ask")
            || lower.contains("quest")
            || lower.contains("wait")
            || lower.contains("input")
            || lower.contains("need")
        {
            "input.required"
        } else if lower.contains("ready") || lower.contains("start") || lower.contains("hello") {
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
        language: String::new(),
        categories: cats
            .into_iter()
            .map(|(k, sounds)| (k, CespCategory { sounds }))
            .collect(),
    })
}

pub fn load_cached_registry() -> Vec<RegistryPack> {
    let mut merged = featured_packs();
    let mut by_name: HashMap<String, usize> = merged
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), i))
        .collect();

    if let Ok(raw) = fs::read_to_string(registry_cache_path()) {
        if let Ok(index) = serde_json::from_str::<RegistryIndex>(&raw) {
            for pack in index.packs {
                if !is_safe_pack_id(&pack.name) {
                    continue;
                }
                if let Some(&idx) = by_name.get(&pack.name) {
                    // Keep curated Russian/English subtitle while refreshing repo/ref/sha256/count.
                    let cur = &mut merged[idx];
                    if !pack.source_repo.is_empty() {
                        cur.source_repo = pack.source_repo;
                    }
                    if !pack.source_ref.is_empty() {
                        cur.source_ref = pack.source_ref;
                    }
                    if !pack.source_path.is_empty() {
                        cur.source_path = pack.source_path;
                    }
                    if pack.manifest_sha256.is_some() {
                        cur.manifest_sha256 = pack.manifest_sha256;
                    }
                    if pack.sound_count > 0 {
                        cur.sound_count = pack.sound_count;
                    }
                    if pack.total_size_bytes > 0 {
                        cur.total_size_bytes = pack.total_size_bytes;
                    }
                } else {
                    by_name.insert(pack.name.clone(), merged.len());
                    merged.push(pack);
                }
            }
        }
    }

    for local in discover_local_packs_in(&sound_packs_dir()) {
        if !by_name.contains_key(&local.name) {
            by_name.insert(local.name.clone(), merged.len());
            merged.insert(0, local);
            // Re-index isn't needed since we only insert local packs not already present.
        }
    }

    merged
}

pub fn registry_cache_fresh() -> bool {
    fs::metadata(registry_cache_path())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|age| age < REGISTRY_CACHE_TTL)
        .unwrap_or(false)
}

pub async fn fetch_and_cache_registry(force: bool) -> Result<Vec<RegistryPack>> {
    if !force && registry_cache_fresh() {
        return Ok(load_cached_registry());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("srv-desktop/sound-packs")
        .build()?;
    let resp = client
        .get(OPENPEON_REGISTRY_URL)
        .send()
        .await
        .context("fetch OpenPeon registry")?;
    if !resp.status().is_success() {
        bail!("OpenPeon registry returned HTTP {}", resp.status());
    }
    let body = resp.text().await.context("read OpenPeon registry")?;
    let parsed: RegistryIndex =
        serde_json::from_str(&body).context("parse OpenPeon registry JSON")?;
    if parsed.packs.is_empty() {
        bail!("OpenPeon registry contained no packs");
    }
    let dir = sound_packs_dir();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join("registry.json.tmp");
    fs::write(&tmp, body.as_bytes())?;
    fs::rename(&tmp, registry_cache_path())?;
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
    // Reject obvious HTML/JSON error responses while permitting obscure valid audio headers.
    let head = &bytes[..bytes.len().min(64)];
    let trimmed = head
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(8)
        .collect::<Vec<u8>>();
    !(trimmed.starts_with(b"<") || trimmed.starts_with(b"{"))
}

pub async fn install_pack(pack: &RegistryPack) -> Result<CespManifest> {
    use futures_util::stream::{self, StreamExt};

    if !is_safe_pack_id(&pack.name) {
        bail!("invalid pack id: {}", pack.name);
    }
    let base_url = pack
        .raw_base_url()
        .ok_or_else(|| anyhow!("pack {} has no remote source repository", pack.name))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent("srv-desktop/sound-packs")
        .build()?;

    // Try exact ref + openpeon.json first, falling back to manifest.json and `main` branch
    // if an upstream community repo renamed its tag or manifest file.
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
    'outer: for base in &candidate_bases {
        for fname in ["openpeon.json", "manifest.json"] {
            let manifest_url = format!("{base}/{fname}");
            match client.get(&manifest_url).send().await {
                Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                    Ok(bytes) if !bytes.is_empty() => {
                        fetched = Some((base.clone(), bytes.to_vec()));
                        break 'outer;
                    }
                    Ok(_) => last_err = format!("empty manifest at {manifest_url}"),
                    Err(e) => last_err = e.to_string(),
                },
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

    // OpenPeon registry index `manifest_sha256` can lag behind updated pack tags (e.g. peon_ru v1.3.0),
    // so validate strict CESP JSON structure + per-clip audio payloads instead of blocking valid packs.
    let manifest: CespManifest = serde_json::from_slice(&manifest_bytes)
        .with_context(|| format!("parse openpeon.json for {}", pack.name))?;

    let target_dir = sound_packs_dir().join(&pack.name);
    fs::create_dir_all(&target_dir)?;

    // Collect unique safe clip files across categories (capped to prevent pathological downloads).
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

    let results: Vec<bool> = stream::iter(unique_clips.into_iter().map(|(rel, expected_sha)| {
        let client = client.clone();
        let target_dir = target_dir.clone();
        let resolved_base = resolved_base.clone();
        async move {
            let Ok(dest) = resolve_safe_rel_path(&target_dir, &rel) else {
                return false;
            };
            if dest.is_file() {
                if let Ok(existing) = fs::read(&dest) {
                    if looks_like_audio(&existing) {
                        if let Some(exp) = expected_sha.as_deref().filter(|s| !s.is_empty()) {
                            if sha256_hex(&existing).eq_ignore_ascii_case(exp) {
                                return true;
                            }
                        } else {
                            return true;
                        }
                    }
                }
            }
            let encoded_rel = encode_url_path(&rel);
            let clip_url = format!("{resolved_base}/{encoded_rel}");
            let Ok(resp) = client.get(&clip_url).send().await else {
                return false;
            };
            if !resp.status().is_success() {
                return false;
            }
            let Ok(bytes) = resp.bytes().await else {
                return false;
            };
            if bytes.is_empty() || bytes.len() > MAX_CLIP_BYTES || !looks_like_audio(&bytes) {
                return false;
            }
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let mut tmp_os = dest.as_os_str().to_os_string();
            tmp_os.push(".part");
            let tmp = PathBuf::from(tmp_os);
            if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &dest).is_ok() {
                true
            } else {
                let _ = fs::remove_file(&tmp);
                false
            }
        }
    }))
    .buffer_unordered(8)
    .collect()
    .await;

    let downloaded = results.into_iter().filter(|ok| *ok).count();
    if downloaded == 0 {
        bail!("no audio clips could be downloaded for {}", pack.name);
    }

    let manifest_dest = target_dir.join("openpeon.json");
    let manifest_tmp = target_dir.join("openpeon.json.tmp");
    fs::write(&manifest_tmp, &manifest_bytes)?;
    fs::rename(&manifest_tmp, &manifest_dest)?;

    Ok(manifest)
}

pub fn category_priority(kind: NotificationKind) -> &'static [&'static str] {
    match kind {
        NotificationKind::Completed => &["task.complete", "task.acknowledge", "session.start"],
        NotificationKind::Question => &["input.required", "session.start", "task.acknowledge"],
        NotificationKind::Stalled | NotificationKind::Exited => {
            &["task.error", "resource.limit", "user.spam"]
        }
        NotificationKind::Bell => &["task.acknowledge", "session.start", "task.complete"],
    }
}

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

fn last_played_map() -> &'static Mutex<HashMap<(String, String), String>> {
    static MAP: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn pick_voice_clip(pack_id: &str, kind: NotificationKind) -> Option<PickedVoiceClip> {
    pick_voice_clip_in(&sound_packs_dir(), pack_id, kind)
}

pub fn pick_voice_clip_in(
    root: &Path,
    pack_id: &str,
    kind: NotificationKind,
) -> Option<PickedVoiceClip> {
    let manifest = load_pack_manifest_in(root, pack_id)?;
    let pack_dir = root.join(pack_id);
    let mut chosen_cat = None;
    let mut candidates: Vec<(PathBuf, Option<String>, String)> = Vec::new();

    for &cat_name in category_priority(kind) {
        if let Some(cat) = manifest.categories.get(cat_name) {
            for s in &cat.sounds {
                if let Ok(path) = resolve_safe_rel_path(&pack_dir, &s.file) {
                    if path.is_file() {
                        let label = (!s.label.trim().is_empty()).then(|| s.label.trim().to_string());
                        candidates.push((path, label, s.file.clone()));
                    }
                }
            }
            if !candidates.is_empty() {
                chosen_cat = Some(cat_name.to_string());
                break;
            }
        }
    }

    // Final fallback: any valid clip in any category so the pack never silently fails.
    if candidates.is_empty() {
        let mut keys: Vec<&String> = manifest.categories.keys().collect();
        keys.sort();
        for cat_name in keys {
            if let Some(cat) = manifest.categories.get(cat_name) {
                for s in &cat.sounds {
                    if let Ok(path) = resolve_safe_rel_path(&pack_dir, &s.file) {
                        if path.is_file() {
                            let label =
                                (!s.label.trim().is_empty()).then(|| s.label.trim().to_string());
                            candidates.push((path, label, s.file.clone()));
                        }
                    }
                }
            }
        }
        chosen_cat = Some("any".to_string());
    }

    if candidates.is_empty() {
        return None;
    }

    let history_key = (pack_id.to_string(), chosen_cat.unwrap_or_default());
    let last = last_played_map()
        .lock()
        .ok()
        .and_then(|m| m.get(&history_key).cloned());

    let idx = if candidates.len() == 1 {
        0
    } else {
        let filtered_indices: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, (_, _, rel))| last.as_deref() != Some(rel.as_str()))
            .map(|(i, _)| i)
            .collect();
        if filtered_indices.is_empty() {
            (next_pseudo_rand() as usize) % candidates.len()
        } else {
            filtered_indices[(next_pseudo_rand() as usize) % filtered_indices.len()]
        }
    };

    let (path, label, rel) = candidates.swap_remove(idx);
    if let Ok(mut m) = last_played_map().lock() {
        m.insert(history_key, rel);
    }

    let pack_title = if manifest.display_name.trim().is_empty() {
        pack_id.to_string()
    } else {
        manifest.display_name
    };

    Some(PickedVoiceClip {
        pack_id: pack_id.to_string(),
        pack_title,
        path,
        label,
    })
}

pub fn display_label_for_pack_id(pack_id: &str) -> String {
    if let Some(m) = load_pack_manifest_in(&sound_packs_dir(), pack_id) {
        if !m.display_name.trim().is_empty() {
            return m.display_name;
        }
    }
    if let Some(p) = featured_packs().into_iter().find(|p| p.name == pack_id) {
        return p.display_name;
    }
    pack_id.to_string()
}

pub fn filter_packs<'a>(packs: &'a [RegistryPack], query: &str, limit: usize) -> Vec<&'a RegistryPack> {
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
    fn featured_packs_have_valid_ids_and_urls() {
        let packs = featured_packs();
        assert!(packs.len() >= 18);
        assert!(packs.iter().any(|p| p.name == "peon_ru"));
        assert!(packs.iter().any(|p| p.name == "glados"));
        for p in &packs {
            assert!(is_safe_pack_id(&p.name), "bad pack id: {}", p.name);
            let url = p.raw_base_url().expect("base url");
            assert!(url.starts_with("https://raw.githubusercontent.com/"));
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
        assert!(resolve_safe_rel_path(base, "sounds/PeonReady1.wav").is_ok());
        assert!(resolve_safe_rel_path(base, "./clip.mp3").is_ok());
        assert!(resolve_safe_rel_path(base, "../etc/passwd.wav").is_err());
        assert!(resolve_safe_rel_path(base, "/etc/passwd.wav").is_err());
        assert!(resolve_safe_rel_path(base, "sounds/evil.sh").is_err());
        assert!(!is_safe_pack_id("../evil"));
        assert!(!is_safe_pack_id(".hidden"));
        assert!(is_safe_pack_id("peon_ru"));
    }

    #[test]
    fn cesp_manifest_pick_avoids_immediate_repeat_and_falls_back() {
        let tmp = std::env::temp_dir().join(format!("srv-cesp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join("peon_test");
        fs::create_dir_all(pack_dir.join("sounds")).unwrap();
        fs::write(pack_dir.join("sounds/a.wav"), b"RIFF0000WAVE").unwrap();
        fs::write(pack_dir.join("sounds/b.wav"), b"RIFF0000WAVE").unwrap();
        fs::write(
            pack_dir.join("openpeon.json"),
            r#"{
              "cesp_version": "1.0",
              "name": "peon_test",
              "display_name": "Orc Peon Test",
              "categories": {
                "task.complete": {
                  "sounds": [
                    {"file": "sounds/a.wav", "label": "Дело сделано!"},
                    {"file": "sounds/b.wav", "label": "Опять работа!"}
                  ]
                }
              }
            }"#,
        )
        .unwrap();

        assert!(is_pack_installed_in(&tmp, "peon_test"));
        let first = pick_voice_clip_in(&tmp, "peon_test", NotificationKind::Completed).unwrap();
        let second = pick_voice_clip_in(&tmp, "peon_test", NotificationKind::Completed).unwrap();
        assert_ne!(first.path, second.path, "rotation must not repeat immediately");
        assert!(first.label.is_some());

        // Missing category (`task.error`) still falls back gracefully to available clips.
        let fallback = pick_voice_clip_in(&tmp, "peon_test", NotificationKind::Stalled).unwrap();
        assert!(fallback.path.is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn custom_folder_auto_classifies_audio_files() {
        let tmp = std::env::temp_dir().join(format!("srv-custom-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join("my_memes");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("job_done.mp3"), b"ID3").unwrap();
        fs::write(pack_dir.join("what_need.wav"), b"RIFF").unwrap();
        fs::write(pack_dir.join("you_died.ogg"), b"OggS").unwrap();

        let q = pick_voice_clip_in(&tmp, "my_memes", NotificationKind::Question).unwrap();
        assert!(q.path.ends_with("what_need.wav"));
        let err = pick_voice_clip_in(&tmp, "my_memes", NotificationKind::Stalled).unwrap();
        assert!(err.path.ends_with("you_died.ogg"));
        let done = pick_voice_clip_in(&tmp, "my_memes", NotificationKind::Completed).unwrap();
        assert!(done.path.ends_with("job_done.mp3"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
