//! SRV Facility Sound Packs Catalog & CSP-Safe Audio Streaming (`/api/sound-packs/*`).
//!
//! Streamlined to SRV's industrial / sci-fi lab aesthetic:
//! - Hero flagship: GLaDOS · Aperture Science Core (196 studio-mastered lines across 20 situations)
//! - Facility roster: Half-Life 2 HEV Suit, HAL 9000, MU/TH/UR 6000
//! - Automatic discovery of custom packs dropped into `~/.config/srv/sound-packs` (or `SRV_SOUND_PACKS_DIR`)
//! - Full Web API parity: `/api/sound-packs`, `/api/sound-packs/catalog`, `/api/sound-packs/pack/:id`,
//!   `/api/sound-packs/audio/:id/*`, and `/api/sound-packs/:id/clip/*`.

use bytes::Bytes;
use http::{header, Response, StatusCode};
use http_body_util::Full;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundPackEntry {
    pub name: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub sound_count: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_ref: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_custom: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub featured: bool,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundPackCatalogResponse {
    pub packs: Vec<SoundPackEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CespManifest {
    #[serde(default)]
    pub cesp_version: String,
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default)]
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

pub fn sound_packs_root(home: &Path) -> PathBuf {
    if let Ok(custom) = std::env::var("SRV_SOUND_PACKS_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom.trim());
        }
    }
    home.join(".config/srv/sound-packs")
}

pub fn is_safe_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

pub fn audio_content_type(ext: &str) -> Option<&'static str> {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "wav" => Some("audio/wav"),
        "mp3" => Some("audio/mpeg"),
        "ogg" => Some("audio/ogg"),
        "flac" => Some("audio/flac"),
        "m4a" => Some("audio/mp4"),
        _ => None,
    }
}

pub fn resolve_safe_clip_path(
    pack_dir: &Path,
    rel: &str,
) -> Result<(PathBuf, &'static str), String> {
    let trimmed = rel.trim().trim_start_matches("./");
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.starts_with('/') {
        return Err("invalid clip path".into());
    }
    let rel_p = Path::new(trimmed);
    for comp in rel_p.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err("unsafe clip path".into()),
        }
    }
    let ext = rel_p.extension().and_then(|e| e.to_str()).unwrap_or("");
    let ctype =
        audio_content_type(ext).ok_or_else(|| "unsupported audio extension".to_string())?;
    Ok((pack_dir.join(rel_p), ctype))
}

pub fn featured_packs() -> Vec<SoundPackEntry> {
    const SPECS: &[(&str, &str, &str, &str, usize, &str, &str, &str)] = &[
        (
            "glados",
            "GLaDOS · Aperture Science Core",
            "420+ Portal 1/2/Co-op & Aperture SRV lines with pooled shuffle diversity",
            "en",
            422,
            "aperture/glados-core",
            "3.0.0",
            "glados",
        ),
        (
            "hl2",
            "Half-Life 2 · HEV Suit",
            "Black Mesa HEV Mark IV telemetry & hazard alerts",
            "en",
            15,
            "nikolai-momot/peonping-hl2",
            "v1.0.0",
            ".",
        ),
        (
            "hal_2001",
            "HAL 9000 · Discovery Core",
            "Calm, clinical mainframe AI alerts",
            "en",
            17,
            "jquintus/openpeon-hal-2001",
            "v1.0.0",
            ".",
        ),
        (
            "muthur",
            "MU/TH/UR 6000 · Nostromo",
            "Industrial mainframe terminal chimes & telemetry",
            "en",
            10,
            "JWesorick/openpeon-muthur",
            "v1.0.1",
            ".",
        ),
    ];
    SPECS
        .iter()
        .map(|&(name, display, desc, lang, cnt, repo, rref, sp)| SoundPackEntry {
            name: name.into(),
            display_name: display.into(),
            description: desc.into(),
            language: lang.into(),
            sound_count: cnt,
            source_repo: repo.into(),
            source_ref: rref.into(),
            source_path: sp.into(),
            tags: Vec::new(),
            is_custom: false,
            featured: true,
            installed: false,
        })
        .collect()
}

