//! OpenPeon CESP v1.0 Sound Packs Catalog & CSP-Safe Audio Streaming (`/api/sound-packs/*`).
//!
//! Direct Rust port of Go `internal/web/sound_packs.go`:
//! - Built-in 21 featured game & media voice packs (Warcraft III RU/EN, Portal GLaDOS, HL2 HEV,
//!   Dota 2, AoE II, Counter-Strike, GTA SA, Helldivers 2, StarCraft, Dark Souls, Duke Nukem, HAL 9000).
//! - Scans local installed/custom packs under `~/.config/srv/sound-packs` (or `SRV_SOUND_PACKS_DIR`).
//! - Path-traversal-safe clip streaming (`audio/wav`, `audio/mpeg`, `audio/ogg`, `audio/flac`, `audio/mp4`).

use bytes::Bytes;
use http::{header, Response, StatusCode};
use http_body_util::Full;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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

pub fn resolve_safe_clip_path(pack_dir: &Path, rel: &str) -> Result<(PathBuf, &'static str), String> {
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
    let ext = rel_p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let ctype = audio_content_type(ext).ok_or_else(|| "unsupported audio extension".to_string())?;
    Ok((pack_dir.join(rel_p), ctype))
}

pub fn featured_packs() -> Vec<SoundPackEntry> {
    const SPECS: &[(&str, &str, &str, &str, usize, &str, &str, &str)] = &[
        ("peon_ru", "Орк-рабочий (Warcraft III · RU)", "«Готов вкалывать!», «Чё надо, хозяин?»", "ru", 25, "PeonPing/og-packs", "v1.3.0", "peon_ru"),
        ("peasant_ru", "Крестьянин (Warcraft III · RU)", "«Опять работа!», «Дело сделано!»", "ru", 18, "PeonPing/og-packs", "v1.0.0", "peasant_ru"),
        ("acolyte_ru", "Послушник (Warcraft III · RU)", "«Жизнь за Нер'зула!»", "ru", 30, "PeonPing/og-packs", "v1.0.0", "acolyte_ru"),
        ("arthas_ru", "Артас (Warcraft III · RU)", "Рыцарь Смерти — русская озвучка", "ru", 20, "samokay/arthas_ru", "v1.0.0", "."),
        ("brewmaster_ru", "Пандарен (Warcraft III · RU)", "Пивовар — фразы и тосты на русском", "ru", 23, "PeonPing/og-packs", "v1.0.0", "brewmaster_ru"),
        ("peon", "Orc Peon (Warcraft III · EN)", "\"Work, work!\", \"Job's done!\"", "en", 27, "PeonPing/og-packs", "v1.0.0", "peon"),
        ("peasant", "Human Peasant (Warcraft III · EN)", "\"Ready to work!\", \"Job's done!\"", "en", 25, "PeonPing/og-packs", "v1.0.0", "peasant"),
        ("glados", "GLaDOS (Portal)", "Aperture Science deadpan voice lines", "en", 23, "PeonPing/og-packs", "v1.0.0", "glados"),
        ("hl2", "Half-Life 2 (HEV Suit)", "Black Mesa HEV telemetry & alerts", "en", 15, "nikolai-momot/peonping-hl2", "v1.0.0", "."),
        ("dota2_invoker", "Invoker (Dota 2)", "Arcane voice lines & mastery", "en", 24, "bwarren2/peonpack-invoker", "v1.0.0", "."),
        ("dota2_axe", "Axe (Dota 2)", "\"Axe says good day, sir!\"", "en", 20, "PeonPing/og-packs", "v1.3.0", "dota2_axe"),
        ("dota2_zeus", "Zeus (Dota 2)", "Thunder God voice lines & calls", "en", 34, "kmelkon/openpeon-dota2", "main", "dota2_zeus"),
        ("aoe2", "Age of Empires II", "\"Wololo!\" & 42 classic RTS taunts", "en", 42, "PeonPing/og-packs", "v1.0.0", "aoe2"),
        ("counterstrike", "Counter-Strike", "Classic tactical radio calls", "en", 15, "colbyfayock/openpeon-counterstrike", "v1.0.2", "."),
        ("gta-san-andreas", "GTA San Andreas", "Mission Passed & Grove Street cues", "en", 9, "cybersnus/gta-sa-peonping", "v1.1.0", "."),
        ("hd2_helldiver", "Helldivers 2", "Super Earth squad comms", "en", 31, "PeonPing/og-packs", "v1.0.0", "hd2_helldiver"),
        ("sc_scv", "StarCraft SCV", "\"SCV good to go, sir!\"", "en", 19, "PeonPing/og-packs", "v1.2.0", "sc_scv"),
        ("ds1-solaire", "Solaire (Dark Souls)", "\"Praise the Sun!\"", "en", 41, "jmfiebak/openpeon-solaire-sound-pack", "v1.0.3", "."),
        ("duke_nukem", "Duke Nukem", "Classic action hero one-liners", "en", 24, "PeonPing/og-packs", "v1.0.0", "duke_nukem"),
        ("hal_2001", "HAL 9000 (2001)", "\"I'm sorry, Dave\"", "en", 17, "jquintus/openpeon-hal-2001", "v1.0.0", "."),
        ("mr_meeseeks", "Mr. Meeseeks (Rick & Morty)", "\"I'm Mr. Meeseeks, look at me!\"", "en", 30, "kasperhendriks/openpeon-mrmeeseeks", "v1.0.0", "."),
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
            if let Some(&idx) = by_name.get(&name) {
                packs[idx].installed = true;
            } else {
                by_name.insert(name.clone(), packs.len());
                packs.push(SoundPackEntry {
                    display_name: name.clone(),
                    name,
                    description: "Custom local pack".into(),
                    language: String::new(),
                    sound_count: 0,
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

pub fn serve_pack_clip(home: &Path, pack_id: &str, rel_clip: &str) -> Result<Response<Full<Bytes>>, (u16, String)> {
    if !is_safe_pack_id(pack_id) {
        return Err((400, "invalid pack id".into()));
    }
    let pack_dir = sound_packs_root(home).join(pack_id);
    let (clip_path, ctype) = resolve_safe_clip_path(&pack_dir, rel_clip).map_err(|e| (400, e))?;
    let data = fs::read(&clip_path).map_err(|_| (404, "clip not found".into()))?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .body(Full::new(Bytes::from(data)))
        .unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_packs_validate_paths_and_serve_local_clips() {
        let tmp = std::env::temp_dir().join(format!("srv-core-sp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pack_dir = tmp.join(".config/srv/sound-packs/custom_demo");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("hello.wav"), b"RIFF....WAVE").unwrap();

        assert!(resolve_safe_clip_path(&pack_dir, "../etc/passwd.wav").is_err());
        assert!(resolve_safe_clip_path(&pack_dir, "bad.exe").is_err());

        let list = list_sound_packs(&tmp);
        assert!(list.iter().any(|p| p.name == "peon_ru" && p.featured));
        assert!(list.iter().any(|p| p.name == "custom_demo" && p.installed && p.is_custom));

        let resp = serve_pack_clip(&tmp, "custom_demo", "hello.wav").unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get(header::CONTENT_TYPE).unwrap(), "audio/wav");

        let _ = fs::remove_dir_all(&tmp);
    }
}
