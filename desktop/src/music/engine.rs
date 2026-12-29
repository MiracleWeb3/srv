//! Persistent pure-Rust audio playback engine for SRV Desktop.
//! - Runs 1 lightweight dedicated audio control thread (0% CPU when stopped/paused)
//! - Decodes MP3, M4A/AAC, FLAC, Ogg Vorbis, WAV natively via `rodio`/`symphonia`
//! - Feeds real-time 8-band spectrum telemetry into lock-free `SharedAudioMeter`
//! - Persists queue, volume, auto-duck, repeat, shuffle & visualizer mode in `~/.config/srv/music.json`

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;

use super::decoder::SymphoniaAudioSource;
use super::dsp::{extract_waveform_and_duration_with_hint, SpectrumTapSource};
use super::resolver::{self, ResolveOutcome};
use super::stream::{self, LiveStreamReader};
use super::{
    builtin_radio_presets, set_auto_duck_enabled, set_cookies_browser, CookiesBrowser, DeckLayout,
    DeckTab, LiveAudioTelemetry, PlaybackState, RepeatMode, SearchProvider, SharedAudioMeter,
    Track, TrackSourceKind, VizMode,
};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedMusicState {
    volume: f32,
    auto_duck: bool,
    viz_mode: VizMode,
    repeat: RepeatMode,
    shuffle: bool,
    #[serde(default)]
    cookies_browser: CookiesBrowser,
    #[serde(default = "default_true")]
    autoplay: bool,
    #[serde(default)]
    deck_layout: DeckLayout,
    #[serde(default)]
    search_provider: SearchProvider,
    #[serde(default)]
    liked: Vec<Track>,
    queue: Vec<Track>,
    current_index: Option<usize>,
}

impl Default for PersistedMusicState {
    fn default() -> Self {
        Self {
            volume: 0.65,
            auto_duck: true,
            viz_mode: VizMode::Spectrum,
            repeat: RepeatMode::Queue,
            shuffle: false,
            cookies_browser: CookiesBrowser::Auto,
            autoplay: true,
            deck_layout: DeckLayout::Split,
            search_provider: SearchProvider::All,
            liked: Vec::new(),
            queue: builtin_radio_presets(),
            current_index: None,
        }
    }
}

/// Async UI updates pushed from resolver/engine back to GPUI Workspace.
#[derive(Debug, Clone)]
pub enum MusicUpdate {
    StateChanged {
        playback: PlaybackState,
        status: Option<String>,
        track_id: Option<String>,
    },
    TrackMetadataUpdated {
        track_id: String,
        duration_secs: Option<u32>,
        waveform: Vec<u8>,
        cover_url: Option<String>,
    },
    InputResolved {
        outcome: Result<ResolveOutcome, String>,
    },
    AutoplayLoaded {
        seed_id: String,
        tracks: Vec<Track>,
    },
    TrackPreloaded {
        track_id: String,
    },
    TrackFinished {
        track_id: String,
    },
}

enum EngineCmd {
    PlayFile {
        track_id: String,
        path: PathBuf,
    },
    PlayLiveStream {
        track_id: String,
        url: String,
        cancel: Arc<AtomicBool>,
    },
    Pause,
    Resume,
    Stop,
    Seek(Duration),
}

/// UI-owned state & controller for SRV's native Rust Music Player.
pub struct MusicPlayer {
    rt: Arc<Runtime>,
    pub meter: Arc<SharedAudioMeter>,
    cmd_tx: mpsc::Sender<EngineCmd>,
    ui_tx: tokio_mpsc::UnboundedSender<MusicUpdate>,

    pub queue: Vec<Track>,
    pub liked: Vec<Track>,
    pub autoplay_tracks: Vec<Track>,
    pub current_index: Option<usize>,
    pub playback: PlaybackState,
    pub status_msg: Option<String>,
    pub viz_mode: VizMode,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub auto_duck: bool,
    pub autoplay: bool,
    pub deck_layout: DeckLayout,
    pub deck_tab: DeckTab,
    pub search_provider: SearchProvider,
    pub cookies_browser: CookiesBrowser,
    pub preloaded_track_id: Option<String>,

    pub search_loading: bool,
    pub last_search_query: String,
    pub search_results: Vec<Track>,
    pub search_error: Option<String>,

    active_cancel: Arc<AtomicBool>,
    preload_cancel: Arc<AtomicBool>,
    autoplay_seed_id: Option<String>,
    play_seq: u64,
    rng_state: u64,
}