fn build_synthetic_manifest(pack_dir: &Path, pack_id: &str) -> Option<CespManifest> {
    let mut files = Vec::new();
    for scan in [pack_dir.to_path_buf(), pack_dir.join("sounds")] {
        let Ok(rd) = fs::read_dir(&scan) else {
            continue;
        };
        for item in rd.flatten() {
            let p = item.path();
            if !p.is_file() {
                continue;
            }
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if audio_content_type(ext).is_none() {
                continue;
            }
            if let Ok(rel) = p.strip_prefix(pack_dir) {
                let rel_s = rel.to_string_lossy().replace('\\', "/");
                if !files.contains(&rel_s) {
                    files.push(rel_s);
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
        let low = stem.to_ascii_lowercase();
        let cat = if low.contains("err") || low.contains("fail") || low.contains("dead") {
            "task.error"
        } else if low.contains("quota") || low.contains("limit") || low.contains("potato") {
            "resource.limit"
        } else if low.contains("ask")
            || low.contains("wait")
            || low.contains("input")
            || low.contains("approv")
        {
            "input.required"
        } else if low.contains("start") || low.contains("hello") || low.contains("boot") {
            "session.start"
        } else {
            "task.complete"
        };
        let label = stem.replace(['_', '-'], " ");
        cats.entry(cat.to_string()).or_default().push(CespSound {
            file: rel,
            label,
            sha256: String::new(),
        });
    }
    Some(CespManifest {
        cesp_version: "1.0".into(),
        name: pack_id.into(),
        display_name: pack_id.replace(['_', '-'], " "),
        version: "1.0.0".into(),
        language: String::new(),
        description: String::new(),
        categories: cats
            .into_iter()
            .map(|(k, sounds)| (k, CespCategory { sounds }))
            .collect(),
    })
}

pub fn load_pack_manifest(home: &Path, pack_id: &str) -> Result<CespManifest, (u16, String)> {
    if !is_safe_pack_id(pack_id) {
        return Err((400, "invalid pack id".into()));
    }
    let pack_dir = sound_packs_root(home).join(pack_id);
    if !pack_dir.is_dir() {
        return Err((404, "sound pack not installed".into()));
    }
    let manifest_path = pack_dir.join("openpeon.json");
    if manifest_path.is_file() {
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|_| (500, "failed to read pack manifest".into()))?;
        let mut manifest: CespManifest = serde_json::from_str(&raw)
            .map_err(|_| (500, "invalid pack manifest".into()))?;
        // Filter out any missing/unsafe clips so the browser never hits a 404 on a stale entry.
        for cat in manifest.categories.values_mut() {
            cat.sounds.retain(|s| {
                resolve_safe_clip_path(&pack_dir, &s.file).is_ok_and(|(p, _)| p.is_file())
            });
        }
        manifest.categories.retain(|_, cat| !cat.sounds.is_empty());
        if manifest.categories.is_empty() {
            return Err((404, "pack has no playable clips".into()));
        }
        return Ok(manifest);
    }
    build_synthetic_manifest(&pack_dir, pack_id)
        .ok_or_else(|| (404, "pack has no playable clips".into()))
}

fn manifest_unique_counts(m: &CespManifest) -> (usize, usize) {
    let mut files = HashSet::new();
    let mut cats = 0usize;
    for (k, c) in &m.categories {
        let is_alias = (k == "session.start" && m.categories.contains_key("srv.boot"))
            || (k == "task.acknowledge" && m.categories.contains_key("srv.session.spawn"));
        if !c.sounds.is_empty() && !is_alias {
            cats += 1;
        }
        for s in &c.sounds {
            files.insert(s.file.as_str());
        }
    }
    (files.len(), cats)
}

pub fn list_sound_packs(home: &Path) -> Vec<SoundPackEntry> {
    let root = sound_packs_root(home);
    let mut packs = featured_packs();
    let mut by_name: HashMap<String, usize> = packs
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), i))
        .collect();

    if let Ok(rd) = fs::read_dir(&root) {
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if !is_safe_pack_id(&name) || !item.path().is_dir() {
                continue;
            }
            let Ok(manifest) = load_pack_manifest(home, &name) else {
                continue;
            };
            let (clip_cnt, cat_cnt) = manifest_unique_counts(&manifest);
            if let Some(&idx) = by_name.get(&name) {
                packs[idx].installed = true;
                if clip_cnt > 0 {
                    packs[idx].sound_count = clip_cnt;
                }
                if !manifest.display_name.trim().is_empty() {
                    packs[idx].display_name = manifest.display_name;
                }
                if name == "glados" && clip_cnt >= 60 {
                    packs[idx].description = format!(
                        "{clip_cnt} lines · {} situations · Portal 1/2/Co-op & Aperture SRV",
                        cat_cnt.min(20)
                    );
                } else if !manifest.description.trim().is_empty() {
                    packs[idx].description = manifest.description;
                }
            } else {
                by_name.insert(name.clone(), packs.len());
                let display = if manifest.display_name.trim().is_empty() {
                    name.clone()
                } else {
                    manifest.display_name
                };
                packs.push(SoundPackEntry {
                    display_name: display,
                    name,
                    description: format!("Custom local pack · {clip_cnt} lines"),
                    language: manifest.language,
                    sound_count: clip_cnt,
                    source_repo: String::new(),
                    source_ref: String::new(),
                    source_path: String::new(),
                    tags: vec!["custom".into()],
                    is_custom: true,
                    featured: false,
                    installed: true,
                });
            }
        }
    }
    packs
}

