use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneSettingsOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_speed: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tui_wheel_sensitivity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predictive_echo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_on_select: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_size: Option<usize>,
}

impl PaneSettingsOverride {
    pub fn is_empty(&self) -> bool {
        self.font_size.is_none()
            && self.line_height.is_none()
            && self.font_family.is_none()
            && self.cursor_shape.is_none()
            && self.scroll_speed.is_none()
            && self.tui_wheel_sensitivity.is_none()
            && self.predictive_echo.is_none()
            && self.copy_on_select.is_none()
            && self.tab_size.is_none()
    }

    pub fn clamp(&mut self) {
        self.font_size = self
            .font_size
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(6.0, 24.0) * 2.0).round() / 2.0);
        self.line_height = self
            .line_height
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(1.00, 1.80) * 20.0).round() / 20.0);
        if let Some(ref f) = self.font_family {
            let t = f.trim();
            if t.is_empty() {
                self.font_family = None;
            } else if t != f {
                self.font_family = Some(t.to_string());
            }
        }
        if let Some(ref c) = self.cursor_shape {
            self.cursor_shape = match c.trim().to_ascii_lowercase().as_str() {
                "auto" => Some("auto".to_string()),
                "block" => Some("block".to_string()),
                "beam" => Some("beam".to_string()),
                "underline" => Some("underline".to_string()),
                _ => None,
            };
        }
        self.scroll_speed = self
            .scroll_speed
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(0.25, 3.0) * 4.0).round() / 4.0);
        self.tui_wheel_sensitivity = self
            .tui_wheel_sensitivity
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(0.25, 3.0) * 4.0).round() / 4.0);
        self.tab_size = self.tab_size.map(|v| v.clamp(2, 8));
    }
}

pub fn terminal_pane_settings_key(server_host: &str, session_id: &str) -> String {
    format!("term:{server_host}:{session_id}")
}

pub fn editor_pane_settings_key(server_host: &str, path: &str) -> String {
    format!("file:{server_host}:{path}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationStyle {
    LiquidTrophy,
    ClassicApple,
    CompactFeed,
}

impl NotificationStyle {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "classic-apple" | "classic" | "apple" => Self::ClassicApple,
            "compact-feed" | "compact" | "kill-feed" | "feed" => Self::CompactFeed,
            _ => Self::LiquidTrophy,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::LiquidTrophy => "liquid-trophy",
            Self::ClassicApple => "classic-apple",
            Self::CompactFeed => "compact-feed",
        }
    }
}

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
    #[serde(default = "default_true")]
    pub predictive_echo: bool,
    #[serde(default = "default_one")]
    pub terminal_scroll_speed: f32,
    #[serde(default = "default_one")]
    pub tui_wheel_sensitivity: f32,
    #[serde(default = "default_one")]
    pub editor_scroll_speed: f32,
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
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default)]
    pub sidebar_right: bool,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    #[serde(default)]
    pub swap_blocks: bool,
    #[serde(default = "default_composer_height")]
    pub composer_height: f32,
    #[serde(default = "default_explorer_order")]
    pub explorer_order: Vec<String>,
    #[serde(default)]
    pub agent_usage: HashMap<String, u32>,
    #[serde(default)]
    pub recent_dirs: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub session_order: HashMap<String, Vec<String>>,
    #[serde(default = "default_true")]
    pub open_files_in_window: bool,
    // Renamed key so upgrades from <=v0.8.20 (which persisted default `true`) start OFF until opted in.
    #[serde(default, rename = "follow_agent_opt_in")]
    pub follow_agent_code: bool,
    #[serde(default = "default_cursor_shape")]
    pub terminal_cursor_shape: String,
    #[serde(default = "default_term_line_height")]
    pub terminal_line_height: f32,
    #[serde(default = "default_scrollback")]
    pub terminal_scrollback: usize,
    #[serde(default)]
    pub copy_on_select: bool,
    #[serde(default = "default_editor_line_height")]
    pub editor_line_height: f32,
    #[serde(default = "default_tab_size")]
    pub editor_tab_size: usize,
    #[serde(default = "default_true")]
    pub auto_open_session: bool,
    #[serde(default = "default_true")]
    pub notify_on_waiting: bool,
    #[serde(default = "default_true")]
    pub notify_sound: bool,
    #[serde(default)]
    pub notify_background_only: bool,
    #[serde(default = "default_true")]
    pub notify_system_overlay: bool,
    #[serde(default = "default_true")]
    pub notify_on_question: bool,
    #[serde(default = "default_true")]
    pub notify_on_completed: bool,
    #[serde(default = "default_true")]
    pub notify_on_error: bool,
    #[serde(default = "default_true")]
    pub notify_on_bell: bool,
    #[serde(default = "default_notify_volume")]
    pub notify_sound_volume: f32,
    #[serde(default = "default_sound_preset")]
    pub notify_sound_preset: String,
    #[serde(default = "default_announcer_verbosity")]
    pub notify_announcer_verbosity: String,
    #[serde(default = "default_notify_style")]
    pub notify_style: String,
    #[serde(default = "default_ui_foley")]
    pub ui_foley: String,
    #[serde(default = "default_auto")]
    pub default_agent: String,
    #[serde(default = "default_auto")]
    pub update_source: String,
    #[serde(default)]
    pub custom_release_url: String,
    #[serde(default = "default_arcade_lang")]
    pub arcade_lang: String,
    #[serde(default = "default_arcade_theme")]
    pub arcade_theme: String,
    #[serde(default = "default_true")]
    pub smooth_cursor: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default = "default_adaptive_chrome")]
    pub adaptive_chrome: String,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub server_accents: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub pane_settings: HashMap<String, PaneSettingsOverride>,
}

