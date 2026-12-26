pub mod decoder;
pub mod dsp;
pub mod engine;
#[cfg(test)]
mod perf_proof;
pub mod resolver;
pub mod stream;

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

/// Origin platform / transport of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSourceKind {
    YouTubeMusic,
    YouTube,
    Spotify,
    SoundCloud,
    Deezer,
    Audius,
    AppleMusic,
    Radio,
    DirectUrl,
    LocalFile,
}

impl TrackSourceKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::YouTubeMusic => "YTM",
            Self::YouTube => "YT",
            Self::Spotify => "SP",
            Self::SoundCloud => "SC",
            Self::Deezer => "DZ",
            Self::Audius => "AUD",
            Self::AppleMusic => "AM",
            Self::Radio => "FM",
            Self::DirectUrl => "URL",
            Self::LocalFile => "FILE",
        }
    }

    pub fn accent_hex(self) -> u32 {
        match self {
            Self::YouTubeMusic => 0xF08A4B,
            Self::YouTube => 0xFF4D4D,
            Self::Spotify => 0x1ED760,
            Self::SoundCloud => 0xFF6B2B,
            Self::Deezer => 0xA855F7,
            Self::Audius => 0xCC0FE0,
            Self::AppleMusic => 0xFA2D48,
            Self::Radio => 0x56A8FF,
            Self::DirectUrl => 0x38BDF8,
            Self::LocalFile => 0xF0B45A,
        }
    }
}

/// Active multi-source search provider in the Music Deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchProvider {
    /// Parallel fan-out across SoundCloud + YT Music + Deezer + Audius simultaneously (~350ms).
    #[default]
    All,
    SoundCloud,
    YouTubeMusic,
    Deezer,
    Audius,
    AppleMusic,
}

impl SearchProvider {
    pub const ALL: &'static [SearchProvider] = &[
        Self::All,
        Self::SoundCloud,
        Self::YouTubeMusic,
        Self::Deezer,
        Self::Audius,
        Self::AppleMusic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::SoundCloud => "SC",
            Self::YouTubeMusic => "YTM",
            Self::Deezer => "Deezer",
            Self::Audius => "Audius",
            Self::AppleMusic => "Apple",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::All => "ALL MUSIC",
            Self::SoundCloud => "SOUNDCLOUD",
            Self::YouTubeMusic => "YTM SONGS",
            Self::Deezer => "DEEZER",
            Self::Audius => "AUDIUS",
            Self::AppleMusic => "APPLE MUSIC",
        }
    }

    pub fn accent_hex(self) -> u32 {
        match self {
            Self::All => 0x34D399,
            Self::SoundCloud => 0xFF6B2B,
            Self::YouTubeMusic => 0xF08A4B,
            Self::Deezer => 0xA855F7,
            Self::Audius => 0xCC0FE0,
            Self::AppleMusic => 0xFA2D48,
        }
    }
}

/// Active browsing tab in the Music Deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeckTab {
    Search,
    #[default]
    Queue,
    Liked,
    Radio,
}

/// Deck layout mode (`Split` 716×468 two-column Hi-Fi deck vs `Compact` 424px popover).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeckLayout {
    #[default]
    Split,
    Compact,
}

impl DeckLayout {
    pub fn toggle(self) -> Self {
        match self {
            Self::Split => Self::Compact,
            Self::Compact => Self::Split,
        }
    }
}

/// Visualizer style in the expanded Floating Deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VizMode {
    Spectrum,
    Wave,
    Eco,
}

impl VizMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Spectrum => "Spectrum",
            Self::Wave => "Wave",
            Self::Eco => "Eco",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Spectrum => Self::Wave,
            Self::Wave => Self::Eco,
            Self::Eco => Self::Spectrum,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Off,
    Queue,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Queue,
            Self::Queue => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// YouTube / SoundCloud browser-cookie mode for `yt-dlp --cookies-from-browser`.
/// `Auto` tries cookieless first (0ms overhead) and automatically retries with an installed
/// browser's cookies only when YouTube returns a bot/sign-in/PO-token/403 challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CookiesBrowser {
    #[default]
    Auto = 0,
    Chrome = 1,
    Firefox = 2,
    Brave = 3,
    Edge = 4,
    Safari = 5,
    Off = 6,
}

impl CookiesBrowser {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Chrome,
            2 => Self::Firefox,
            3 => Self::Brave,
            4 => Self::Edge,
            5 => Self::Safari,
            6 => Self::Off,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Chrome => "Chrome",
            Self::Firefox => "Firefox",
            Self::Brave => "Brave",
            Self::Edge => "Edge",
            Self::Safari => "Safari",
            Self::Off => "Off",
        }
    }

    pub fn ytdlp_arg(self) -> Option<&'static str> {
        match self {
            Self::Chrome => Some("chrome"),
            Self::Firefox => Some("firefox"),
            Self::Brave => Some("brave"),
            Self::Edge => Some("edge"),
            Self::Safari => Some("safari"),
            Self::Auto | Self::Off => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Chrome,
            Self::Chrome => Self::Firefox,
            Self::Firefox => Self::Brave,
            Self::Brave => Self::Edge,
            Self::Edge => {
                if cfg!(target_os = "macos") {
                    Self::Safari
                } else {
                    Self::Off
                }
            }
            Self::Safari => Self::Off,
            Self::Off => Self::Auto,
        }
    }
}