impl MusicPlayer {
    pub fn new(rt: Arc<Runtime>, ui_tx: tokio_mpsc::UnboundedSender<MusicUpdate>) -> Self {
        let persisted = load_persisted_state();
        set_auto_duck_enabled(persisted.auto_duck);
        set_cookies_browser(persisted.cookies_browser);
        let meter = Arc::new(SharedAudioMeter::new(persisted.volume));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCmd>();

        spawn_audio_thread(rt.clone(), meter.clone(), cmd_rx, ui_tx.clone());

        Self {
            rt,
            meter,
            cmd_tx,
            ui_tx,
            queue: persisted.queue,
            liked: persisted.liked,
            autoplay_tracks: Vec::new(),
            current_index: persisted.current_index,
            playback: PlaybackState::Stopped,
            status_msg: None,
            viz_mode: persisted.viz_mode,
            repeat: persisted.repeat,
            shuffle: persisted.shuffle,
            auto_duck: persisted.auto_duck,
            autoplay: persisted.autoplay,
            deck_layout: persisted.deck_layout,
            deck_tab: DeckTab::Queue,
            search_provider: persisted.search_provider,
            cookies_browser: persisted.cookies_browser,
            preloaded_track_id: None,
            search_loading: false,
            last_search_query: String::new(),
            search_results: Vec::new(),
            search_error: None,
            active_cancel: Arc::new(AtomicBool::new(false)),
            preload_cancel: Arc::new(AtomicBool::new(false)),
            autoplay_seed_id: None,
            play_seq: 0,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|i| self.queue.get(i))
    }

    pub fn telemetry(&self) -> LiveAudioTelemetry {
        self.meter.read_telemetry()
    }

    pub fn is_actively_playing(&self) -> bool {
        matches!(self.playback, PlaybackState::Playing | PlaybackState::Loading)
    }

    pub fn set_volume(&mut self, vol: f32) {
        let v = vol.clamp(0.0, 1.0);
        self.meter.set_muted(false);
        self.meter.set_volume(v);
        self.persist();
    }

    pub fn toggle_mute(&mut self) {
        let m = !self.meter.is_muted();
        self.meter.set_muted(m);
    }

    pub fn toggle_auto_duck(&mut self) {
        self.auto_duck = !self.auto_duck;
        set_auto_duck_enabled(self.auto_duck);
        self.persist();
    }

    pub fn cycle_viz_mode(&mut self) {
        self.viz_mode = self.viz_mode.next();
        self.persist();
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat = self.repeat.next();
        self.persist();
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.persist();
    }

    pub fn cycle_cookies_browser(&mut self) {
        self.cookies_browser = self.cookies_browser.next();
        set_cookies_browser(self.cookies_browser);
        self.persist();
    }

    pub fn set_deck_tab(&mut self, tab: DeckTab) {
        self.deck_tab = tab;
    }

    pub fn set_search_provider(&mut self, provider: SearchProvider) {
        if self.search_provider == provider {
            return;
        }
        self.search_provider = provider;
        self.persist();
        if !self.last_search_query.is_empty()
            && !self.last_search_query.starts_with("http://")
            && !self.last_search_query.starts_with("https://")
        {
            let q = self.last_search_query.clone();
            self.submit_input(q);
        }
    }

    pub fn toggle_deck_layout(&mut self) {
        self.deck_layout = self.deck_layout.toggle();
        self.persist();
    }

    pub fn toggle_autoplay(&mut self) {
        self.autoplay = !self.autoplay;
        self.persist();
        if self.autoplay {
            self.refresh_autoplay(false);
        }
    }

    pub fn is_liked(&self, track_id: &str) -> bool {
        self.liked.iter().any(|t| t.id == track_id)
    }

    pub fn toggle_like_track(&mut self, track: Track) {
        if let Some(pos) = self.liked.iter().position(|t| t.id == track.id) {
            self.liked.remove(pos);
        } else {
            self.liked.insert(0, track);
        }
        self.persist();
    }

    pub fn toggle_like_current(&mut self) {
        if let Some(track) = self.current_track().cloned() {
            self.toggle_like_track(track);
        }
    }

    pub fn next_up_track(&self) -> Option<&Track> {
        let cur = self.current_index?;
        if cur + 1 < self.queue.len() {
            self.queue.get(cur + 1)
        } else if self.autoplay {
            self.autoplay_tracks.first()
        } else {
            None
        }
    }

    pub fn is_track_cached(&self, track: &Track) -> bool {
        if track.source == TrackSourceKind::LocalFile {
            return true;
        }
        if track.is_live {
            return false;
        }
        self.preloaded_track_id.as_deref() == Some(track.id.as_str())
            || stream::find_cached_track(&track.id).is_some()
    }

