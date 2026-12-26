//! Persistent pure-Rust audio playback engine for SRV Desktop.
//! - Runs 1 lightweight dedicated audio control thread (0% CPU when stopped/paused)
//! - Decodes MP3, M4A/AAC, FLAC, Ogg Vorbis, WAV natively via `rodio`/`symphonia`
//! - Feeds real-time 8-band spectrum telemetry into lock-free `SharedAudioMeter`
//! - Persists queue, volume, auto-duck, repeat, shuffle & visualizer mode in `~/.config/srv/music.json`

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;

use super::dsp::{extract_waveform_and_duration, SpectrumTapSource};
use super::resolver::{self, ResolveOutcome};
use super::stream::{self, LiveStreamReader};
use super::{
    builtin_radio_presets, set_auto_duck_enabled, set_cookies_browser, CookiesBrowser,
    LiveAudioTelemetry, PlaybackState, RepeatMode, SharedAudioMeter, Track, TrackSourceKind,
    VizMode,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedMusicState {
    volume: f32,
    auto_duck: bool,
    viz_mode: VizMode,
    repeat: RepeatMode,
    shuffle: bool,
    #[serde(default)]
    cookies_browser: CookiesBrowser,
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
    pub current_index: Option<usize>,
    pub playback: PlaybackState,
    pub status_msg: Option<String>,
    pub viz_mode: VizMode,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub auto_duck: bool,
    pub cookies_browser: CookiesBrowser,

    pub search_loading: bool,
    pub search_results: Vec<Track>,
    pub search_error: Option<String>,

    active_cancel: Arc<AtomicBool>,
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
            current_index: persisted.current_index,
            playback: PlaybackState::Stopped,
            status_msg: None,
            viz_mode: persisted.viz_mode,
            repeat: persisted.repeat,
            shuffle: persisted.shuffle,
            auto_duck: persisted.auto_duck,
            cookies_browser: persisted.cookies_browser,
            search_loading: false,
            search_results: Vec::new(),
            search_error: None,
            active_cancel: Arc::new(AtomicBool::new(false)),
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

    pub fn set_track_accent(&mut self, track_id: &str, rgb: u32) -> bool {
        if let Some(t) = self.queue.iter_mut().find(|t| t.id == track_id) {
            if t.accent_rgb != Some(rgb) {
                t.accent_rgb = Some(rgb);
                self.persist();
                return true;
            }
        }
        false
    }

    pub fn submit_input(&mut self, raw: String) {
        let q = raw.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.search_loading = true;
        self.search_error = None;
        self.status_msg = Some("Resolving…".into());
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let outcome = resolver::resolve_input(&q)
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

        let cmd_tx = self.cmd_tx.clone();
        let ui_tx = self.ui_tx.clone();
        let rt = self.rt.clone();
        rt.spawn(async move {
            let resolved = match resolver::ensure_playable_stream(&track).await {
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

            if resolved.source == TrackSourceKind::LocalFile {
                let path = PathBuf::from(&resolved.origin_url);
                let tid = resolved.id.clone();
                let wf_path = path.clone();
                let wf_tx = ui_tx.clone();
                let wf_tid = tid.clone();
                std::thread::spawn(move || {
                    if let Some((wf, dur)) = extract_waveform_and_duration(&wf_path, 48) {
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
                    path,
                });
                return;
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

            // Finite remote track: stream to disk LRU cache (fast HTTP/2, enables 0ms seek & waveform).
            match stream::download_track_to_cache(&resolved.id, &url, cancel.clone()).await {
                Ok(cached_path) => {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let tid = resolved.id.clone();
                    let wf_path = cached_path.clone();
                    let wf_tx = ui_tx.clone();
                    let wf_tid = tid.clone();
                    std::thread::spawn(move || {
                        if let Some((wf, dur)) = extract_waveform_and_duration(&wf_path, 48) {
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
                }
                Err(e) => {
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = ui_tx.send(MusicUpdate::StateChanged {
                            playback: PlaybackState::Error,
                            status: Some(e.to_string()),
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
                        if let Some(idx) = first_idx.or((first_new < self.queue.len()).then_some(first_new)) {
                            self.play_index(idx);
                        }
                    }
                    Ok(ResolveOutcome::SearchResults(results)) => {
                        self.search_error = None;
                        self.status_msg = None;
                        self.search_results = results;
                    }
                    Err(err) => {
                        self.search_error = Some(err);
                        self.status_msg = None;
                    }
                }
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
            let mut active_track_id: Option<String> = None;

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
                let cmd = if active_sink
                    .as_ref()
                    .is_some_and(|s| !s.is_paused() && !s.empty())
                {
                    match cmd_rx.recv_timeout(Duration::from_millis(160)) {
                        Ok(c) => Some(c),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if active_sink.as_ref().is_some_and(|s| s.empty()) {
                                meter.clear_spectrum();
                                if let Some(tid) = active_track_id.take() {
                                    let _ = ui_tx.send(MusicUpdate::TrackFinished { track_id: tid });
                                }
                                active_sink = None;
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
                        if let Some(s) = active_sink.take() {
                            s.stop();
                        }
                        active_output = None;
                        active_track_id = None;
                        meter.clear_spectrum();
                    }
                    EngineCmd::Pause => {
                        if let Some(s) = &active_sink {
                            s.pause();
                        }
                        meter.clear_spectrum();
                    }
                    EngineCmd::Resume => {
                        if let Some(s) = &active_sink {
                            s.play();
                        }
                    }
                    EngineCmd::Seek(pos) => {
                        if let Some(s) = &active_sink {
                            let _ = s.try_seek(pos);
                        }
                    }
                    EngineCmd::PlayFile { track_id, path } => {
                        if let Some(s) = active_sink.take() {
                            s.stop();
                        }
                        let opened = File::open(&path)
                            .map_err(|e| format!("open audio: {e}"))
                            .and_then(|f| {
                                rodio::Decoder::new(BufReader::new(f))
                                    .map_err(|e| format!("decode audio: {e}"))
                            });
                        match opened {
                            Ok(dec) => match ensure_sink(&mut active_output) {
                                Ok(sink) => {
                                    use rodio::Source;
                                    let tap = SpectrumTapSource::new(
                                        dec.convert_samples::<f32>(),
                                        meter.clone(),
                                    );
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
                        if let Some(s) = active_sink.take() {
                            s.stop();
                        }
                        let reader = LiveStreamReader::spawn(&rt, url.clone(), cancel);
                        let ext = stream::guess_audio_ext(&url, None);
                        let dec_res = match ext {
                            "mp3" => rodio::Decoder::new_mp3(reader),
                            "aac" => rodio::Decoder::new_aac(reader),
                            "ogg" => rodio::Decoder::new_vorbis(reader),
                            _ => rodio::Decoder::new(reader),
                        };
                        match dec_res {
                            Ok(dec) => match ensure_sink(&mut active_output) {
                                Ok(sink) => {
                                    use rodio::Source;
                                    let tap = SpectrumTapSource::new(
                                        dec.convert_samples::<f32>(),
                                        meter.clone(),
                                    );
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