pub fn catalog_response(home: &Path) -> SoundPackCatalogResponse {
    SoundPackCatalogResponse {
        packs: list_sound_packs(home),
    }
}

pub fn serve_pack_clip(
    home: &Path,
    pack_id: &str,
    rel_clip: &str,
) -> Result<Response<Full<Bytes>>, (u16, String)> {
    if !is_safe_pack_id(pack_id) {
        return Err((400, "invalid pack id".into()));
    }
    let pack_dir = sound_packs_root(home).join(pack_id);
    let (clip_path, ctype) = resolve_safe_clip_path(&pack_dir, rel_clip).map_err(|e| (400, e))?;
    let data = fs::read(&clip_path).map_err(|_| (404, "clip not found".into()))?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(Full::new(Bytes::from(data)))
        .unwrap())
}

fn write_ustar_entry(out: &mut Vec<u8>, rel_path: &str, data: &[u8]) -> Result<(), String> {
    let clean = rel_path.trim_start_matches("./");
    let (prefix, name) = if clean.len() <= 100 {
        ("", clean)
    } else if let Some(pos) = clean.rfind('/') {
        let (p, n) = (&clean[..pos], &clean[pos + 1..]);
        if p.len() > 155 || n.len() > 100 {
            return Err(format!("tar path too long: {clean}"));
        }
        (p, n)
    } else {
        return Err(format!("tar filename too long: {clean}"));
    };

    let mut hdr = [0u8; 512];
    hdr[..name.len()].copy_from_slice(name.as_bytes());
    hdr[100..108].copy_from_slice(b"0000644\0");
    hdr[108..116].copy_from_slice(b"0000000\0");
    hdr[116..124].copy_from_slice(b"0000000\0");
    let size_oct = format!("{:011o}\0", data.len());
    hdr[124..136].copy_from_slice(size_oct.as_bytes());
    hdr[136..148].copy_from_slice(b"00000000000\0");
    hdr[148..156].fill(b' ');
    hdr[156] = b'0';
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    if !prefix.is_empty() {
        hdr[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    }
    let chksum: u32 = hdr.iter().map(|&b| b as u32).sum();
    let chk_str = format!("{chksum:06o}\0 ");
    hdr[148..156].copy_from_slice(chk_str.as_bytes());

    out.extend_from_slice(&hdr);
    out.extend_from_slice(data);
    let rem = data.len() % 512;
    if rem != 0 {
        out.resize(out.len() + (512 - rem), 0);
    }
    Ok(())
}

/// Packages an installed sound pack (`openpeon.json` + all verified audio clips) into a single
/// POSIX ustar `.tar` archive for 1-request fast client sync (zero Cloudflare / 166-request storms).
pub fn build_pack_tar_bundle(home: &Path, pack_id: &str) -> Result<(Vec<u8>, usize), (u16, String)> {
    let manifest = load_pack_manifest(home, pack_id)?;
    let pack_dir = sound_packs_root(home).join(pack_id);
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|_| (500, "failed to encode manifest".into()))?;

    let mut seen: HashSet<String> = HashSet::new();
    let mut clips: Vec<(String, PathBuf)> = Vec::new();
    for cat in manifest.categories.values() {
        for s in &cat.sounds {
            if seen.insert(s.file.clone()) {
                if let Ok((p, _)) = resolve_safe_clip_path(&pack_dir, &s.file) {
                    if p.is_file() {
                        clips.push((s.file.clone(), p));
                    }
                }
            }
        }
    }
    if clips.is_empty() {
        return Err((404, "pack has no playable clips".into()));
    }
    clips.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::with_capacity(manifest_bytes.len() + clips.len() * 48 * 1024);
    write_ustar_entry(&mut out, "openpeon.json", &manifest_bytes)
        .map_err(|e| (500, e))?;
    let mut packed = 0usize;
    for (rel, path) in clips {
        if let Ok(bytes) = fs::read(&path) {
            if !bytes.is_empty() && write_ustar_entry(&mut out, &rel, &bytes).is_ok() {
                packed += 1;
            }
        }
    }
    if packed == 0 {
        return Err((404, "pack clips could not be read".into()));
    }
    out.resize(out.len() + 1024, 0);
    Ok((out, packed))
}