    pub fn refresh_autoplay(&mut self, force: bool) {
        if !self.autoplay {
            return;
        }
        let Some(cur) = self.current_track().cloned() else {
            return;
        };
        let Some(vid) = resolver::extract_video_id_from_track(&cur) else {
            return;
        };
        if !force
            && self.autoplay_seed_id.as_deref() == Some(vid.as_str())
            && self.autoplay_tracks.len() >= 3
        {
            return;
        }
        self.autoplay_seed_id = Some(vid.clone());
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            if let Ok(tracks) = resolver::fetch_ytm_autoplay(&vid, 8).await {
                let _ = tx.send(MusicUpdate::AutoplayLoaded {
                    seed_id: vid,
                    tracks,
                });
            }
        });
    }

    pub fn maybe_preload_next(&mut self) {
        let Some(next_track) = self.next_up_track().cloned() else {
            return;
        };
        if next_track.is_live || next_track.source == TrackSourceKind::LocalFile {
            return;
        }
        if stream::find_cached_track(&next_track.id).is_some() {
            self.preloaded_track_id = Some(next_track.id);
            return;
        }
        if self.preloaded_track_id.as_deref() == Some(next_track.id.as_str()) {
            return;
        }
        self.preload_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.preload_cancel = cancel.clone();
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            // Brief yield so current track gets full network priority first.
            tokio::time::sleep(Duration::from_secs(2)).await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let cached_ok = if matches!(
                next_track.source,
                TrackSourceKind::YouTubeMusic | TrackSourceKind::YouTube
            ) {
                resolver::download_ytdlp_to_cache(
                    &next_track.origin_url,
                    &next_track.id,
                    cancel.clone(),
                    |_| {},
                )
                .await
                .is_ok()
            } else if let Ok(resolved) = resolver::ensure_playable_stream(&next_track).await {
                if let Some(url) = resolved.stream_url.as_deref() {
                    stream::download_track_to_cache_with_headers(
                        &resolved.id,
                        url,
                        &resolved.http_headers,
                        cancel.clone(),
                        |_| {},
                    )
                    .await
                    .is_ok()
                } else {
                    false
                }
            } else {
                false
            };
            if cached_ok && !cancel.load(Ordering::Relaxed) {
                let _ = tx.send(MusicUpdate::TrackPreloaded {
                    track_id: next_track.id,
                });
            }
        });
    }

    pub fn set_track_accent(&mut self, track_id: &str, rgb: u32) -> bool {
        let mut changed = false;
        if let Some(t) = self.queue.iter_mut().find(|t| t.id == track_id) {
            if t.accent_rgb != Some(rgb) {
                t.accent_rgb = Some(rgb);
                changed = true;
            }
        }
        if let Some(t) = self.liked.iter_mut().find(|t| t.id == track_id) {
            t.accent_rgb = Some(rgb);
        }
        if changed {
            self.persist();
        }
        changed
    }

    pub fn submit_input(&mut self, raw: String) {
        let q = raw.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.last_search_query = q.clone();
        self.search_loading = true;
        self.search_error = None;
        self.status_msg = Some(format!("Searching {}…", self.search_provider.label()));
        let provider = self.search_provider;
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let outcome = resolver::resolve_input_with_provider(&q, provider)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(MusicUpdate::InputResolved { outcome });
        });
    }

    pub fn enqueue_track(&mut self, track: Track, play_now: bool) {
        if let Some(pos) = self.queue.iter().position(|t| t.id == track.id) {
            if play_now {
                self.play_index(pos);
            }
            return;
        }
        self.queue.push(track);
        let idx = self.queue.len() - 1;
        self.persist();
        if play_now {
            self.play_index(idx);
        }
    }

    pub fn remove_queue_index(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return;
        }
        let was_current = self.current_index == Some(idx);
        self.queue.remove(idx);
        if was_current {
            self.stop();
            self.current_index = None;
        } else if let Some(cur) = self.current_index {
            if cur > idx {
                self.current_index = Some(cur - 1);
            }
        }
        self.persist();
    }

    pub fn clear_queue(&mut self) {
        self.stop();
        self.queue.clear();
        self.current_index = None;
        self.persist();
    }

    pub fn restore_radio_presets(&mut self) {
        for preset in builtin_radio_presets() {
            if !self.queue.iter().any(|t| t.id == preset.id) {
                self.queue.push(preset);
            }
        }
        self.persist();
    }

    pub fn toggle_play_pause(&mut self) {
        match self.playback {
            PlaybackState::Playing => {
                self.playback = PlaybackState::Paused;
                self.meter.clear_spectrum();
                let _ = self.cmd_tx.send(EngineCmd::Pause);
            }
            PlaybackState::Paused => {
                self.playback = PlaybackState::Playing;
                let _ = self.cmd_tx.send(EngineCmd::Resume);
            }
            PlaybackState::Stopped | PlaybackState::Error => {
                if let Some(idx) = self.current_index.filter(|&i| i < self.queue.len()) {
                    self.play_index(idx);
                } else if !self.queue.is_empty() {
                    self.play_index(0);
                }
            }
            PlaybackState::Loading => {
                self.stop();
            }
        }
    }

    pub fn stop(&mut self) {
        self.active_cancel.store(true, Ordering::Relaxed);
        self.playback = PlaybackState::Stopped;
        self.status_msg = None;
        self.meter.clear_spectrum();
        self.meter.set_position_secs(0.0);
        let _ = self.cmd_tx.send(EngineCmd::Stop);
    }

    pub fn seek_fraction(&mut self, frac: f32) {
        let Some(track) = self.current_track() else {
            return;
        };
        if track.is_live {
            return;
        }
        let Some(dur) = track.duration_secs.filter(|&d| d > 0) else {
            return;
        };
        let target_secs = (dur as f32 * frac.clamp(0.0, 0.995)).max(0.0);
        self.meter.set_position_secs(target_secs);
        let _ = self
            .cmd_tx
            .send(EngineCmd::Seek(Duration::from_secs_f32(target_secs)));
    }

    pub fn play_next(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.repeat == RepeatMode::One {
            if let Some(idx) = self.current_index {
                self.play_index(idx);
                return;
            }
        }
        let next_idx = if self.shuffle && self.queue.len() > 1 {
            self.rng_state = self
                .rng_state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let mut pick = (self.rng_state as usize) % self.queue.len();
            if Some(pick) == self.current_index {
                pick = (pick + 1) % self.queue.len();
            }
            pick
        } else {
            match self.current_index {
                Some(i) if i + 1 < self.queue.len() => i + 1,
                Some(_) if self.autoplay && !self.autoplay_tracks.is_empty() => {
                    // Pop next unseen track from YouTube Music ∞ Autoplay recommendations.
                    let mut picked = None;
                    while !self.autoplay_tracks.is_empty() {
                        let cand = self.autoplay_tracks.remove(0);
                        if !self.queue.iter().any(|q| q.id == cand.id) {
                            self.queue.push(cand);
                            picked = Some(self.queue.len() - 1);
                            break;
                        }
                    }
                    if let Some(idx) = picked {
                        self.persist();
                        idx
                    } else if self.repeat == RepeatMode::Queue {
                        0
                    } else {
                        self.stop();
                        return;
                    }
                }
                Some(_) if self.repeat == RepeatMode::Queue => 0,
                None => 0,
                _ => {
                    self.stop();
                    return;
                }
            }
        };
        self.play_index(next_idx);
    }

    pub fn play_prev(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.telemetry().position_secs > 4.0 && !self.current_track().is_some_and(|t| t.is_live) {
            self.seek_fraction(0.0);
            return;
        }
        let prev_idx = match self.current_index {
            Some(i) if i > 0 => i - 1,
            _ => self.queue.len() - 1,
        };
        self.play_index(prev_idx);
    }

    pub fn play_index(&mut self, idx: usize) {
        let Some(track) = self.queue.get(idx).cloned() else {
            return;
        };
        self.active_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = cancel.clone();
        self.play_seq = self.play_seq.wrapping_add(1);
        self.current_index = Some(idx);
        self.playback = PlaybackState::Loading;
        self.status_msg = Some(if track.is_live {
            "Connecting stream…".into()
        } else if track.source == TrackSourceKind::LocalFile {
            "Opening file…".into()
        } else {
            "Buffering…".into()
        });
        self.meter.clear_spectrum();
        self.meter.set_position_secs(0.0);
        let _ = self.cmd_tx.send(EngineCmd::Stop);
        self.persist();
        self.refresh_autoplay(false);
        self.maybe_preload_next();

        let cmd_tx = self.cmd_tx.clone();
        let ui_tx = self.ui_tx.clone();
        let rt = self.rt.clone();
        rt.spawn(async move {
            let emit_status = |msg: String| {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                        playback: PlaybackState::Loading,
                        status: Some(msg),
                        track_id: Some(track.id.clone()),
                    });
                }
            };

            let dispatch_cached_file = |cached_path: PathBuf, duration_hint: Option<u32>| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let tid = track.id.clone();
                let wf_path = cached_path.clone();
                let wf_tx = ui_tx.clone();
                let wf_tid = tid.clone();
                std::thread::spawn(move || {
                    if let Some((wf, dur)) =
                        extract_waveform_and_duration_with_hint(&wf_path, 64, duration_hint)
                    {
                        let _ = wf_tx.send(MusicUpdate::TrackMetadataUpdated {
                            track_id: wf_tid,
                            duration_secs: dur,
                            waveform: wf,
                            cover_url: None,
                        });
                    }
                });
                let _ = cmd_tx.send(EngineCmd::PlayFile {
                    track_id: tid,
                    path: cached_path,
                });
            };

            // Fast path 0: local file
            if track.source == TrackSourceKind::LocalFile {
                dispatch_cached_file(PathBuf::from(&track.origin_url), track.duration_secs);
                return;
            }

            // Fast path 1: already cached on disk (0ms network)
            if !track.is_live {
                if let Some(cached) = stream::find_cached_track(&track.id) {
                    dispatch_cached_file(cached, track.duration_secs);
                    return;
                }
            }

            // Fast path 2: YouTube / YouTube Music -> single-step yt-dlp download directly to LRU
            // cache (avoids googlevideo HTTP 403 on separate reqwest fetch & remuxes DASH M4A cleanly).
            // Automatic fallback to SoundCloud exact mirror / Deezer preview if YouTube blocks.
            if !track.is_live
                && matches!(
                    track.source,
                    TrackSourceKind::YouTubeMusic | TrackSourceKind::YouTube
                )
            {
                let yt_err = match resolver::download_ytdlp_to_cache(
                    &track.origin_url,
                    &track.id,
                    cancel.clone(),
                    |msg| emit_status(msg),
                )
                .await
                {
                    Ok(cached_path) => {
                        dispatch_cached_file(cached_path, track.duration_secs);
                        return;
                    }
                    Err(e) => e,
                };
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Ok(mirror) =
                    resolver::resolve_fallback_mirror_with_status(&track, |msg| emit_status(msg))
                        .await
                {
                    if let Some(murl) = mirror.stream_url.as_deref() {
                        if let Ok(cached_path) = stream::download_track_to_cache_with_headers(
                            &track.id,
                            murl,
                            &mirror.http_headers,
                            cancel.clone(),
                            |msg| emit_status(msg),
                        )
                        .await
                        {
                            dispatch_cached_file(
                                cached_path,
                                mirror.duration_secs.or(track.duration_secs),
                            );
                            return;
                        }
                    }
                }
                if !cancel.load(Ordering::Relaxed) {
                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                        playback: PlaybackState::Error,
                        status: Some(format!("Playback unavailable ({yt_err})")),
                        track_id: Some(track.id),
                    });
                }
                return;
            }

            let resolved = match resolver::ensure_playable_stream_with_status(&track, |msg| {
                emit_status(msg);
            })
            .await
            {
                Ok(t) => t,
                Err(e) => {
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = ui_tx.send(MusicUpdate::StateChanged {
                            playback: PlaybackState::Error,
                            status: Some(e.to_string()),
                            track_id: Some(track.id),
                        });
                    }
                    return;
                }
            };
            if cancel.load(Ordering::Relaxed) {
                return;
            }

            if resolved.cover_url.is_some() && resolved.cover_url != track.cover_url {
                let _ = ui_tx.send(MusicUpdate::TrackMetadataUpdated {
                    track_id: resolved.id.clone(),
                    duration_secs: resolved.duration_secs,
                    waveform: Vec::new(),
                    cover_url: resolved.cover_url.clone(),
                });
            }

            let Some(url) = resolved.stream_url.clone() else {
                let _ = ui_tx.send(MusicUpdate::StateChanged {
                    playback: PlaybackState::Error,
                    status: Some("No playable stream URL resolved".into()),
                    track_id: Some(resolved.id),
                });
                return;
            };

            if resolved.is_live {
                let _ = cmd_tx.send(EngineCmd::PlayLiveStream {
                    track_id: resolved.id,
                    url,
                    cancel,
                });
                return;
            }

            // Finite remote track: download direct HTTP audio, ranged googlevideo chunks, or HLS segments.
            match stream::download_track_to_cache_with_headers(
                &resolved.id,
                &url,
                &resolved.http_headers,
                cancel.clone(),
                |msg| emit_status(msg),
            )
            .await
            {
                Ok(cached_path) => {
                    dispatch_cached_file(cached_path, resolved.duration_secs);
                }
                Err(dl_err) => {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    // Closed-loop stream failure recovery (e.g. CDN 403 / expired link): try mirror.
                    if matches!(
                        resolved.source,
                        TrackSourceKind::Spotify
                            | TrackSourceKind::Deezer
                            | TrackSourceKind::AppleMusic
                    ) {
                        if let Ok(mirror) = resolver::resolve_fallback_mirror_with_status(
                            &resolved,
                            |msg| emit_status(msg),
                        )
                        .await
                        {
                            if let Some(murl) = mirror.stream_url.as_deref() {
                                if let Ok(cached_path) =
                                    stream::download_track_to_cache_with_headers(
                                        &resolved.id,
                                        murl,
                                        &mirror.http_headers,
                                        cancel.clone(),
                                        |msg| emit_status(msg),
                                    )
                                    .await
                                {
                                    dispatch_cached_file(
                                        cached_path,
                                        mirror.duration_secs.or(resolved.duration_secs),
                                    );
                                    return;
                                }
                            }
                        }
                    }
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = ui_tx.send(MusicUpdate::StateChanged {
                            playback: PlaybackState::Error,
                            status: Some(dl_err.to_string()),
                            track_id: Some(resolved.id),
                        });
                    }
                }
            }
        });
    }

    pub fn apply_update(&mut self, upd: MusicUpdate) {
        match upd {
            MusicUpdate::StateChanged {
                playback,
                status,
                track_id,
            } => {
                if track_id.is_none()
                    || self.current_track().map(|t| t.id.as_str()) == track_id.as_deref()
                {
                    self.playback = playback;
                    self.status_msg = status;
                }
            }
            MusicUpdate::TrackMetadataUpdated {
                track_id,
                duration_secs,
                waveform,
                cover_url,
            } => {
                if let Some(t) = self.queue.iter_mut().find(|t| t.id == track_id) {
                    if duration_secs.is_some() {
                        t.duration_secs = duration_secs;
                    }
                    if !waveform.is_empty() {
                        t.waveform = waveform;
                    }
                    if cover_url.is_some() {
                        t.cover_url = cover_url;
                    }
                    self.persist();
                }
            }
            MusicUpdate::InputResolved { outcome } => {
                self.search_loading = false;
                match outcome {
                    Ok(ResolveOutcome::Tracks(tracks)) => {
                        self.search_error = None;
                        self.search_results.clear();
                        let first_new = self.queue.len();
                        let mut first_idx = None;
                        for (i, t) in tracks.into_iter().enumerate() {
                            if let Some(existing) = self.queue.iter().position(|q| q.id == t.id) {
                                if i == 0 {
                                    first_idx = Some(existing);
                                }
                            } else {
                                if i == 0 {
                                    first_idx = Some(self.queue.len());
                                }
                                self.queue.push(t);
                            }
                        }
                        self.persist();
                        self.deck_tab = DeckTab::Queue;
                        if let Some(idx) = first_idx.or((first_new < self.queue.len()).then_some(first_new)) {
                            self.play_index(idx);
                        }
                    }
                    Ok(ResolveOutcome::SearchResults(results)) => {
                        self.search_error = None;
                        self.status_msg = None;
                        self.search_results = results;
                        self.deck_tab = DeckTab::Search;
                    }
                    Err(err) => {
                        self.search_error = Some(err);
                        self.status_msg = None;
                    }
                }
            }
            MusicUpdate::AutoplayLoaded { seed_id, tracks } => {
                if self.autoplay_seed_id.as_deref() == Some(seed_id.as_str()) {
                    let existing_ids: std::collections::HashSet<&str> =
                        self.queue.iter().map(|t| t.id.as_str()).collect();
                    self.autoplay_tracks = tracks
                        .into_iter()
                        .filter(|t| !existing_ids.contains(t.id.as_str()))
                        .collect();
                    self.maybe_preload_next();
                }
            }
            MusicUpdate::TrackPreloaded { track_id } => {
                self.preloaded_track_id = Some(track_id);
            }
            MusicUpdate::TrackFinished { track_id } => {
                if self.current_track().map(|t| t.id.as_str()) == Some(track_id.as_str())
                    && self.playback == PlaybackState::Playing
                {
                    self.play_next();
                }
            }
        }
    }

    fn persist(&self) {
        let st = PersistedMusicState {
            volume: self.meter.raw_volume(),
            auto_duck: self.auto_duck,
            viz_mode: self.viz_mode,
            repeat: self.repeat,
            shuffle: self.shuffle,
            cookies_browser: self.cookies_browser,
            autoplay: self.autoplay,
            deck_layout: self.deck_layout,
            search_provider: self.search_provider,
            liked: self.liked.clone(),
            queue: self.queue.clone(),
            current_index: self.current_index,
        };
        let path = stream::music_state_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&st) {
            let _ = std::fs::write(path, json);
        }
    }
}

