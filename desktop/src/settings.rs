use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_font_size")]
    pub terminal_font_size: f32,
    #[serde(default = "default_font_size")]
    pub editor_font_size: f32,
    #[serde(default = "default_term_font")]
    pub terminal_font_family: String,
    #[serde(default = "default_editor_font")]
    pub editor_font_family: String,
    #[serde(default = "default_ui_font")]
    pub ui_font_family: String,
    #[serde(default = "default_true")]
    pub show_files_in_explorer: bool,
    #[serde(default = "default_streams")]
    pub transfer_streams: usize,
    #[serde(default = "default_chunk_mb")]
    pub transfer_chunk_mb: usize,
    #[serde(default = "default_true")]
    pub transfer_quic_p2p: bool,
    #[serde(default = "default_download_dir")]
    pub download_dir: String,
    #[serde(default = "default_true")]
    pub auto_update: bool,
}

fn default_theme() -> String {
    "dark-modern".to_string()
}
fn default_ui_scale() -> f32 {
    0.92
}
fn default_font_size() -> f32 {
    10.5
}
fn default_term_font() -> String {
    "SFMono Nerd Font".to_string()
}
fn default_editor_font() -> String {
    "Monocraft".to_string()
}
fn default_ui_font() -> String {
    "Inter".to_string()
}
fn default_true() -> bool {
    true
}
fn default_streams() -> usize {
    8
}
fn default_chunk_mb() -> usize {
    2
}
fn default_download_dir() -> String {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join("Downloads")
        .to_string_lossy()
        .to_string()
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            ui_scale: default_ui_scale(),
            terminal_font_size: default_font_size(),
            editor_font_size: default_font_size(),
            terminal_font_family: default_term_font(),
            editor_font_family: default_editor_font(),
            ui_font_family: default_ui_font(),
            show_files_in_explorer: true,
            transfer_streams: default_streams(),
            transfer_chunk_mb: default_chunk_mb(),
            transfer_quic_p2p: true,
            download_dir: default_download_dir(),
            auto_update: true,
        }
    }
}

impl DesktopSettings {
    pub fn clamp(&mut self) {
        self.theme = crate::theme::ThemeId::from_key(&self.theme).key().to_string();
        self.ui_scale = self.ui_scale.clamp(0.75, 1.35);
        self.terminal_font_size = self.terminal_font_size.clamp(7.0, 20.0);
        self.editor_font_size = self.editor_font_size.clamp(7.0, 20.0);
        self.transfer_streams = self.transfer_streams.clamp(1, 16);
        self.transfer_chunk_mb = self.transfer_chunk_mb.clamp(1, 8);
        if self.terminal_font_family.trim().is_empty() {
            self.terminal_font_family = default_term_font();
        }
        if self.editor_font_family.trim().is_empty() {
            self.editor_font_family = default_editor_font();
        }
        if self.ui_font_family.trim().is_empty() {
            self.ui_font_family = default_ui_font();
        }
        if self.download_dir.trim().is_empty() {
            self.download_dir = default_download_dir();
        }
    }

    pub fn chunk_bytes(&self) -> u64 {
        (self.transfer_chunk_mb.clamp(1, 8) as u64) * 1024 * 1024
    }

    pub fn resolved_download_dir(&self) -> PathBuf {
        let trimmed = self.download_dir.trim();
        if let Some(rest) = trimmed.strip_prefix("~/") {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
            return PathBuf::from(home).join(rest);
        }
        if trimmed == "~" {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
            return PathBuf::from(home);
        }
        PathBuf::from(trimmed)
    }
}

pub fn default_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("srv").join("desktop.json");
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".config")
        .join("srv")
        .join("desktop.json")
}

pub fn load_or_default(path: &Path) -> DesktopSettings {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<DesktopSettings>(&raw) {
            Ok(mut s) => {
                s.clamp();
                s
            }
            Err(_) => DesktopSettings::default(),
        },
        Err(_) => DesktopSettings::default(),
    }
}

pub fn save_atomic(path: &Path, settings: &DesktopSettings) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(settings)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json.as_bytes()).with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("rename {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_settings_roundtrip_and_clamp() {
        let dir = std::env::temp_dir().join(format!("srv-dset-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("desktop.json");

        let mut s = DesktopSettings::default();
        s.ui_scale = 0.50;
        s.terminal_font_size = 99.0;
        s.transfer_streams = 64;
        s.clamp();
        assert_eq!(s.ui_scale, 0.75);
        assert_eq!(s.terminal_font_size, 20.0);
        assert_eq!(s.transfer_streams, 16);

        save_atomic(&path, &s).expect("save");
        let loaded = load_or_default(&path);
        assert_eq!(loaded, s);
        let _ = fs::remove_dir_all(&dir);
    }
}