pub fn serve_pack_bundle(home: &Path, pack_id: &str) -> Result<Response<Full<Bytes>>, (u16, String)> {
    let (tar_bytes, packed) = build_pack_tar_bundle(home, pack_id)?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/x-tar")
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .header("X-Srv-Pack-Clips", packed.to_string())
        .body(Full::new(Bytes::from(tar_bytes)))
        .unwrap())
}

pub fn delete_sound_pack(home: &Path, pack_id: &str) -> Result<(), (u16, String)> {
    if !is_safe_pack_id(pack_id) {
        return Err((400, "invalid pack id".into()));
    }
    let root = sound_packs_root(home);
    let pack_dir = root.join(pack_id);
    if !pack_dir.exists() {
        return Err((404, "sound pack not installed".into()));
    }
    let canon_root = fs::canonicalize(&root).map_err(|_| (404, "sound packs dir missing".into()))?;
    let canon_dir = fs::canonicalize(&pack_dir).map_err(|_| (404, "sound pack not found".into()))?;
    if canon_dir == canon_root || !canon_dir.starts_with(&canon_root) || !canon_dir.is_dir() {
        return Err((400, "unsafe sound pack path".into()));
    }
    fs::remove_dir_all(&canon_dir)
        .map_err(|e| (500, format!("failed to remove sound pack: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_packs_are_srv_focused_and_serve_manifests_and_clips() {
        let tmp = std::env::temp_dir().join(format!("srv-core-sp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join(".config/srv/sound-packs/custom_demo");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("hello.wav"), b"RIFF....WAVE").unwrap();

        assert!(resolve_safe_clip_path(&pack_dir, "../etc/passwd.wav").is_err());
        assert!(resolve_safe_clip_path(&pack_dir, "bad.exe").is_err());

        let list = list_sound_packs(&tmp);
        assert_eq!(list[0].name, "glados");
        assert!(!list.iter().any(|p| p.name == "peon_ru"));
        assert!(list
            .iter()
            .any(|p| p.name == "custom_demo" && p.installed && p.is_custom));

        let manifest = load_pack_manifest(&tmp, "custom_demo").unwrap();
        assert_eq!(manifest.name, "custom_demo");
        assert!(manifest.categories.contains_key("session.start"));

        let resp = serve_pack_clip(&tmp, "custom_demo", "hello.wav").unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get(header::CONTENT_TYPE).unwrap(), "audio/wav");

        let (tar_bytes, packed) = build_pack_tar_bundle(&tmp, "custom_demo").unwrap();
        assert_eq!(packed, 1);
        assert!(tar_bytes.len() >= 2048);
        assert_eq!(&tar_bytes[257..262], b"ustar");

        assert!(delete_sound_pack(&tmp, "../evil").is_err());
        delete_sound_pack(&tmp, "custom_demo").unwrap();
        assert!(!pack_dir.exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