fn load_persisted_state() -> PersistedMusicState {
    let path = stream::music_state_path();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return PersistedMusicState::default();
    };
    let mut st: PersistedMusicState = serde_json::from_str(&raw).unwrap_or_default();
    if st.queue.is_empty() {
        st.queue = builtin_radio_presets();
    }
    st
}

fn spawn_audio_thread(
    rt: Arc<Runtime>,
    meter: Arc<SharedAudioMeter>,
    cmd_rx: mpsc::Receiver<EngineCmd>,
    ui_tx: tokio_mpsc::UnboundedSender<MusicUpdate>,
) {
    let _ = std::thread::Builder::new()
        .name("srv-music-audio".into())
        .spawn(move || {
            // Keep audio output device warm across track skips (avoids 60-250ms OS device reopen
            // glitches) while releasing cleanly on Stop or when playback finishes.
            let mut active_output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)> = None;
            let mut active_sink: Option<rodio::Sink> = None;
            #[cfg(target_os = "linux")]
            let mut active_pipe: Option<LinuxPipeOutput> = None;
            let mut active_track_id: Option<String> = None;

            let stop_active = |active_sink: &mut Option<rodio::Sink>,
                               #[cfg(target_os = "linux")] active_pipe: &mut Option<LinuxPipeOutput>| {
                if let Some(s) = active_sink.take() {
                    s.stop();
                }
                #[cfg(target_os = "linux")]
                if let Some(p) = active_pipe.take() {
                    p.stop();
                }
            };

            let ensure_sink = |output: &mut Option<(rodio::OutputStream, rodio::OutputStreamHandle)>|
             -> Result<rodio::Sink, String> {
                if let Some((_, handle)) = output.as_ref() {
                    if let Ok(sink) = rodio::Sink::try_new(handle) {
                        return Ok(sink);
                    }
                    // Audio device changed (e.g. Bluetooth headphones switched) — reopen cleanly.
                    *output = None;
                }
                let (stream, handle) = rodio::OutputStream::try_default()
                    .map_err(|e| format!("No audio output device: {e}"))?;
                let sink = rodio::Sink::try_new(&handle)
                    .map_err(|e| format!("Audio sink error: {e}"))?;
                *output = Some((stream, handle));
                Ok(sink)
            };

            loop {
                // Sleep completely (0.0% CPU) when stopped or paused; poll every 160ms only while playing
                // to detect end-of-track cleanly.
                let sink_playing = active_sink
                    .as_ref()
                    .is_some_and(|s| !s.is_paused() && !s.empty());
                #[cfg(target_os = "linux")]
                let pipe_playing = active_pipe.as_ref().is_some_and(|p| p.is_running());
                #[cfg(not(target_os = "linux"))]
                let pipe_playing = false;

                let cmd = if sink_playing || pipe_playing {
                    match cmd_rx.recv_timeout(Duration::from_millis(160)) {
                        Ok(c) => Some(c),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let sink_done = active_sink.as_ref().is_some_and(|s| s.empty());
                            #[cfg(target_os = "linux")]
                            let pipe_done = active_pipe.as_ref().is_some_and(|p| p.is_finished());
                            #[cfg(not(target_os = "linux"))]
                            let pipe_done = false;
                            if sink_done || pipe_done {
                                meter.clear_spectrum();
                                if let Some(tid) = active_track_id.take() {
                                    let _ = ui_tx.send(MusicUpdate::TrackFinished { track_id: tid });
                                }
                                active_sink = None;
                                #[cfg(target_os = "linux")]
                                {
                                    active_pipe = None;
                                }
                            }
                            None
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match cmd_rx.recv() {
                        Ok(c) => Some(c),
                        Err(_) => break,
                    }
                };

                let Some(cmd) = cmd else {
                    continue;
                };

                match cmd {
                    EngineCmd::Stop => {
                        stop_active(
                            &mut active_sink,
                            #[cfg(target_os = "linux")]
                            &mut active_pipe,
                        );
                        active_output = None;
                        active_track_id = None;
                        meter.clear_spectrum();
                    }
                    EngineCmd::Pause => {
                        if let Some(s) = &active_sink {
                            s.pause();
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(p) = &active_pipe {
                            p.set_paused(true);
                        }
                        meter.clear_spectrum();
                    }
                    EngineCmd::Resume => {
                        if let Some(s) = &active_sink {
                            s.play();
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(p) = &active_pipe {
                            p.set_paused(false);
                        }
                    }
                    EngineCmd::Seek(pos) => {
                        if let Some(s) = &active_sink {
                            let _ = s.try_seek(pos);
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(p) = &active_pipe {
                            p.request_seek(pos);
                        }
                    }
                    EngineCmd::PlayFile { track_id, path } => {
                        stop_active(
                            &mut active_sink,
                            #[cfg(target_os = "linux")]
                            &mut active_pipe,
                        );
                        let opened = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            SymphoniaAudioSource::from_file(&path)
                        })) {
                            Ok(res) => res,
                            Err(_) => Err("audio decoder recovered from malformed container".into()),
                        };
                        match opened {
                            Ok(dec) => match ensure_sink(&mut active_output) {
                                Ok(sink) => {
                                    let tap = SpectrumTapSource::new(dec, meter.clone());
                                    sink.append(tap);
                                    sink.play();
                                    active_sink = Some(sink);
                                    active_track_id = Some(track_id.clone());
                                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                                        playback: PlaybackState::Playing,
                                        status: None,
                                        track_id: Some(track_id),
                                    });
                                }
                                Err(e) => {
                                    #[cfg(target_os = "linux")]
                                    if let Ok(pipe_out) = LinuxPipeOutput::spawn(
                                        SpectrumTapSource::new(dec, meter.clone()),
                                    ) {
                                        active_pipe = Some(pipe_out);
                                        active_track_id = Some(track_id.clone());
                                        let _ = ui_tx.send(MusicUpdate::StateChanged {
                                            playback: PlaybackState::Playing,
                                            status: None,
                                            track_id: Some(track_id),
                                        });
                                        continue;
                                    }
                                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                                        playback: PlaybackState::Error,
                                        status: Some(e),
                                        track_id: Some(track_id),
                                    });
                                }
                            },
                            Err(e) => {
                                // Evict corrupt cached file so the next attempt re-downloads cleanly.
                                if path.starts_with(stream::music_cache_dir()) {
                                    let _ = std::fs::remove_file(&path);
                                }
                                let _ = ui_tx.send(MusicUpdate::StateChanged {
                                    playback: PlaybackState::Error,
                                    status: Some(e),
                                    track_id: Some(track_id),
                                });
                            }
                        }
                    }
                    EngineCmd::PlayLiveStream {
                        track_id,
                        url,
                        cancel,
                    } => {
                        stop_active(
                            &mut active_sink,
                            #[cfg(target_os = "linux")]
                            &mut active_pipe,
                        );
                        let ext = stream::guess_audio_ext(&url, None);
                        let dec_res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let reader = LiveStreamReader::spawn(&rt, url.clone(), cancel);
                            SymphoniaAudioSource::from_live_stream(reader, Some(ext))
                        })) {
                            Ok(res) => res,
                            Err(_) => Err("live stream decoder recovered from error".into()),
                        };
                        match dec_res {
                            Ok(dec) => match ensure_sink(&mut active_output) {
                                Ok(sink) => {
                                    let tap = SpectrumTapSource::new(dec, meter.clone());
                                    sink.append(tap);
                                    sink.play();
                                    active_sink = Some(sink);
                                    active_track_id = Some(track_id.clone());
                                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                                        playback: PlaybackState::Playing,
                                        status: None,
                                        track_id: Some(track_id),
                                    });
                                }
                                Err(e) => {
                                    #[cfg(target_os = "linux")]
                                    if let Ok(pipe_out) = LinuxPipeOutput::spawn(
                                        SpectrumTapSource::new(dec, meter.clone()),
                                    ) {
                                        active_pipe = Some(pipe_out);
                                        active_track_id = Some(track_id.clone());
                                        let _ = ui_tx.send(MusicUpdate::StateChanged {
                                            playback: PlaybackState::Playing,
                                            status: None,
                                            track_id: Some(track_id),
                                        });
                                        continue;
                                    }
                                    let _ = ui_tx.send(MusicUpdate::StateChanged {
                                        playback: PlaybackState::Error,
                                        status: Some(e),
                                        track_id: Some(track_id),
                                    });
                                }
                            },
                            Err(e) => {
                                let _ = ui_tx.send(MusicUpdate::StateChanged {
                                    playback: PlaybackState::Error,
                                    status: Some(format!("Stream decode error: {e}")),
                                    track_id: Some(track_id),
                                });
                            }
                        }
                    }
                }
            }
        });
}