static COOKIES_BROWSER_MODE: AtomicU8 = AtomicU8::new(CookiesBrowser::Auto as u8);

pub fn set_cookies_browser(mode: CookiesBrowser) {
    COOKIES_BROWSER_MODE.store(mode as u8, Ordering::Release);
}

pub fn cookies_browser_mode() -> CookiesBrowser {
    CookiesBrowser::from_u8(COOKIES_BROWSER_MODE.load(Ordering::Acquire))
}

/// A single playable track in the queue or search results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub source: TrackSourceKind,
    /// Original user URL / search URI / local file path.
    pub origin_url: String,
    /// Direct playable audio URL (or local file path) if already resolved.
    #[serde(default)]
    pub stream_url: Option<String>,
    /// Duration in seconds (None for live infinite radio streams).
    #[serde(default)]
    pub duration_secs: Option<u32>,
    /// True for continuous Icecast/HTTP live radio streams.
    #[serde(default)]
    pub is_live: bool,
    /// Optional thumbnail URL.
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Accent color derived from cover art or platform identity (0xRRGGBB).
    #[serde(default)]
    pub accent_rgb: Option<u32>,
    /// Pre-computed 48-bar normalized waveform peaks (0..=255) once cached.
    #[serde(default)]
    pub waveform: Vec<u8>,
    /// Optional official 30s preview fallback URL (Deezer / Apple Music) when full stream is blocked.
    #[serde(default)]
    pub preview_url: Option<String>,
    /// Transient HTTP headers required by the resolved `stream_url` (e.g. browser User-Agent / Referer).
    #[serde(default, skip_serializing)]
    pub http_headers: Vec<(String, String)>,
}

impl Track {
    pub fn effective_accent(&self) -> u32 {
        self.accent_rgb.unwrap_or_else(|| self.source.accent_hex())
    }

    #[allow(dead_code)]
    pub fn display_subtitle(&self) -> String {
        if self.artist.trim().is_empty() {
            self.source.short_badge().to_string()
        } else {
            format!("{} · {}", self.artist.trim(), self.source.short_badge())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Loading,
    Playing,
    Paused,
    Error,
}

/// Snapshot of live audio metrics read lock-free at UI paint cadence (0 allocations).
#[derive(Debug, Clone, Copy, Default)]
pub struct LiveAudioTelemetry {
    /// 8 logarithmic frequency band levels in `0.0..=1.0`.
    pub bands: [f32; 8],
    /// Overall RMS loudness in `0.0..=1.0`.
    #[allow(dead_code)]
    pub rms: f32,
    /// Low-frequency bass beat pulse in `0.0..=1.0`.
    #[allow(dead_code)]
    pub bass: f32,
    /// Current playback position in seconds.
    pub position_secs: f32,
    /// True while OpenPeon / notification voice is actively ducking music.
    pub ducking: bool,
}

/// Global atomic ducking counter incremented by `notifications.rs` whenever a voice clip plays.
static VOICE_DUCK_REFCOUNT: AtomicU32 = AtomicU32::new(0);
static AUTO_DUCK_ENABLED: AtomicBool = AtomicBool::new(true);

/// Lock-free packed telemetry shared between the real-time audio thread and GPUI paint.
pub struct SharedAudioMeter {
    /// 8 packed u8 frequency bands (little-endian: band 0 in low byte .. band 7 in high byte).
    packed_bands: AtomicU64,
    /// Packed (rms: u8 | bass: u8 << 8 | pos_deciseconds: u32 << 16).
    packed_meta: AtomicU64,
    /// Target user volume in `0..=1000` (representing `0.0..=1.0`).
    volume_milli: AtomicU32,
    /// Muted flag.
    muted: AtomicBool,
}

impl SharedAudioMeter {
    pub fn new(initial_volume: f32) -> Self {
        let milli = (initial_volume.clamp(0.0, 1.0) * 1000.0).round() as u32;
        Self {
            packed_bands: AtomicU64::new(0),
            packed_meta: AtomicU64::new(0),
            volume_milli: AtomicU32::new(milli),
            muted: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn store_spectrum(&self, bands: [u8; 8], rms: u8, bass: u8, pos_decisecs: u32) {
        let b = u64::from_le_bytes(bands);
        self.packed_bands.store(b, Ordering::Relaxed);
        let meta = (rms as u64) | ((bass as u64) << 8) | ((pos_decisecs as u64) << 16);
        self.packed_meta.store(meta, Ordering::Relaxed);
    }

    #[inline]
    pub fn clear_spectrum(&self) {
        self.packed_bands.store(0, Ordering::Relaxed);
        let meta = self.packed_meta.load(Ordering::Relaxed);
        self.packed_meta.store(meta & !0xFFFF, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_position_secs(&self, secs: f32) {
        let ds = (secs.max(0.0) * 10.0).round() as u64;
        let meta = self.packed_meta.load(Ordering::Relaxed);
        self.packed_meta
            .store((meta & 0xFFFF) | (ds << 16), Ordering::Relaxed);
    }

    #[inline]
    pub fn set_volume(&self, vol: f32) {
        let milli = (vol.clamp(0.0, 1.0) * 1000.0).round() as u32;
        self.volume_milli.store(milli, Ordering::Relaxed);
    }

    #[inline]
    pub fn volume(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            self.volume_milli.load(Ordering::Relaxed) as f32 / 1000.0
        }
    }

    #[inline]
    pub fn raw_volume(&self) -> f32 {
        self.volume_milli.load(Ordering::Relaxed) as f32 / 1000.0
    }

    #[inline]
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn read_telemetry(&self) -> LiveAudioTelemetry {
        let raw_b = self.packed_bands.load(Ordering::Relaxed).to_le_bytes();
        let meta = self.packed_meta.load(Ordering::Relaxed);
        let mut bands = [0.0_f32; 8];
        for i in 0..8 {
            bands[i] = raw_b[i] as f32 / 255.0;
        }
        let rms = (meta & 0xFF) as f32 / 255.0;
        let bass = ((meta >> 8) & 0xFF) as f32 / 255.0;
        let pos_ds = (meta >> 16) as u32;
        LiveAudioTelemetry {
            bands,
            rms,
            bass,
            position_secs: pos_ds as f32 / 10.0,
            ducking: is_voice_ducking(),
        }
    }
}

pub fn set_auto_duck_enabled(enabled: bool) {
    AUTO_DUCK_ENABLED.store(enabled, Ordering::Relaxed);
}

#[inline]
pub fn is_voice_ducking() -> bool {
    AUTO_DUCK_ENABLED.load(Ordering::Relaxed) && VOICE_DUCK_REFCOUNT.load(Ordering::Relaxed) > 0
}

/// RAII guard acquired by `notifications.rs` while an OpenPeon voice clip plays.
/// Smoothly ducks music by -12 dB in the Rust PCM mixer and restores on drop.
pub struct VoiceDuckGuard {
    active: bool,
}

impl VoiceDuckGuard {
    pub fn acquire() -> Self {
        VOICE_DUCK_REFCOUNT.fetch_add(1, Ordering::Relaxed);
        Self { active: true }
    }
}

impl Drop for VoiceDuckGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = VOICE_DUCK_REFCOUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_sub(1))
            });
            self.active = false;
        }
    }
}