fn default_sidebar_width() -> f32 {
    252.0
}
fn default_split_ratio() -> f32 {
    0.50
}
fn default_composer_height() -> f32 {
    124.0
}
fn default_explorer_order() -> Vec<String> {
    vec!["servers".into(), "sessions".into(), "files".into()]
}

fn default_theme() -> String {
    crate::theme::AUTO_THEME_KEY.to_string()
}
fn default_ui_scale() -> f32 {
    crate::theme::DEFAULT_UI_SCALE
}
fn default_font_size() -> f32 {
    crate::theme::DEFAULT_FONT_SIZE
}
fn default_term_font() -> String {
    #[cfg(target_os = "macos")]
    {
        crate::theme::mono_font_family().to_string()
    }
    #[cfg(windows)]
    {
        "Cascadia Mono".to_string()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        "SFMono Nerd Font".to_string()
    }
}
fn default_editor_font() -> String {
    #[cfg(target_os = "macos")]
    {
        crate::theme::code_font_family().to_string()
    }
    #[cfg(windows)]
    {
        "Cascadia Mono".to_string()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        "Monocraft".to_string()
    }
}
fn default_ui_font() -> String {
    #[cfg(target_os = "macos")]
    {
        ".SystemUIFont".to_string()
    }
    #[cfg(windows)]
    {
        "Segoe UI".to_string()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        "Inter".to_string()
    }
}
fn default_true() -> bool {
    true
}
fn default_one() -> f32 {
    1.0
}
fn default_streams() -> usize {
    8
}
fn default_chunk_mb() -> usize {
    2
}
fn default_cursor_shape() -> String {
    "auto".to_string()
}
fn default_term_line_height() -> f32 {
    1.30
}
fn default_editor_line_height() -> f32 {
    1.42
}
fn default_scrollback() -> usize {
    4_000
}
fn default_tab_size() -> usize {
    4
}
fn default_auto() -> String {
    "auto".to_string()
}
fn default_notify_volume() -> f32 {
    0.75
}
fn default_sound_preset() -> String {
    "tahoe-trophy".to_string()
}
fn default_announcer_verbosity() -> String {
    "full".to_string()
}
fn default_notify_style() -> String {
    "liquid-trophy".to_string()
}
fn default_ui_foley() -> String {
    "subtle".to_string()
}
fn default_arcade_lang() -> String {
    "ru".to_string()
}
fn default_arcade_theme() -> String {
    "ronin-ink".to_string()
}
fn default_adaptive_chrome() -> String {
    "subtle".to_string()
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
            predictive_echo: true,
            terminal_scroll_speed: default_one(),
            tui_wheel_sensitivity: default_one(),
            editor_scroll_speed: default_one(),
            transfer_streams: default_streams(),
            transfer_chunk_mb: default_chunk_mb(),
            transfer_quic_p2p: true,
            download_dir: default_download_dir(),
            auto_update: true,
            sidebar_width: default_sidebar_width(),
            sidebar_right: false,
            split_ratio: default_split_ratio(),
            swap_blocks: false,
            composer_height: default_composer_height(),
            explorer_order: default_explorer_order(),
            agent_usage: HashMap::new(),
            recent_dirs: HashMap::new(),
            session_order: HashMap::new(),
            open_files_in_window: true,
            follow_agent_code: false,
            terminal_cursor_shape: default_cursor_shape(),
            terminal_line_height: default_term_line_height(),
            terminal_scrollback: default_scrollback(),
            copy_on_select: false,
            editor_line_height: default_editor_line_height(),
            editor_tab_size: default_tab_size(),
            auto_open_session: true,
            notify_on_waiting: true,
            notify_sound: true,
            notify_background_only: false,
            notify_system_overlay: true,
            notify_on_question: true,
            notify_on_completed: true,
            notify_on_error: true,
            notify_on_bell: true,
            notify_sound_volume: default_notify_volume(),
            notify_sound_preset: default_sound_preset(),
            notify_announcer_verbosity: default_announcer_verbosity(),
            notify_style: default_notify_style(),
            ui_foley: default_ui_foley(),
            default_agent: default_auto(),
            update_source: default_auto(),
            custom_release_url: String::new(),
            arcade_lang: default_arcade_lang(),
            arcade_theme: default_arcade_theme(),
            smooth_cursor: true,
            reduced_motion: false,
            adaptive_chrome: default_adaptive_chrome(),
            server_accents: HashMap::new(),
            pane_settings: HashMap::new(),
        }
    }
}