/// Linux PipeWire (`pw-cat`) / PulseAudio (`pacat`) raw `f32le` streaming fallback when ALSA
/// (`cpal`/`rodio::OutputStream::try_default`) has no default ALSA plugin or is locked by another app.
#[cfg(target_os = "linux")]
struct LinuxPipeOutput {
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    finished_flag: Arc<AtomicBool>,
    seek_ms: Arc<std::sync::atomic::AtomicI64>,
}

#[cfg(target_os = "linux")]
impl LinuxPipeOutput {
    fn spawn<S>(mut source: SpectrumTapSource<S>) -> Result<Self, String>
    where
        S: rodio::Source<Item = f32> + Send + 'static,
    {
        use rodio::Source;
        use std::io::Write;
        use std::process::{Command, Stdio};

        let sr = source.sample_rate().max(8_000);
        let ch = source.channels().max(1);
        let sr_s = sr.to_string();
        let ch_s = ch.to_string();

        let xdg_rt = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let has_pipewire = std::env::var_os("PIPEWIRE_RUNTIME_DIR").is_some()
            || xdg_rt
                .as_ref()
                .is_some_and(|d| d.join("pipewire-0").exists());
        let has_pulse = std::env::var_os("PULSE_SERVER").is_some()
            || xdg_rt
                .as_ref()
                .is_some_and(|d| d.join("pulse").join("native").exists());

        let mut candidates: Vec<(&str, Vec<&str>)> = Vec::new();
        if has_pipewire {
            candidates.push((
                "pw-cat",
                vec![
                    "--playback",
                    "--raw",
                    "--format=f32",
                    "--rate",
                    &sr_s,
                    "--channels",
                    &ch_s,
                    "-",
                ],
            ));
        }
        if has_pulse {
            candidates.push((
                "pacat",
                vec![
                    "--playback",
                    "--raw",
                    "--format=float32le",
                    "--rate",
                    &sr_s,
                    "--channels",
                    &ch_s,
                ],
            ));
        }
        if candidates.is_empty() {
            return Err("no PipeWire or PulseAudio socket".into());
        }

        let mut child = None;
        for (bin, args) in &candidates {
            if let Ok(c) = Command::new(bin)
                .args(args)
                .env("LC_NUMERIC", "C")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                child = Some(c);
                break;
            }
        }
        let mut child = child.ok_or_else(|| "pw-cat/pacat unavailable".to_string())?;
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            return Err("pipe stdin unavailable".into());
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let paused_flag = Arc::new(AtomicBool::new(false));
        let finished_flag = Arc::new(AtomicBool::new(false));
        let seek_ms = Arc::new(std::sync::atomic::AtomicI64::new(-1));