/// Zero-setup built-in coding radio stations (pure Rust HTTPS MP3 streams, no external binaries).
pub fn builtin_radio_presets() -> Vec<Track> {
    vec![
        Track {
            id: "radio:somafm-groovesalad".into(),
            title: "Groove Salad · Ambient & Downtempo".into(),
            artist: "SomaFM".into(),
            source: TrackSourceKind::Radio,
            origin_url: "https://ice2.somafm.com/groovesalad-128-mp3".into(),
            stream_url: Some("https://ice2.somafm.com/groovesalad-128-mp3".into()),
            duration_secs: None,
            is_live: true,
            cover_url: None,
            accent_rgb: Some(0x34D399),
            waveform: Vec::new(),
            preview_url: None,
            http_headers: Vec::new(),
        },
        Track {
            id: "radio:somafm-defcon".into(),
            title: "DEF CON Radio · Hacker Focus".into(),
            artist: "SomaFM".into(),
            source: TrackSourceKind::Radio,
            origin_url: "https://ice2.somafm.com/defcon-128-mp3".into(),
            stream_url: Some("https://ice2.somafm.com/defcon-128-mp3".into()),
            duration_secs: None,
            is_live: true,
            cover_url: None,
            accent_rgb: Some(0xF0B45A),
            waveform: Vec::new(),
            preview_url: None,
            http_headers: Vec::new(),
        },
        Track {
            id: "radio:nightride-synthwave".into(),
            title: "Nightride FM · Synthwave".into(),
            artist: "Nightride".into(),
            source: TrackSourceKind::Radio,
            origin_url: "https://stream.nightride.fm/nightride.mp3".into(),
            stream_url: Some("https://stream.nightride.fm/nightride.mp3".into()),
            duration_secs: None,
            is_live: true,
            cover_url: None,
            accent_rgb: Some(0xEC4899),
            waveform: Vec::new(),
            preview_url: None,
            http_headers: Vec::new(),
        },
        Track {
            id: "radio:somafm-dronezone".into(),
            title: "Drone Zone · Deep Space Focus".into(),
            artist: "SomaFM".into(),
            source: TrackSourceKind::Radio,
            origin_url: "https://ice2.somafm.com/dronezone-128-mp3".into(),
            stream_url: Some("https://ice2.somafm.com/dronezone-128-mp3".into()),
            duration_secs: None,
            is_live: true,
            cover_url: None,
            accent_rgb: Some(0x60A5FA),
            waveform: Vec::new(),
            preview_url: None,
            http_headers: Vec::new(),
        },
    ]
}

/// Formats seconds cleanly as `M:SS` or `H:MM:SS`.
pub fn format_timecode(secs: u32) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