impl DesktopSettings {
    pub fn clamp(&mut self) {
        self.theme = crate::theme::normalize_theme_pref(&self.theme).to_string();
        self.adaptive_chrome = crate::theme::AdaptiveChromeMode::from_key(&self.adaptive_chrome)
            .key()
            .to_string();
        self.ui_scale = self
            .ui_scale
            .clamp(crate::theme::MIN_UI_SCALE, crate::theme::MAX_UI_SCALE);
        self.terminal_font_size = self.terminal_font_size.clamp(6.0, 24.0);
        self.editor_font_size = self.editor_font_size.clamp(6.0, 24.0);
        self.terminal_scroll_speed = self.terminal_scroll_speed.clamp(0.25, 3.0);
        self.tui_wheel_sensitivity = self.tui_wheel_sensitivity.clamp(0.25, 3.0);
        self.editor_scroll_speed = self.editor_scroll_speed.clamp(0.25, 3.0);
        self.transfer_streams = self.transfer_streams.clamp(1, 16);
        self.transfer_chunk_mb = self.transfer_chunk_mb.clamp(1, 8);
        self.sidebar_width = self.sidebar_width.clamp(130.0, 520.0);
        self.split_ratio = self.split_ratio.clamp(0.22, 0.78);
        self.composer_height = self.composer_height.clamp(88.0, 360.0);
        self.terminal_line_height = if self.terminal_line_height.is_finite() {
            self.terminal_line_height.clamp(1.10, 1.60)
        } else {
            default_term_line_height()
        };
        self.editor_line_height = if self.editor_line_height.is_finite() {
            self.editor_line_height.clamp(1.15, 1.80)
        } else {
            default_editor_line_height()
        };
        self.terminal_scrollback = self.terminal_scrollback.clamp(1_000, 50_000);
        self.editor_tab_size = if matches!(self.editor_tab_size, 2 | 4 | 8) {
            self.editor_tab_size
        } else {
            self.editor_tab_size.clamp(2, 8)
        };
        self.terminal_cursor_shape = match self.terminal_cursor_shape.trim().to_ascii_lowercase().as_str() {
            "block" => "block",
            "beam" => "beam",
            "underline" => "underline",
            _ => "auto",
        }
        .to_string();
        if self.default_agent.trim().is_empty() {
            self.default_agent = default_auto();
        }
        self.notify_sound_volume = if self.notify_sound_volume.is_finite() {
            self.notify_sound_volume.clamp(0.0, 1.0)
        } else {
            default_notify_volume()
        };
        if let Some(pack_id) = crate::sound_packs::pack_id_from_key(&self.notify_sound_preset) {
            self.notify_sound_preset = crate::sound_packs::pack_key(pack_id);
        } else {
            self.notify_sound_preset =
                crate::notifications::SoundPreset::from_key(&self.notify_sound_preset)
                    .key()
                    .to_string();
        }
        self.notify_style = NotificationStyle::from_key(&self.notify_style)
            .key()
            .to_string();
        self.notify_announcer_verbosity =
            crate::notifications::AnnouncerVerbosity::from_key(&self.notify_announcer_verbosity)
                .key()
                .to_string();
        self.ui_foley = crate::notifications::FoleyLevel::from_key(&self.ui_foley)
            .key()
            .to_string();
        self.update_source = match self.update_source.trim().to_ascii_lowercase().as_str() {
            "mirror" | "mirror-first" => "mirror",
            "github" | "github-first" => "github",
            _ => "auto",
        }
        .to_string();
        self.custom_release_url = self.custom_release_url.trim().trim_end_matches('/').to_string();
        self.arcade_lang = srv_arcade::Lang::from_str_lossy(&self.arcade_lang)
            .code()
            .to_string();
        let arcade_theme_idx = srv_arcade::theme_index_by_key(&self.arcade_theme);
        self.arcade_theme = srv_arcade::THEMES[arcade_theme_idx].key.to_string();
        let valid_secs = ["servers", "sessions", "files"];
        let mut norm: Vec<String> = self
            .explorer_order
            .iter()
            .filter(|s| valid_secs.contains(&s.as_str()))
            .cloned()
            .collect();
        for req in valid_secs {
            if !norm.iter().any(|s| s == req) {
                norm.push(req.to_string());
            }
        }
        self.explorer_order = norm;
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
        self.recent_dirs.retain(|host, dirs| {
            if host.trim().is_empty() {
                return false;
            }
            let mut clean = Vec::new();
            for d in dirs.iter() {
                if let Some(norm) = normalize_recent_dir(d) {
                    if !clean.contains(&norm) {
                        clean.push(norm);
                        if clean.len() >= MAX_RECENT_DIRS {
                            break;
                        }
                    }
                }
            }
            *dirs = clean;
            !dirs.is_empty()
        });
        self.session_order.retain(|host, ids| {
            if host.trim().is_empty() {
                return false;
            }
            let mut clean = Vec::new();
            for id in ids.iter() {
                let t = id.trim();
                if !t.is_empty() && !clean.iter().any(|x| x == t) {
                    clean.push(t.to_string());
                    if clean.len() >= 200 {
                        break;
                    }
                }
            }
            *ids = clean;
            !ids.is_empty()
        });
        self.pane_settings.retain(|key, ov| {
            if key.trim().is_empty() {
                return false;
            }
            ov.clamp();
            !ov.is_empty()
        });
        let mut clean_accents = HashMap::new();
        for (host, val) in std::mem::take(&mut self.server_accents) {
            let host = host.trim();
            if host.is_empty() {
                continue;
            }
            if let Some(norm) = crate::theme::normalize_accent_pref(&val) {
                clean_accents.insert(host.to_string(), norm);
            }
        }
        self.server_accents = clean_accents;
    }