        let stop_c = stop_flag.clone();
        let pause_c = paused_flag.clone();
        let fin_c = finished_flag.clone();
        let seek_c = seek_ms.clone();

        let _ = std::thread::Builder::new()
            .name("srv-music-pipe".into())
            .spawn(move || {
                let chunk_samples = (ch as usize) * 512;
                let mut byte_buf = Vec::<u8>::with_capacity(chunk_samples * 4);
                loop {
                    if stop_c.load(Ordering::Relaxed) {
                        break;
                    }
                    let req_seek = seek_c.swap(-1, Ordering::AcqRel);
                    if req_seek >= 0 {
                        let _ = source.try_seek(Duration::from_millis(req_seek as u64));
                    }
                    if pause_c.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(30));
                        continue;
                    }
                    byte_buf.clear();
                    for _ in 0..chunk_samples {
                        let Some(sample) = source.next() else {
                            break;
                        };
                        byte_buf.extend_from_slice(&sample.to_le_bytes());
                    }
                    if byte_buf.is_empty() {
                        break;
                    }
                    if stdin.write_all(&byte_buf).is_err() {
                        break;
                    }
                }
                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
                fin_c.store(true, Ordering::Release);
            });

        Ok(Self {
            stop_flag,
            paused_flag,
            finished_flag,
            seek_ms,
        })
    }

    fn stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
    }

    fn set_paused(&self, paused: bool) {
        self.paused_flag.store(paused, Ordering::Release);
    }

    fn request_seek(&self, pos: Duration) {
        self.seek_ms
            .store(pos.as_millis().min(i64::MAX as u128) as i64, Ordering::Release);
    }

    fn is_running(&self) -> bool {
        !self.finished_flag.load(Ordering::Acquire) && !self.paused_flag.load(Ordering::Acquire)
    }

    fn is_finished(&self) -> bool {
        self.finished_flag.load(Ordering::Acquire)
    }
}