    pub fn record_recent_dir(&mut self, server_host: &str, dir: &str) -> bool {
        let host = server_host.trim();
        if host.is_empty() {
            return false;
        }
        let Some(norm) = normalize_recent_dir(dir) else {
            return false;
        };
        let list = self.recent_dirs.entry(host.to_string()).or_default();
        if list.first().map(|s| s.as_str()) == Some(norm.as_str()) {
            return false;
        }
        list.retain(|d| d != &norm);
        list.insert(0, norm);
        list.truncate(MAX_RECENT_DIRS);
        true
    }

    pub fn chunk_bytes(&self) -> u64 {
        (self.transfer_chunk_mb.clamp(1, 8) as u64) * 1024 * 1024
    }

    pub fn allows_notification_kind(&self, kind: crate::notifications::NotificationKind) -> bool {
        use crate::notifications::NotificationKind;
        match kind {
            NotificationKind::Question => self.notify_on_question,
            NotificationKind::Completed => self.notify_on_completed,
            NotificationKind::Stalled | NotificationKind::Exited => self.notify_on_error,
            NotificationKind::Bell => self.notify_on_bell,
        }
    }

    pub fn sound_preset(&self) -> crate::notifications::SoundPreset {
        crate::notifications::SoundPreset::from_key(&self.notify_sound_preset)
    }

    pub fn active_voice_pack_id(&self) -> Option<&str> {
        crate::sound_packs::pack_id_from_key(&self.notify_sound_preset)
    }

    pub fn sound_display_label(&self) -> String {
        if let Some(pack_id) = self.active_voice_pack_id() {
            crate::sound_packs::display_label_for_pack_id(pack_id)
        } else {
            self.sound_preset().label().to_string()
        }
    }

    pub fn notification_style(&self) -> NotificationStyle {
        NotificationStyle::from_key(&self.notify_style)
    }

    pub fn announcer_verbosity(&self) -> crate::notifications::AnnouncerVerbosity {
        crate::notifications::AnnouncerVerbosity::from_key(&self.notify_announcer_verbosity)
    }

    pub fn foley_level(&self) -> crate::notifications::FoleyLevel {
        crate::notifications::FoleyLevel::from_key(&self.ui_foley)
    }

    pub fn resolved_download_dir(&self) -> PathBuf {
        let trimmed = self.download_dir.trim();
        let home = || {
            std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_else(|_| ".".to_string())
        };
        if let Some(rest) = trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix("~\\"))
        {
            return PathBuf::from(home()).join(rest);
        }
        if trimmed == "~" {
            return PathBuf::from(home());
        }
        PathBuf::from(trimmed)
    }
}

pub const MAX_RECENT_DIRS: usize = 12;

pub fn normalize_recent_dir(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return None;
    }
    if trimmed == "/" {
        return Some("/".to_string());
    }
    let clean = trimmed.trim_end_matches('/');
    if clean.is_empty() {
        Some("/".to_string())
    } else {
        Some(clean.to_string())
    }
}

pub fn default_path() -> PathBuf {
    crate::config::default_config_dir().join("desktop.json")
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
    // Serialize background atomic writes so rapid clicks never race on the shared `.json.tmp` path.
    static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        assert_eq!(s.ui_scale, crate::theme::DEFAULT_UI_SCALE);
        assert!(!s.reduced_motion);
        s.ui_scale = 2.50;
        s.clamp();
        assert_eq!(s.ui_scale, 1.80);
        s.ui_scale = 0.25;
        s.terminal_font_size = 99.0;
        s.transfer_streams = 64;
        s.reduced_motion = true;
        s.clamp();
        assert_eq!(s.ui_scale, 0.50);
        assert_eq!(s.terminal_font_size, 24.0);
        assert_eq!(s.transfer_streams, 16);
        assert!(s.reduced_motion);

        save_atomic(&path, &s).expect("save");
        let loaded = load_or_default(&path);
        assert_eq!(loaded, s);

        // Legacy partial config JSON migrates cleanly with defaults + clamps.
        fs::write(&path, r#"{"theme":"deus-ex","terminal_line_height":9.0,"update_source":"BAD","notify_sound_volume":5.0,"notify_sound_preset":"NOPE"}"#).unwrap();
        let migrated = load_or_default(&path);
        assert_eq!(migrated.theme, "deus-ex");
        assert_eq!(migrated.ui_scale, crate::theme::DEFAULT_UI_SCALE);
        assert!(!migrated.reduced_motion);
        assert_eq!(migrated.terminal_line_height, 1.60);
        assert_eq!(migrated.update_source, "auto");
        assert!(migrated.notify_on_waiting);
        assert_eq!(migrated.notify_sound_volume, 1.0);
        assert_eq!(migrated.notify_sound_preset, "glass");
        assert!(migrated.notify_on_question && migrated.notify_on_completed && migrated.notify_on_error);
        assert!(!migrated.follow_agent_code);
        assert!(migrated.open_files_in_window);
        assert_eq!(migrated.arcade_lang, "ru");
        assert_eq!(migrated.arcade_theme, "ronin-ink");

        // Legacy desktop.json with persisted default `"follow_agent_code": true` migrates to OFF.
        fs::write(&path, r#"{"follow_agent_code":true}"#).unwrap();
        assert!(!load_or_default(&path).follow_agent_code);

        // Explicit opt-in persists across reloads.
        let mut opted_in = DesktopSettings::default();
        opted_in.follow_agent_code = true;
        opted_in.session_order.insert(
            "srv1".into(),
            vec!["b".into(), "".into(), "a".into(), "b".into()],
        );
        opted_in.clamp();
        assert_eq!(opted_in.session_order.get("srv1"), Some(&vec!["b".into(), "a".into()]));
        save_atomic(&path, &opted_in).expect("save opted_in");
        let reloaded = load_or_default(&path);
        assert!(reloaded.follow_agent_code);
        assert_eq!(reloaded.session_order.get("srv1"), Some(&vec!["b".into(), "a".into()]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_dirs_tracks_mru_dedupes_and_clamps() {
        let mut s = DesktopSettings::default();
        assert!(s.record_recent_dir("srv1", "/root/srv/"));
        assert!(!s.record_recent_dir("srv1", "/root/srv")); // already top
        assert!(!s.record_recent_dir("srv1", "~")); // home skipped
        assert!(s.record_recent_dir("srv1", "/root/parserx-work"));
        assert!(s.record_recent_dir("srv1", "/root/srv"));
        assert_eq!(
            s.recent_dirs.get("srv1").unwrap(),
            &vec!["/root/srv".to_string(), "/root/parserx-work".to_string()]
        );
        for i in 0..20 {
            s.record_recent_dir("srv1", &format!("/tmp/dir-{i}"));
        }
        assert_eq!(s.recent_dirs.get("srv1").unwrap().len(), MAX_RECENT_DIRS);
        assert_eq!(s.recent_dirs.get("srv1").unwrap()[0], "/tmp/dir-19");
    }

    #[test]
    fn pane_settings_override_roundtrip_clamp_and_prune() {
        let mut s = DesktopSettings::default();
        let k_term = terminal_pane_settings_key("srv1", "sess-1");
        let k_empty = editor_pane_settings_key("srv1", "/tmp/a.rs");
        s.pane_settings.insert(
            k_term.clone(),
            PaneSettingsOverride {
                font_size: Some(4.2),
                line_height: Some(1.04),
                font_family: Some("  JetBrains Mono ".into()),
                cursor_shape: Some("BEAM".into()),
                scroll_speed: Some(9.0),
                tui_wheel_sensitivity: Some(0.1),
                predictive_echo: Some(false),
                copy_on_select: Some(true),
                tab_size: Some(12),
            },
        );
        s.pane_settings.insert(k_empty.clone(), PaneSettingsOverride::default());
        s.clamp();
        assert!(!s.pane_settings.contains_key(&k_empty));
        let ov = s.pane_settings.get(&k_term).expect("kept clamped override");
        assert_eq!(ov.font_size, Some(6.0));
        assert_eq!(ov.line_height, Some(1.05));
        assert_eq!(ov.font_family.as_deref(), Some("JetBrains Mono"));
        assert_eq!(ov.cursor_shape.as_deref(), Some("beam"));
        assert_eq!(ov.scroll_speed, Some(3.0));
        assert_eq!(ov.tui_wheel_sensitivity, Some(0.25));
        assert_eq!(ov.predictive_echo, Some(false));
        assert_eq!(ov.copy_on_select, Some(true));
        assert_eq!(ov.tab_size, Some(8));
    }

    #[test]
    fn adaptive_chrome_and_server_accents_roundtrip_clamp_and_prune() {
        let dir = std::env::temp_dir().join(format!("srv-dset-chameleon-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("desktop.json");

        let mut s = DesktopSettings::default();
        assert_eq!(s.adaptive_chrome, "subtle");
        assert!(s.server_accents.is_empty());

        // Empty server_accents is omitted when serialized.
        let default_json = serde_json::to_string(&s).expect("serialize default");
        assert!(!default_json.contains("server_accents"));

        s.adaptive_chrome = "VIVID".into();
        s.clamp();
        assert_eq!(s.adaptive_chrome, "vivid");

        s.adaptive_chrome = "disabled".into();
        s.clamp();
        assert_eq!(s.adaptive_chrome, "off");

        s.adaptive_chrome = "bogus".into();
        s.clamp();
        assert_eq!(s.adaptive_chrome, "subtle");

        s.adaptive_chrome = "rich".into();
        s.server_accents.insert("prod.example.com".into(), "CRIMSON".into());
        s.server_accents.insert("  staging.local ".into(), "#a1b2c3".into());
        s.server_accents.insert("dev".into(), "0x0a84ff".into());
        s.server_accents.insert("raw".into(), "ff00aa".into());
        s.server_accents.insert("".into(), "crimson".into());
        s.server_accents.insert("   ".into(), "azure".into());
        s.server_accents.insert("bad".into(), "not-a-color".into());
        s.server_accents.insert("short".into(), "#fff".into());
        s.clamp();

        assert_eq!(s.adaptive_chrome, "vivid");
        assert_eq!(s.server_accents.len(), 4);
        assert_eq!(s.server_accents.get("prod.example.com").map(String::as_str), Some("crimson"));
        assert_eq!(s.server_accents.get("staging.local").map(String::as_str), Some("#A1B2C3"));
        assert_eq!(s.server_accents.get("dev").map(String::as_str), Some("#0A84FF"));
        assert_eq!(s.server_accents.get("raw").map(String::as_str), Some("#FF00AA"));

        save_atomic(&path, &s).expect("save");
        let loaded = load_or_default(&path);
        assert_eq!(loaded.adaptive_chrome, "vivid");
        assert_eq!(loaded.server_accents, s.server_accents);

        // Legacy JSON missing new fields migrates cleanly to defaults.
        fs::write(&path, r#"{"theme":"apple-glass"}"#).unwrap();
        let legacy = load_or_default(&path);
        assert_eq!(legacy.adaptive_chrome, "subtle");
        assert!(legacy.server_accents.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
