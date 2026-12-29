//! Universal multi-source pure-Rust track & search resolver:
//! - Multi-source parallel search (`All` = SoundCloud + YouTube Music + Deezer + Audius in ~350ms,
//!   or single-provider `SC` / `YTM` / `Deezer` / `Audius` / `Apple`) — zero API keys, zero `yt-dlp`!
//! - Pure-Rust SoundCloud Engine (`api-v2.soundcloud.com`): auto-cached public `client_id`,
//!   track search, playlist/set `/resolve`, and direct progressive/HLS fMP4-AAC/MP3 streaming
//!   (skips encrypted DRM & 30s Go+ snipped previews when full tracks exist).
//! - Pure-Rust YouTube Music Innertube HTTP/2 (`WEB_REMIX`): strict `Songs`-only search, playlists
//!   (`VL...`), and `∞ Autoplay` (`RDAMVM...`). Regular YouTube videos play ONLY by pasted URL.
//! - Pure-Rust Deezer (`api.deezer.com`), Audius (`api.audius.co` direct 320kbps MP3), Apple Music
//!   (`itunes.apple.com`), and Spotify URL/album/playlist embed importer.
//! - Bulletproof cross-source playback failover: if YouTube blocks with a bot/sign-in challenge,
//!   automatically fails over to an exact full-length SoundCloud match in ~250ms instead of hanging.

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::RwLock;

use super::{cookies_browser_mode, stream, CookiesBrowser, SearchProvider, Track, TrackSourceKind};

const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "flac", "wav", "ogg", "oga", "aac"];

/// Preferred format selector: targets codecs natively decoded in Rust by `SymphoniaAudioSource`
/// (AAC/M4A, MP3, Vorbis, FLAC, WAV) — explicitly excludes unplayable WebM/Opus fallback.
const SYMPHONIA_FORMAT: &str =
    "bestaudio[ext=m4a][protocol!=m3u8_native]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/bestaudio[acodec=vorbis]/bestaudio[ext=m4a]";

/// YouTube Music Innertube `Songs` filter params (returns ONLY official music tracks, never YT videos).
const YTM_SONGS_PARAMS: &str = "EgWKAQIIAWoMEAMQBBAJEAoQBRAV";

/// Internal prefix indicating a SoundCloud `api-v2` transcoding URL needing `?client_id=...` resolution.
const SC_TRANSCODE_PREFIX: &str = "sc-transcode:";

/// Classifies live input text for the smart source badge in the Music Deck search bar (default `All`).
#[allow(dead_code)]
pub fn classify_input_badge(raw: &str) -> (&'static str, &'static str, u32) {
    classify_input_badge_for_provider(raw, SearchProvider::All)
}

/// Provider-aware badge classifier: URLs & local paths always auto-detect; free text reflects the active provider.
pub fn classify_input_badge_for_provider(
    raw: &str,
    provider: SearchProvider,
) -> (&'static str, &'static str, u32) {
    let s = raw.trim();
    if s.is_empty() {
        return (provider.badge(), "Search", provider.accent_hex());
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if lower.contains("open.spotify.com/") || lower.contains("spotify.com/") {
            return ("SPOTIFY", "Load", 0x1ED760);
        }
        if lower.contains("soundcloud.com/") || lower.contains("snd.sc/") {
            return ("SOUNDCLOUD", "Load", 0xFF6B2B);
        }
        if lower.contains("deezer.com/") {
            return ("DEEZER", "Load", 0xA855F7);
        }
        if lower.contains("audius.co/") {
            return ("AUDIUS", "Load", 0xCC0FE0);
        }
        if (lower.contains("music.youtube.com/") || lower.contains("youtube.com/"))
            && (lower.contains("/playlist") || lower.contains("list="))
        {
            return ("YTM PLAYLIST", "Load", 0xA855F7);
        }
        if lower.contains("music.youtube.com/") {
            return ("YT MUSIC URL", "Play URL", 0xF08A4B);
        }
        if lower.contains("youtube.com/") || lower.contains("youtu.be/") {
            return ("YT VIDEO URL", "Play URL", 0x60A5FA);
        }
        return ("STREAM URL", "Play URL", 0x38BDF8);
    }
    if s.starts_with("~/")
        || s.starts_with('/')
        || (s.len() >= 3
            && s.as_bytes()[1] == b':'
            && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/'))
    {
        return ("LOCAL FILE", "Open", 0xF0B45A);
    }
    (provider.badge(), "Search", provider.accent_hex())
}

#[derive(Debug, Clone)]
pub enum ResolveOutcome {
    Tracks(Vec<Track>),
    SearchResults(Vec<Track>),
}

/// Classifies user input (URL, local path, or search query) and resolves playable Track(s)
/// using the selected `SearchProvider`. Regular YouTube videos are allowed ONLY by pasted URL.
pub async fn resolve_input_with_provider(
    raw_input: &str,
    provider: SearchProvider,
) -> Result<ResolveOutcome> {
    let input = raw_input.trim();
    if input.is_empty() {
        return Err(anyhow!("Enter a song name or paste a URL"));
    }

    // 1. Local file or folder path
    let path = expand_home(input);
    if path.exists() {
        let tracks = scan_local_path(&path)?;
        if tracks.is_empty() {
            return Err(anyhow!("No supported audio files found at {}", path.display()));
        }
        return Ok(ResolveOutcome::Tracks(tracks));
    }

    // 2. HTTP(S) URLs (Spotify, SoundCloud, Deezer, Audius, YouTube Music, YouTube Video, Radio)
    if input.starts_with("http://") || input.starts_with("https://") {
        let lower = input.to_ascii_lowercase();
        if lower.contains("open.spotify.com/") || lower.contains("spotify.com/") {
            let tracks = resolve_spotify_url(input).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("soundcloud.com/") || lower.contains("snd.sc/") {
            if let Ok(tracks) = resolve_soundcloud_url(input).await {
                if !tracks.is_empty() {
                    return Ok(ResolveOutcome::Tracks(tracks));
                }
            }
            let tracks = resolve_via_ytdlp(input, TrackSourceKind::SoundCloud).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("deezer.com/") {
            let tracks = resolve_deezer_url(input).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("audius.co/") {
            let tracks = resolve_audius_url(input).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("music.youtube.com/")
            || lower.contains("youtube.com/")
            || lower.contains("youtu.be/")
        {
            if let Some(list_id) = extract_playlist_id(input) {
                if let Ok(tracks) = fetch_ytm_playlist(&list_id).await {
                    if !tracks.is_empty() {
                        return Ok(ResolveOutcome::Tracks(tracks));
                    }
                }
            }
            let src = if lower.contains("music.youtube.com/") {
                TrackSourceKind::YouTubeMusic
            } else {
                TrackSourceKind::YouTube
            };
            let tracks = resolve_via_ytdlp(input, src).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        let track = resolve_direct_url(input).await?;
        return Ok(ResolveOutcome::Tracks(vec![track]));
    }

    // 3. Free-text query -> multi-source pure-Rust search (never spawns yt-dlp, never returns YT videos)
    let results = search_music_provider(input, provider).await?;
    Ok(ResolveOutcome::SearchResults(results))
}

#[allow(dead_code)]
pub async fn resolve_input(raw_input: &str) -> Result<ResolveOutcome> {
    resolve_input_with_provider(raw_input, SearchProvider::All).await
}

/// Runs pure-Rust search against one provider or all providers concurrently (`SearchProvider::All`).
pub async fn search_music_provider(query: &str, provider: SearchProvider) -> Result<Vec<Track>> {
    match provider {
        SearchProvider::All => search_all_providers(query).await,
        SearchProvider::SoundCloud => search_soundcloud_tracks(query, 14).await,
        SearchProvider::YouTubeMusic => search_ytm_songs(query, 14).await,
        SearchProvider::Deezer => search_deezer_tracks(query, 14).await,
        SearchProvider::Audius => search_audius_tracks(query, 14).await,
        SearchProvider::AppleMusic => search_apple_music_tracks(query, 14).await,
    }
}

/// Fans out concurrently across SoundCloud + YouTube Music + Deezer + Audius in ~350ms wall time,
/// interleaving the best results with crisp source badges (`SC` / `YTM` / `DZ` / `AUD`).
pub async fn search_all_providers(query: &str) -> Result<Vec<Track>> {
    let (sc_res, ytm_res, dz_res, aud_res) = tokio::join!(
        search_soundcloud_tracks(query, 8),
        search_ytm_songs(query, 8),
        search_deezer_tracks(query, 6),
        search_audius_tracks(query, 4),
    );

    let lists = [
        sc_res.unwrap_or_default(),
        ytm_res.unwrap_or_default(),
        dz_res.unwrap_or_default(),
        aud_res.unwrap_or_default(),
    ];

    let mut out = Vec::with_capacity(20);
    let mut seen_ids: HashSet<String> = HashSet::new();
    let max_len = lists.iter().map(Vec::len).max().unwrap_or(0);
    for idx in 0..max_len {
        for list in &lists {
            if let Some(tr) = list.get(idx) {
                if seen_ids.insert(tr.id.clone()) {
                    out.push(tr.clone());
                    if out.len() >= 20 {
                        return Ok(out);
                    }
                }
            }
        }
    }

    if out.is_empty() {
        // Last resort: try Apple Music catalog
        if let Ok(am) = search_apple_music_tracks(query, 10).await {
            if !am.is_empty() {
                return Ok(am);
            }
        }
        return Err(anyhow!(
            "No songs found for \"{query}\" across SoundCloud, YT Music, Deezer & Audius"
        ));
    }
    Ok(out)
}

/// Ensures a track has a fresh direct playable `stream_url` (or local path) right before playback,
/// reporting live status milestones and failing over transparently to SoundCloud if YouTube blocks.
pub async fn ensure_playable_stream(track: &Track) -> Result<Track> {
    ensure_playable_stream_with_status(track, |_| {}).await
}

pub async fn ensure_playable_stream_with_status<F>(
    track: &Track,
    mut on_status: F,
) -> Result<Track>
where
    F: FnMut(String),
{
    if track.source == TrackSourceKind::LocalFile {
        return Ok(track.clone());
    }
    if track.is_live {
        let mut t = track.clone();
        if t.stream_url.is_none() {
            t.stream_url = Some(track.origin_url.clone());
        }
        return Ok(t);
    }
    if stream::find_cached_track(&track.id).is_some() {
        return Ok(track.clone());
    }

    // 1. Audius direct 320kbps MP3 stream (100% pure Rust, zero yt-dlp)
    if track.source == TrackSourceKind::Audius {
        let mut out = track.clone();
        if out.stream_url.is_none() {
            if let Some(aud_id) = track.id.strip_prefix("aud:") {
                out.stream_url = Some(format!("https://api.audius.co/v1/tracks/{aud_id}/stream"));
            }
        }
        if out.stream_url.is_some() {
            on_status("Connecting Audius…".into());
            return Ok(out);
        }
    }

    // 2. SoundCloud pure-Rust transcoding resolution (~50ms, zero yt-dlp, zero bot-checks)
    if track.source == TrackSourceKind::SoundCloud {
        on_status("Resolving SoundCloud…".into());
        if let Some(transcode_url) = track
            .stream_url
            .as_deref()
            .and_then(|u| u.strip_prefix(SC_TRANSCODE_PREFIX))
        {
            if let Ok(signed_url) = resolve_sc_transcoding_url(transcode_url).await {
                let mut out = track.clone();
                out.stream_url = Some(signed_url);
                out.http_headers = browser_headers("https://soundcloud.com/");
                return Ok(out);
            }
        }
        if let Ok(resolved_sc) = resolve_soundcloud_track_stream(&track.origin_url).await {
            let mut out = track.clone();
            out.stream_url = resolved_sc.stream_url;
            out.http_headers = browser_headers("https://soundcloud.com/");
            if out.duration_secs.is_none() {
                out.duration_secs = resolved_sc.duration_secs;
            }
            if out.cover_url.is_none() {
                out.cover_url = resolved_sc.cover_url;
            }
            return Ok(out);
        }
        // Fallback: re-match by title/artist on SoundCloud if permalink changed
        if let Ok(matched) =
            find_best_soundcloud_full_match(&track.title, &track.artist, track.duration_secs).await
        {
            let mut out = track.clone();
            out.stream_url = matched.stream_url;
            out.http_headers = browser_headers("https://soundcloud.com/");
            return Ok(out);
        }
        return Err(anyhow!(
            "SoundCloud stream unavailable (track may be Go+ / DRM-only)"
        ));
    }

    // 3. Direct non-expiring HTTP audio URLs
    if let Some(ref direct) = track.stream_url {
        if track.source == TrackSourceKind::DirectUrl {
            return Ok(track.clone());
        }
        if !direct.starts_with(SC_TRANSCODE_PREFIX)
            && !direct.contains("youtube.com/watch")
            && !direct.contains("youtu.be/")
            && !direct.contains("open.spotify.com/")
            && !direct.contains("soundcloud.com/")
            && !direct.contains("deezer.com/")
        {
            return Ok(track.clone());
        }
    }

    // 4. Catalog tracks (Spotify / Deezer / Apple Music):
    //    Tier A: Pure-Rust SoundCloud exact full-track match (~250ms, 0 yt-dlp, 0 YouTube bot-checks!)
    //    Tier B: Fast YouTube Music via yt-dlp (bounded timeout)
    //    Tier C: Pure-Rust Audius match
    //    Tier D: Official 30s preview URL (Deezer / Apple) so it never hangs or fails silently.
    if matches!(
        track.source,
        TrackSourceKind::Spotify | TrackSourceKind::Deezer | TrackSourceKind::AppleMusic
    ) {
        on_status("Matching full track on SoundCloud…".into());
        if let Ok(sc_match) =
            find_best_soundcloud_full_match(&track.title, &track.artist, track.duration_secs).await
        {
            let mut out = track.clone();
            out.stream_url = sc_match.stream_url;
            out.http_headers = browser_headers("https://soundcloud.com/");
            if out.duration_secs.is_none() {
                out.duration_secs = sc_match.duration_secs;
            }
            if out.cover_url.is_none() {
                out.cover_url = sc_match.cover_url;
            }
            return Ok(out);
        }

        let clean_q = clean_search_query(&track.artist, &track.title);
        on_status("Matching on YouTube Music…".into());
        if let Ok(songs) = search_ytm_songs(&clean_q, 1).await {
            if let Some(matched) = songs.into_iter().next() {
                if let Ok(yt_res) = extract_ytdlp_stream(&matched.origin_url).await {
                    let mut out = track.clone();
                    out.stream_url = yt_res.stream_url;
                    out.http_headers = yt_res.http_headers;
                    if out.duration_secs.is_none() {
                        out.duration_secs = matched.duration_secs.or(yt_res.duration_secs);
                    }
                    if out.cover_url.is_none() {
                        out.cover_url = matched.cover_url.or(yt_res.cover_url);
                    }
                    return Ok(out);
                }
            }
        }

        if let Some(preview) = track.preview_url.clone().filter(|u| !u.is_empty()) {
            on_status("Playing 30s preview (full stream unavailable)…".into());
            let mut out = track.clone();
            out.stream_url = Some(preview);
            out.duration_secs = Some(30);
            return Ok(out);
        }

        return Err(anyhow!(
            "No playable mirror found for \"{}\" (try SoundCloud or set YT cookies)",
            track.title
        ));
    }

    // 5. YouTube Music / YouTube Video:
    //    Try fast yt-dlp first; if YouTube blocks (bot-check / 403 / timeout / missing yt-dlp),
    //    automatically fail over to pure-Rust SoundCloud exact full-track match (~250ms)!
    on_status("Loading YouTube audio…".into());
    match extract_ytdlp_stream(&track.origin_url).await {
        Ok(yt_res) => {
            let mut out = track.clone();
            out.stream_url = yt_res.stream_url;
            out.http_headers = yt_res.http_headers;
            if out.duration_secs.is_none() {
                out.duration_secs = yt_res.duration_secs;
            }
            if out.cover_url.is_none() {
                out.cover_url = yt_res.cover_url;
            }
            Ok(out)
        }
        Err(yt_err) => resolve_fallback_mirror_with_status(track, on_status)
            .await
            .map_err(|_| {
                anyhow!(
                    "YouTube blocked ({yt_err}) & no SoundCloud mirror found — click 'YT: Auto' to pick browser cookies or search SC"
                )
            }),
    }
}

/// Cross-source fallback resolver (pure-Rust SoundCloud exact full-track match -> Deezer 30s preview).
/// Called when YouTube extraction or CDN streaming fails so playback recovers automatically.
pub async fn resolve_fallback_mirror_with_status<F>(
    track: &Track,
    mut on_status: F,
) -> Result<Track>
where
    F: FnMut(String),
{
    on_status("Switching to SoundCloud mirror…".into());
    if let Ok(sc_match) =
        find_best_soundcloud_full_match(&track.title, &track.artist, track.duration_secs).await
    {
        let mut out = track.clone();
        out.stream_url = sc_match.stream_url;
        out.http_headers = browser_headers("https://soundcloud.com/");
        if out.duration_secs.is_none() {
            out.duration_secs = sc_match.duration_secs;
        }
        if out.cover_url.is_none() {
            out.cover_url = sc_match.cover_url;
        }
        return Ok(out);
    }
    if let Ok(dz_hits) =
        search_deezer_tracks(&clean_search_query(&track.artist, &track.title), 1).await
    {
        if let Some(dz) = dz_hits.into_iter().next() {
            if let Some(prev) = dz.preview_url {
                on_status("Playing 30s Deezer preview…".into());
                let mut out = track.clone();
                out.stream_url = Some(prev);
                out.http_headers.clear();
                out.duration_secs = Some(30);
                return Ok(out);
            }
        }
    }
    Err(anyhow!(
        "No playable mirror found for \"{}\"",
        track.title
    ))
}

/// Downloads a YouTube / YouTube Music URL directly into the local music LRU cache via `yt-dlp`
/// in a single process (avoids 2-step `--dump-json` + separate HTTP connection, remuxes DASH M4A
/// into clean seekable `isom` M4A, and sidesteps googlevideo IP/TLS/range 403 rejections).
pub async fn download_ytdlp_to_cache<F>(
    origin_url: &str,
    origin_key: &str,
    cancel: Arc<AtomicBool>,
    mut on_status: F,
) -> Result<PathBuf>
where
    F: FnMut(String),
{
    if let Some(existing) = stream::find_cached_track(origin_key) {
        return Ok(existing);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }

    on_status("Loading YouTube audio…".into());
    let mut ytdlp = ensure_ytdlp_binary().await?;
    let dir = stream::music_cache_dir();
    std::fs::create_dir_all(&dir).context("create music cache dir")?;

    let hash = stream::cache_key_for_url(origin_key);
    let prefix = format!("{hash}.ytpart.");
    let out_tpl = dir.join(format!("{prefix}%(ext)s"));
    let out_tpl_str = out_tpl.to_string_lossy().to_string();

    let mode = cookies_browser_mode();
    if let Some(browser) = mode.ytdlp_arg() {
        match run_ytdlp_download_attempt(
            &ytdlp,
            origin_url,
            &dir,
            &prefix,
            &hash,
            &out_tpl_str,
            Some(browser),
            22,
            &cancel,
            &mut on_status,
        )
        .await
        {
            Ok(path) => return Ok(path),
            Err((brief, full)) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(anyhow!("cancelled"));
                }
                let low = full.to_ascii_lowercase();
                if low.contains("could not find") || low.contains("cookie") {
                    if let Ok(path) = run_ytdlp_download_attempt(
                        &ytdlp,
                        origin_url,
                        &dir,
                        &prefix,
                        &hash,
                        &out_tpl_str,
                        None,
                        20,
                        &cancel,
                        &mut on_status,
                    )
                    .await
                    {
                        return Ok(path);
                    }
                }
                return Err(anyhow!("{brief}"));
            }
        }
    }

    let (first_brief, first_full) = match run_ytdlp_download_attempt(
        &ytdlp,
        origin_url,
        &dir,
        &prefix,
        &hash,
        &out_tpl_str,
        None,
        22,
        &cancel,
        &mut on_status,
    )
    .await
    {
        Ok(path) => return Ok(path),
        Err(e) => e,
    };

    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }

    // If a previously cached local yt-dlp binary is outdated (>24h) and YouTube returned 403/nsig/format error,
    // refresh yt-dlp once per session and retry cleanly before failing over to SoundCloud.
    let low_err = first_full.to_ascii_lowercase();
    if low_err.contains("403")
        || low_err.contains("format is not available")
        || low_err.contains("nsig")
        || low_err.contains("signature")
    {
        if let Some(fresh_bin) = maybe_refresh_managed_ytdlp(&ytdlp).await {
            ytdlp = fresh_bin;
            on_status("Updating YouTube extractor…".into());
            if let Ok(path) = run_ytdlp_download_attempt(
                &ytdlp,
                origin_url,
                &dir,
                &prefix,
                &hash,
                &out_tpl_str,
                None,
                22,
                &cancel,
                &mut on_status,
            )
            .await
            {
                return Ok(path);
            }
        }
    }

    if mode == CookiesBrowser::Auto && is_yt_auth_or_bot_error(&first_full) {
        let best_browser = last_working_cookie_browser()
            .lock()
            .ok()
            .and_then(|g| *g)
            .or_else(|| detect_installed_cookie_browsers().into_iter().next());
        if let Some(browser) = best_browser {
            on_status("Retrying with browser session…".into());
            if let Ok(path) = run_ytdlp_download_attempt(
                &ytdlp,
                origin_url,
                &dir,
                &prefix,
                &hash,
                &out_tpl_str,
                Some(browser),
                18,
                &cancel,
                &mut on_status,
            )
            .await
            {
                if let Ok(mut g) = last_working_cookie_browser().lock() {
                    *g = Some(browser);
                }
                return Ok(path);
            }
        }
    }

    Err(anyhow!("{first_brief}"))
}

fn cleanup_yt_parts(cache_dir: &Path, pfx: &str) {
    if let Ok(rd) = std::fs::read_dir(cache_dir) {
        for ent in rd.flatten() {
            if let Some(name) = ent.file_name().to_str() {
                if name.starts_with(pfx) {
                    let _ = std::fs::remove_file(ent.path());
                }
            }
        }
    }
}

fn current_yt_part_bytes(cache_dir: &Path, pfx: &str) -> u64 {
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let s = name.to_str()?;
            if s.starts_with(pfx) {
                e.metadata().ok().filter(|m| m.is_file()).map(|m| m.len())
            } else {
                None
            }
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
async fn run_ytdlp_download_attempt<F>(
    bin: &Path,
    origin_url: &str,
    cache_dir: &Path,
    pfx: &str,
    hash: &str,
    out_tpl: &str,
    cookie_browser: Option<&str>,
    stall_timeout_secs: u64,
    cancel: &Arc<AtomicBool>,
    on_status: &mut F,
) -> std::result::Result<PathBuf, (String, String)>
where
    F: FnMut(String),
{
    cleanup_yt_parts(cache_dir, pfx);
    let mut args: Vec<String> = Vec::with_capacity(14);
    if let Some(b) = cookie_browser {
        args.push("--cookies-from-browser".into());
        args.push(b.to_string());
    }
    args.extend([
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--no-part".into(),
        "--force-overwrites".into(),
        "-f".into(),
        SYMPHONIA_FORMAT.into(),
        "-o".into(),
        out_tpl.to_string(),
        origin_url.to_string(),
    ]);

    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| (format!("spawn yt-dlp: {e}"), String::new()))?;

    let started = tokio::time::Instant::now();
    let hard_deadline = started + Duration::from_secs(180);
    let mut last_activity = started;
    let mut last_bytes: u64 = 0;
    let mut last_reported_bytes: u64 = 0;
    let mut tick_count: u32 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            cleanup_yt_parts(cache_dir, pfx);
            return Err(("cancelled".into(), String::new()));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut err_buf = Vec::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = tokio::io::AsyncReadExt::read_to_end(&mut se, &mut err_buf).await;
                }
                if !status.success() {
                    cleanup_yt_parts(cache_dir, pfx);
                    let full = String::from_utf8_lossy(&err_buf).into_owned();
                    let brief = full
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("YouTube download failed")
                        .to_string();
                    return Err((brief, full));
                }
                break;
            }
            Ok(None) => {
                let now = tokio::time::Instant::now();
                tick_count = tick_count.wrapping_add(1);
                if tick_count % 3 == 0 {
                    let cur = current_yt_part_bytes(cache_dir, pfx);
                    if cur > last_bytes {
                        last_bytes = cur;
                        last_activity = now;
                        if cur >= last_reported_bytes + 512 * 1024 {
                            last_reported_bytes = cur;
                            let mb = cur as f64 / (1024.0 * 1024.0);
                            on_status(format!("Buffering {mb:.1} MB…"));
                        }
                    }
                }
                if now >= hard_deadline
                    || now.duration_since(last_activity)
                        >= Duration::from_secs(stall_timeout_secs)
                {
                    let _ = child.kill().await;
                    cleanup_yt_parts(cache_dir, pfx);
                    return Err((
                        format!("YouTube download stalled ({stall_timeout_secs}s)"),
                        String::new(),
                    ));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(e) => {
                cleanup_yt_parts(cache_dir, pfx);
                return Err((format!("wait yt-dlp: {e}"), String::new()));
            }
        }
    }

    let found = std::fs::read_dir(cache_dir)
        .ok()
        .and_then(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(pfx))
                        && p.metadata().is_ok_and(|m| m.is_file() && m.len() > 2048)
                })
        })
        .ok_or_else(|| ("YouTube download produced no audio file".into(), String::new()))?;

    let mut head = [0u8; 16];
    let head_len = std::fs::File::open(&found)
        .ok()
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head).ok())
        .unwrap_or(0);
    let ext = stream::sniff_audio_ext_from_bytes(&head[..head_len])
        .or_else(|| {
            found
                .extension()
                .and_then(|e| e.to_str())
                .and_then(|e| match e.to_ascii_lowercase().as_str() {
                    "m4a" | "mp4" => Some("m4a"),
                    "mp3" => Some("mp3"),
                    "ogg" | "oga" => Some("ogg"),
                    "flac" => Some("flac"),
                    "wav" => Some("wav"),
                    "aac" => Some("aac"),
                    _ => None,
                })
        })
        .unwrap_or("m4a");
    let final_path = cache_dir.join(format!("{hash}.{ext}"));
    std::fs::rename(&found, &final_path)
        .map_err(|e| (format!("commit cached audio: {e}"), String::new()))?;
    stream::evict_music_cache();
    Ok(final_path)
}

fn browser_headers(referer: &str) -> Vec<(String, String)> {
    vec![
        ("User-Agent".into(), stream::BROWSER_USER_AGENT.into()),
        ("Referer".into(), referer.into()),
    ]
}

fn primary_artist_name(artist: &str) -> &str {
    artist
        .split(['·', '•', '|'])
        .next()
        .map(str::trim)
        .unwrap_or("")
}

fn clean_search_query(artist: &str, title: &str) -> String {
    let a = primary_artist_name(artist);
    let t = title.trim();
    if a.is_empty()
        || a.eq_ignore_ascii_case("spotify")
        || a.eq_ignore_ascii_case("youtube music")
        || a.eq_ignore_ascii_case("deezer")
        || a.eq_ignore_ascii_case("soundcloud")
        || t.to_ascii_lowercase().contains(&a.to_ascii_lowercase())
    {
        t.to_string()
    } else {
        format!("{a} {t}")
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust SoundCloud Engine (`api-v2.soundcloud.com`)
// ---------------------------------------------------------------------------

fn sc_client_id_cache() -> &'static RwLock<Option<String>> {
    static CACHE: OnceLock<RwLock<Option<String>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

async fn get_soundcloud_client_id(force_refresh: bool) -> Result<String> {
    if !force_refresh {
        if let Some(cached) = sc_client_id_cache().read().await.clone() {
            return Ok(cached);
        }
    }
    let client = stream::shared_http_client();
    let html = client
        .get("https://soundcloud.com")
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("fetch soundcloud homepage")?
        .error_for_status()?
        .text()
        .await?;

    let mut script_urls: Vec<String> = Vec::new();
    let mut rest = html.as_str();
    while let Some(idx) = rest.find("https://a-v2.sndcdn.com/assets/") {
        let tail = &rest[idx..];
        if let Some(end) = tail.find('"') {
            let candidate = &tail[..end];
            if candidate.ends_with(".js") {
                script_urls.push(candidate.to_string());
            }
            rest = &tail[end..];
        } else {
            break;
        }
    }

    for js_url in script_urls.into_iter().rev().take(8) {
        let Ok(resp) = client.get(&js_url).timeout(Duration::from_secs(6)).send().await else {
            continue;
        };
        let Ok(js) = resp.text().await else {
            continue;
        };
        if let Some(cid) = extract_sc_client_id(&js) {
            *sc_client_id_cache().write().await = Some(cid.clone());
            return Ok(cid);
        }
    }
    Err(anyhow!("Could not discover SoundCloud public client_id"))
}

pub(crate) fn extract_sc_client_id(js: &str) -> Option<String> {
    for needle in ["client_id:\"", "client_id=\"", "\"client_id\":\""] {
        let mut rest = js;
        while let Some(idx) = rest.find(needle) {
            let after = &rest[idx + needle.len()..];
            if let Some(end) = after.find('"') {
                let cand = &after[..end];
                if (20..=48).contains(&cand.len())
                    && cand.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                {
                    return Some(cand.to_string());
                }
            }
            rest = after;
        }
    }
    None
}

async fn sc_api_get_json(url_without_cid: &str) -> Result<serde_json::Value> {
    let client = stream::shared_http_client();
    for attempt in 0..2 {
        let cid = get_soundcloud_client_id(attempt > 0).await?;
        let sep = if url_without_cid.contains('?') { '&' } else { '?' };
        let full = format!("{url_without_cid}{sep}client_id={cid}");
        let resp = client
            .get(&full)
            .header("Origin", "https://soundcloud.com")
            .header("Referer", "https://soundcloud.com/")
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .context("SoundCloud API request failed")?;
        if (resp.status() == reqwest::StatusCode::UNAUTHORIZED
            || resp.status() == reqwest::StatusCode::FORBIDDEN)
            && attempt == 0
        {
            continue;
        }
        if !resp.status().is_success() {
            return Err(anyhow!("SoundCloud API HTTP {}", resp.status()));
        }
        return resp
            .json::<serde_json::Value>()
            .await
            .context("parse SoundCloud JSON");
    }
    Err(anyhow!("SoundCloud API unauthorized after client_id refresh"))
}

/// Picks the best unencrypted Symphonia-playable transcoding from a SoundCloud track object.
/// Returns `(transcoding_url, is_snipped)` — never picks DRM `cbc-encrypted-hls` / `ctr-encrypted-hls`.
fn pick_sc_transcoding(item: &serde_json::Value) -> Option<(String, bool)> {
    let transcodings = item.pointer("/media/transcodings")?.as_array()?;
    let mut best: Option<(i32, String, bool)> = None;

    for t in transcodings {
        let Some(url) = t.get("url").and_then(|v| v.as_str()).filter(|u| !u.is_empty()) else {
            continue;
        };
        let proto = t
            .pointer("/format/protocol")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mime = t
            .pointer("/format/mime_type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let snipped = t.get("snipped").and_then(|v| v.as_bool()).unwrap_or(false);

        // Reject DRM-encrypted HLS streams that Symphonia cannot decrypt.
        if proto.contains("encrypted") {
            continue;
        }
        // Only accept MP3 or MP4/AAC containers (exclude Opus/OGG which Symphonia lacks Opus for).
        let is_mp3 = mime.contains("audio/mpeg") && !mime.contains("mpegurl");
        let is_aac = mime.contains("audio/mp4") || mime.contains("mp4a") || mime.contains("aac");
        if !is_mp3 && !is_aac {
            continue;
        }

        let mut score = 0i32;
        if !snipped {
            score += 1000;
        }
        if proto == "progressive" && is_mp3 {
            score += 300;
        } else if proto == "hls" && is_aac {
            score += 260;
        } else if proto == "hls" && is_mp3 {
            score += 220;
        } else {
            score += 100;
        }
        if t.get("preset").and_then(|v| v.as_str()) == Some("aac_160k") {
            score += 40;
        }
        if best.as_ref().is_none_or(|(bs, _, _)| score > *bs) {
            best = Some((score, url.to_string(), snipped));
        }
    }

    best.map(|(_, u, sn)| (u, sn))
}

fn sc_item_to_track(item: &serde_json::Value) -> Option<(Track, bool)> {
    let title = item.get("title")?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let (transcode_url, snipped) = pick_sc_transcoding(item)?;
    let numeric_id = item
        .get("id")
        .and_then(|v| v.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| stream::cache_key_for_url(title));
    let artist = item
        .pointer("/user/username")
        .and_then(|v| v.as_str())
        .unwrap_or("SoundCloud")
        .trim();
    let permalink = item
        .get("permalink_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let dur_ms = item
        .get("duration")
        .and_then(|v| v.as_u64())
        .or_else(|| item.get("full_duration").and_then(|v| v.as_u64()));
    let cover_url = item
        .get("artwork_url")
        .and_then(|v| v.as_str())
        .or_else(|| item.pointer("/user/avatar_url").and_then(|v| v.as_str()))
        .filter(|u| !u.is_empty())
        .map(|u| u.replace("-large.", "-t500x500."));

    Some((
        Track {
            id: format!("sc:{numeric_id}"),
            title: title.to_string(),
            artist: artist.to_string(),
            source: TrackSourceKind::SoundCloud,
            origin_url: if permalink.is_empty() {
                format!("https://soundcloud.com/tracks/{numeric_id}")
            } else {
                permalink
            },
            stream_url: Some(format!("{SC_TRANSCODE_PREFIX}{transcode_url}")),
            duration_secs: dur_ms.map(|ms| (ms / 1000) as u32),
            is_live: false,
            cover_url,
            accent_rgb: Some(TrackSourceKind::SoundCloud.accent_hex()),
            waveform: Vec::new(),
            preview_url: None,
            http_headers: Vec::new(),
        },
        snipped,
    ))
}

/// Pure-Rust SoundCloud track search (~150ms, skips DRM-only & demotes 30s Go+ snipped previews).
pub async fn search_soundcloud_tracks(query: &str, limit: usize) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let fetch_limit = (limit * 2).clamp(10, 30);
    let url = format!(
        "https://api-v2.soundcloud.com/search/tracks?q={encoded}&limit={fetch_limit}"
    );
    let root = sc_api_get_json(&url).await?;
    let col = root
        .get("collection")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("No SoundCloud results"))?;

    let mut full_tracks = Vec::new();
    let mut snipped_tracks = Vec::new();
    for item in col {
        if let Some((tr, snipped)) = sc_item_to_track(item) {
            if snipped {
                snipped_tracks.push(tr);
            } else {
                full_tracks.push(tr);
            }
        }
    }
    full_tracks.extend(snipped_tracks);
    full_tracks.truncate(limit.clamp(1, 20));
    if full_tracks.is_empty() {
        return Err(anyhow!("No playable SoundCloud tracks found for \"{query}\""));
    }
    Ok(full_tracks)
}

async fn resolve_sc_transcoding_url(transcode_url: &str) -> Result<String> {
    let root = sc_api_get_json(transcode_url).await?;
    root.get("url")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("http"))
        .map(str::to_string)
        .ok_or_else(|| anyhow!("SoundCloud transcoding returned no stream URL"))
}

async fn resolve_soundcloud_track_stream(permalink_url: &str) -> Result<Track> {
    let encoded: String = url::form_urlencoded::byte_serialize(permalink_url.as_bytes()).collect();
    let root = sc_api_get_json(&format!(
        "https://api-v2.soundcloud.com/resolve?url={encoded}"
    ))
    .await?;
    let (mut tr, _) = sc_item_to_track(&root)
        .ok_or_else(|| anyhow!("SoundCloud track has no unencrypted stream"))?;
    let turl = tr
        .stream_url
        .as_deref()
        .and_then(|u| u.strip_prefix(SC_TRANSCODE_PREFIX))
        .ok_or_else(|| anyhow!("missing sc transcode"))?
        .to_string();
    tr.stream_url = Some(resolve_sc_transcoding_url(&turl).await?);
    Ok(tr)
}

/// Pure-Rust SoundCloud URL resolver (supports single tracks AND playlists/sets!).
pub async fn resolve_soundcloud_url(url: &str) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(url.as_bytes()).collect();
    let root = sc_api_get_json(&format!(
        "https://api-v2.soundcloud.com/resolve?url={encoded}"
    ))
    .await?;
    let kind = root.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "track" {
        if let Some((tr, _)) = sc_item_to_track(&root) {
            return Ok(vec![tr]);
        }
        return Err(anyhow!("SoundCloud track is not streamable without Go+"));
    }
    if kind == "playlist" {
        let mut tracks = Vec::new();
        let mut missing_ids = Vec::new();
        if let Some(arr) = root.get("tracks").and_then(|v| v.as_array()) {
            for item in arr.iter().take(40) {
                if let Some((tr, _)) = sc_item_to_track(item) {
                    tracks.push(tr);
                } else if let Some(id) = item.get("id").and_then(|v| v.as_u64()) {
                    missing_ids.push(id.to_string());
                }
            }
        }
        if !missing_ids.is_empty() && tracks.len() < 30 {
            let ids_csv = missing_ids.into_iter().take(25).collect::<Vec<_>>().join(",");
            if let Ok(extra) = sc_api_get_json(&format!(
                "https://api-v2.soundcloud.com/tracks?ids={ids_csv}"
            ))
            .await
            {
                if let Some(arr) = extra.as_array() {
                    for item in arr {
                        if let Some((tr, _)) = sc_item_to_track(item) {
                            tracks.push(tr);
                        }
                    }
                }
            }
        }
        if !tracks.is_empty() {
            return Ok(tracks);
        }
    }
    Err(anyhow!("No playable tracks in SoundCloud URL"))
}

fn norm_tokens(s: &str) -> Vec<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_string)
        .collect()
}

pub(crate) fn score_cross_source_match(
    target_title: &str,
    target_artist: &str,
    target_dur: Option<u32>,
    cand_title: &str,
    cand_artist: &str,
    cand_dur: Option<u32>,
) -> i32 {
    let t_title = norm_tokens(target_title);
    let t_artist = norm_tokens(primary_artist_name(target_artist));
    let c_all: HashSet<String> = norm_tokens(&format!("{cand_title} {cand_artist}"))
        .into_iter()
        .collect();
    if t_title.is_empty() || c_all.is_empty() {
        return -1000;
    }
    let title_hits = t_title.iter().filter(|w| c_all.contains(*w)).count();
    if title_hits == 0 {
        return -1000;
    }
    let mut score = ((title_hits * 120) / t_title.len()) as i32;
    if !t_artist.is_empty() {
        let art_hits = t_artist.iter().filter(|w| c_all.contains(*w)).count();
        score += ((art_hits * 90) / t_artist.len()) as i32;
    }

    // Duration proximity reward / huge mismatch penalty
    if let (Some(td), Some(cd)) = (target_dur.filter(|&d| d >= 40), cand_dur) {
        let diff = td.abs_diff(cd);
        if diff <= 8 {
            score += 80;
        } else if diff <= 25 {
            score += 40;
        } else if cd < 45 {
            score -= 180; // likely 30s snippet
        } else if diff > 120 {
            score -= 60;
        }
    }

    // Penalize unofficial remixes/slowed edits unless requested in target title
    let target_low = target_title.to_ascii_lowercase();
    let cand_low = cand_title.to_ascii_lowercase();
    for bad in ["slowed", "reverb", "sped up", "nightcore", "karaoke", "8d", "remix", "cover"] {
        if cand_low.contains(bad) && !target_low.contains(bad) {
            score -= 45;
        }
    }
    score
}

/// Searches SoundCloud for an exact un-snipped full-length match of `(title, artist)` and
/// immediately resolves its fresh signed HLS/progressive stream URL (~200ms total, 0 `yt-dlp`).
pub async fn find_best_soundcloud_full_match(
    title: &str,
    artist: &str,
    target_dur: Option<u32>,
) -> Result<Track> {
    let query = clean_search_query(artist, title);
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let root = sc_api_get_json(&format!(
        "https://api-v2.soundcloud.com/search/tracks?q={encoded}&limit=10"
    ))
    .await?;
    let col = root
        .get("collection")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("no SoundCloud candidates"))?;

    let mut ranked: Vec<(i32, Track)> = Vec::new();
    for item in col {
        let Some((tr, snipped)) = sc_item_to_track(item) else {
            continue;
        };
        if snipped {
            continue;
        }
        let sc = score_cross_source_match(
            title,
            artist,
            target_dur,
            &tr.title,
            &tr.artist,
            tr.duration_secs,
        );
        if sc >= 80 {
            ranked.push((sc, tr));
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, mut cand) in ranked.into_iter().take(2) {
        if let Some(turl) = cand
            .stream_url
            .as_deref()
            .and_then(|u| u.strip_prefix(SC_TRANSCODE_PREFIX))
            .map(str::to_string)
        {
            if let Ok(signed) = resolve_sc_transcoding_url(&turl).await {
                cand.stream_url = Some(signed);
                return Ok(cand);
            }
        }
    }
    Err(anyhow!("no matching un-snipped SoundCloud track"))
}

// ---------------------------------------------------------------------------
// Pure-Rust Deezer Engine (`api.deezer.com`)
// ---------------------------------------------------------------------------

fn deezer_item_to_track(item: &serde_json::Value) -> Option<Track> {
    let id = item.get("id")?.as_u64()?;
    let title = item.get("title")?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let artist = item
        .pointer("/artist/name")
        .and_then(|v| v.as_str())
        .unwrap_or("Deezer")
        .trim();
    let album = item
        .pointer("/album/title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let artist_display = match album {
        Some(al) if !al.eq_ignore_ascii_case(title) => format!("{artist} · {al}"),
        _ => artist.to_string(),
    };
    let cover_url = item
        .pointer("/album/cover_medium")
        .or_else(|| item.pointer("/album/cover_big"))
        .or_else(|| item.pointer("/album/cover"))
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())
        .map(str::to_string);
    let dur = item.get("duration").and_then(|v| v.as_u64()).map(|d| d as u32);
    let link = item
        .get("link")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://www.deezer.com/track/{id}"));
    let preview = item
        .get("preview")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("http"))
        .map(str::to_string);

    Some(Track {
        id: format!("dz:{id}"),
        title: title.to_string(),
        artist: artist_display,
        source: TrackSourceKind::Deezer,
        origin_url: link,
        stream_url: None,
        duration_secs: dur,
        is_live: false,
        cover_url,
        accent_rgb: Some(TrackSourceKind::Deezer.accent_hex()),
        waveform: Vec::new(),
        preview_url: preview,
        http_headers: Vec::new(),
    })
}

/// Pure-Rust Deezer catalog search (~100ms, official albums & crisp covers).
pub async fn search_deezer_tracks(query: &str, limit: usize) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = format!(
        "https://api.deezer.com/search?q={encoded}&limit={}",
        limit.clamp(1, 20)
    );
    let root: serde_json::Value = stream::shared_http_client()
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Deezer search request failed")?
        .error_for_status()?
        .json()
        .await?;
    let tracks: Vec<Track> = root
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(deezer_item_to_track)
        .collect();
    if tracks.is_empty() {
        return Err(anyhow!("No Deezer tracks found for \"{query}\""));
    }
    Ok(tracks)
}

/// Pure-Rust Deezer URL loader (`deezer.com/{track|album|playlist}/{id}`).
pub async fn resolve_deezer_url(url: &str) -> Result<Vec<Track>> {
    let parsed = url::Url::parse(url).context("invalid Deezer URL")?;
    let segs: Vec<&str> = parsed.path_segments().map(|s| s.collect()).unwrap_or_default();
    let pos = segs
        .iter()
        .position(|&s| s == "track" || s == "album" || s == "playlist")
        .ok_or_else(|| anyhow!("Unsupported Deezer URL (expected track, album, or playlist)"))?;
    let kind = segs[pos];
    let id = segs
        .get(pos + 1)
        .copied()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| anyhow!("Missing Deezer ID"))?;

    let api_url = format!("https://api.deezer.com/{kind}/{id}");
    let root: serde_json::Value = stream::shared_http_client()
        .get(&api_url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    if kind == "track" {
        if let Some(tr) = deezer_item_to_track(&root) {
            return Ok(vec![tr]);
        }
        return Err(anyhow!("Deezer track unavailable"));
    }
    let album_cover = root
        .get("cover_medium")
        .or_else(|| root.get("picture_medium"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let tracks: Vec<Track> = root
        .pointer("/tracks/data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .take(40)
        .filter_map(|it| {
            let mut tr = deezer_item_to_track(it)?;
            if tr.cover_url.is_none() {
                tr.cover_url = album_cover.clone();
            }
            Some(tr)
        })
        .collect();
    if tracks.is_empty() {
        return Err(anyhow!("Deezer {kind} is empty"));
    }
    Ok(tracks)
}

// ---------------------------------------------------------------------------
// Pure-Rust Audius Engine (`api.audius.co` — direct 320kbps MP3 streaming!)
// ---------------------------------------------------------------------------

fn audius_item_to_track(item: &serde_json::Value) -> Option<Track> {
    let id = item.get("id")?.as_str()?.trim();
    let title = item.get("title")?.as_str()?.trim();
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let artist = item
        .pointer("/user/name")
        .or_else(|| item.pointer("/user/handle"))
        .and_then(|v| v.as_str())
        .unwrap_or("Audius")
        .trim();
    let dur = item.get("duration").and_then(|v| v.as_u64()).map(|d| d as u32);
    let cover = item
        .pointer("/artwork/480x480")
        .or_else(|| item.pointer("/artwork/150x150"))
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())
        .map(str::to_string);
    let perm = item
        .get("permalink")
        .and_then(|v| v.as_str())
        .map(|p| format!("https://audius.co{p}"))
        .unwrap_or_else(|| format!("https://audius.co/tracks/{id}"));

    Some(Track {
        id: format!("aud:{id}"),
        title: title.to_string(),
        artist: artist.to_string(),
        source: TrackSourceKind::Audius,
        origin_url: perm,
        stream_url: Some(format!("https://api.audius.co/v1/tracks/{id}/stream")),
        duration_secs: dur,
        is_live: false,
        cover_url: cover,
        accent_rgb: Some(TrackSourceKind::Audius.accent_hex()),
        waveform: Vec::new(),
        preview_url: None,
        http_headers: Vec::new(),
    })
}

pub async fn search_audius_tracks(query: &str, limit: usize) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = format!(
        "https://api.audius.co/v1/tracks/search?query={encoded}&limit={}",
        limit.clamp(1, 20)
    );
    let root: serde_json::Value = stream::shared_http_client()
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Audius search failed")?
        .error_for_status()?
        .json()
        .await?;
    let tracks: Vec<Track> = root
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(audius_item_to_track)
        .collect();
    if tracks.is_empty() {
        return Err(anyhow!("No Audius tracks found for \"{query}\""));
    }
    Ok(tracks)
}

pub async fn resolve_audius_url(url: &str) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(url.as_bytes()).collect();
    let root: serde_json::Value = stream::shared_http_client()
        .get(&format!("https://api.audius.co/v1/resolve?url={encoded}"))
        .timeout(Duration::from_secs(8))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if let Some(data) = root.get("data") {
        if let Some(tr) = audius_item_to_track(data) {
            return Ok(vec![tr]);
        }
    }
    Err(anyhow!("Could not resolve Audius track URL"))
}

// ---------------------------------------------------------------------------
// Pure-Rust Apple Music / iTunes Catalog (`itunes.apple.com`)
// ---------------------------------------------------------------------------

pub async fn search_apple_music_tracks(query: &str, limit: usize) -> Result<Vec<Track>> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = format!(
        "https://itunes.apple.com/search?term={encoded}&media=music&entity=song&limit={}",
        limit.clamp(1, 20)
    );
    let root: serde_json::Value = stream::shared_http_client()
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Apple Music search failed")?
        .error_for_status()?
        .json()
        .await?;
    let mut tracks = Vec::new();
    for item in root
        .get("results")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let Some(id) = item.get("trackId").and_then(|v| v.as_u64()) else {
            continue;
        };
        let title = item
            .get("trackName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if title.is_empty() {
            continue;
        }
        let artist = item
            .get("artistName")
            .and_then(|v| v.as_str())
            .unwrap_or("Apple Music")
            .trim();
        let album = item
            .get("collectionName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let artist_display = match album {
            Some(al) if !al.eq_ignore_ascii_case(title) => format!("{artist} · {al}"),
            _ => artist.to_string(),
        };
        let cover = item
            .get("artworkUrl100")
            .and_then(|v| v.as_str())
            .map(|u| u.replace("100x100bb", "300x300bb"));
        let dur = item
            .get("trackTimeMillis")
            .and_then(|v| v.as_u64())
            .map(|ms| (ms / 1000) as u32);
        let preview = item
            .get("previewUrl")
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("http"))
            .map(str::to_string);
        let origin = item
            .get("trackViewUrl")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://music.apple.com/song/{id}"));
        tracks.push(Track {
            id: format!("am:{id}"),
            title: title.to_string(),
            artist: artist_display,
            source: TrackSourceKind::AppleMusic,
            origin_url: origin,
            stream_url: None,
            duration_secs: dur,
            is_live: false,
            cover_url: cover,
            accent_rgb: Some(TrackSourceKind::AppleMusic.accent_hex()),
            waveform: Vec::new(),
            preview_url: preview,
            http_headers: Vec::new(),
        });
    }
    if tracks.is_empty() {
        return Err(anyhow!("No Apple Music songs found for \"{query}\""));
    }
    Ok(tracks)
}

// ---------------------------------------------------------------------------
// Local files & Direct HTTP/Icecast Radio
// ---------------------------------------------------------------------------

fn expand_home(input: &str) -> PathBuf {
    if let Some(rest) = input.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(input)
}

fn scan_local_path(path: &Path) -> Result<Vec<Track>> {
    let mut files = Vec::new();
    if path.is_file() {
        if is_supported_audio(path) {
            files.push(path.to_path_buf());
        }
    } else if path.is_dir() {
        for entry in std::fs::read_dir(path)?.flatten() {
            let p = entry.path();
            if p.is_file() && is_supported_audio(&p) {
                files.push(p);
            }
        }
        files.sort();
    }
    Ok(files
        .into_iter()
        .map(|p| {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Local Track")
                .to_string();
            let full = p.to_string_lossy().to_string();
            Track {
                id: format!("file:{}", stream::cache_key_for_url(&full)),
                title: stem,
                artist: "Local Audio".into(),
                source: TrackSourceKind::LocalFile,
                origin_url: full.clone(),
                stream_url: Some(full),
                duration_secs: None,
                is_live: false,
                cover_url: None,
                accent_rgb: Some(accent_from_str(&p.to_string_lossy())),
                waveform: Vec::new(),
                preview_url: None,
                http_headers: Vec::new(),
            }
        })
        .collect())
}

fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|ok| ok.eq_ignore_ascii_case(e)))
}

async fn resolve_direct_url(url: &str) -> Result<Track> {
    let parsed = url::Url::parse(url).context("invalid URL")?;
    let lower = parsed.path().to_ascii_lowercase();
    let has_file_ext = AUDIO_EXTS.iter().any(|e| lower.ends_with(&format!(".{e}")));
    let client = stream::shared_http_client();

    let mut is_live = !has_file_ext;
    let mut station_name = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| parsed.host_str().unwrap_or("Stream"))
        .to_string();

    if let Ok(resp) = client.head(url).timeout(Duration::from_secs(6)).send().await {
        if let Some(icy) = resp.headers().get("icy-name").and_then(|v| v.to_str().ok()) {
            if !icy.trim().is_empty() {
                station_name = icy.trim().to_string();
                is_live = true;
            }
        }
        if resp.headers().get(reqwest::header::CONTENT_LENGTH).is_some() && has_file_ext {
            is_live = false;
        }
    }

    let source = if is_live {
        TrackSourceKind::Radio
    } else {
        TrackSourceKind::DirectUrl
    };
    Ok(Track {
        id: format!("url:{}", stream::cache_key_for_url(url)),
        title: station_name,
        artist: parsed.host_str().unwrap_or("Stream").to_string(),
        source,
        origin_url: url.to_string(),
        stream_url: Some(url.to_string()),
        duration_secs: None,
        is_live,
        cover_url: None,
        accent_rgb: Some(accent_from_str(url)),
        waveform: Vec::new(),
        preview_url: None,
        http_headers: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Pure-Rust Spotify Track / Album / Playlist URL Resolver (oEmbed + Embed)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct SpotifyOEmbed {
    title: String,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

async fn resolve_spotify_url(url: &str) -> Result<Vec<Track>> {
    let client = stream::shared_http_client();

    if url.contains("/playlist/") || url.contains("/album/") {
        if let Ok(tracks) = fetch_spotify_embed_collection(client, url).await {
            if !tracks.is_empty() {
                return Ok(tracks);
            }
        }
    }

    let oembed_url = format!(
        "https://open.spotify.com/oembed?url={}",
        url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
    );
    let oe: SpotifyOEmbed = client
        .get(&oembed_url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Spotify oEmbed request failed")?
        .error_for_status()
        .context("Spotify URL not found")?
        .json()
        .await
        .context("parse Spotify oEmbed")?;

    let mut artist = String::new();
    if let Ok(resp) = client.get(url).timeout(Duration::from_secs(6)).send().await {
        if let Ok(html) = resp.text().await {
            if let Some(desc) = extract_meta_content(&html, "og:description") {
                if let Some(first) = desc.split('·').next() {
                    let cleaned = first.trim();
                    if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("listen to") {
                        artist = cleaned.to_string();
                    }
                }
            }
        }
    }

    Ok(vec![Track {
        id: format!("sp:{}", stream::cache_key_for_url(url)),
        title: oe.title,
        artist: if artist.is_empty() {
            "Spotify".into()
        } else {
            artist
        },
        source: TrackSourceKind::Spotify,
        origin_url: url.to_string(),
        stream_url: None,
        duration_secs: None,
        is_live: false,
        cover_url: oe.thumbnail_url,
        accent_rgb: Some(TrackSourceKind::Spotify.accent_hex()),
        waveform: Vec::new(),
        preview_url: None,
        http_headers: Vec::new(),
    }])
}

async fn fetch_spotify_embed_collection(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<Track>> {
    let parsed = url::Url::parse(url)?;
    let segs: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.collect())
        .unwrap_or_default();
    let idx = segs
        .iter()
        .position(|&s| s == "playlist" || s == "album")
        .ok_or_else(|| anyhow!("not a spotify collection"))?;
    let kind = segs[idx];
    let id = segs
        .get(idx + 1)
        .copied()
        .ok_or_else(|| anyhow!("missing spotify id"))?;
    let embed_url = format!("https://open.spotify.com/embed/{kind}/{id}");
    let html = client
        .get(&embed_url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?
        .text()
        .await?;

    let marker = "id=\"__NEXT_DATA__\"";
    let start_tag = html
        .find(marker)
        .ok_or_else(|| anyhow!("embed payload unavailable"))?;
    let json_start = html[start_tag..]
        .find('>')
        .map(|i| start_tag + i + 1)
        .ok_or_else(|| anyhow!("malformed spotify embed script tag"))?;
    let json_end = html[json_start..]
        .find("</script>")
        .map(|i| json_start + i)
        .ok_or_else(|| anyhow!("unterminated spotify embed script"))?;
    let root: serde_json::Value = serde_json::from_str(&html[json_start..json_end])?;
    let list = root
        .pointer("/props/pageProps/state/data/entity/trackList")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("no trackList in embed"))?;

    let mut out = Vec::new();
    for item in list.iter().take(40) {
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if title.is_empty() {
            continue;
        }
        let artist = item
            .get("subtitle")
            .and_then(|v| v.as_str())
            .unwrap_or("Spotify")
            .trim();
        let dur_ms = item.get("duration").and_then(|v| v.as_u64());
        let uri = item.get("uri").and_then(|v| v.as_str()).unwrap_or(url);
        let preview = item
            .get("audioPreview")
            .and_then(|p| p.get("url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        out.push(Track {
            id: format!("sp:{}", stream::cache_key_for_url(&format!("{uri}:{title}"))),
            title: title.to_string(),
            artist: artist.to_string(),
            source: TrackSourceKind::Spotify,
            origin_url: uri.to_string(),
            stream_url: None,
            duration_secs: dur_ms.map(|ms| (ms / 1000) as u32),
            is_live: false,
            cover_url: None,
            accent_rgb: Some(TrackSourceKind::Spotify.accent_hex()),
            waveform: Vec::new(),
            preview_url: preview,
            http_headers: Vec::new(),
        });
    }
    Ok(out)
}

fn extract_meta_content(html: &str, property: &str) -> Option<String> {
    let needle = format!("property=\"{property}\"");
    let idx = html.find(&needle)?;
    let tail = &html[idx..html.len().min(idx + 400)];
    let c_idx = tail.find("content=\"")? + 9;
    let rest = &tail[c_idx..];
    let end = rest.find('"')?;
    Some(html_unescape(&rest[..end]))
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

// ---------------------------------------------------------------------------
// Pure-Rust YouTube Music Innertube (`WEB_REMIX`)
// ---------------------------------------------------------------------------

async fn post_ytm_innertube(endpoint: &str, payload: serde_json::Value) -> Result<serde_json::Value> {
    let mut body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250101.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    if let (Some(dst), Some(src)) = (body.as_object_mut(), payload.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let resp = stream::shared_http_client()
        .post(&url)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .timeout(Duration::from_secs(8))
        .json(&body)
        .send()
        .await
        .context("YouTube Music API request failed")?;
    if !resp.status().is_success() {
        return Err(anyhow!("YouTube Music API HTTP {}", resp.status()));
    }
    resp.json::<serde_json::Value>()
        .await
        .context("parse YouTube Music JSON")
}

pub fn upgrade_ytm_thumb(url: &str, size: u32) -> String {
    if url.contains("=w") && (url.contains("googleusercontent.com") || url.contains("ggpht.com")) {
        if let Some((base, _)) = url.split_once("=w") {
            return format!("{base}=w{size}-h{size}-l90-rj");
        }
    }
    url.to_string()
}

fn parse_duration_text(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let m: u32 = parts[0].trim().parse().ok()?;
            let sec: u32 = parts[1].trim().parse().ok()?;
            Some(m.saturating_mul(60).saturating_add(sec))
        }
        3 => {
            let h: u32 = parts[0].trim().parse().ok()?;
            let m: u32 = parts[1].trim().parse().ok()?;
            let sec: u32 = parts[2].trim().parse().ok()?;
            Some(
                h.saturating_mul(3600)
                    .saturating_add(m.saturating_mul(60))
                    .saturating_add(sec),
            )
        }
        _ => None,
    }
}

fn join_runs_text(val: &serde_json::Value) -> String {
    let Some(runs) = val.get("runs").and_then(|r| r.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(|v| v.as_str()) {
            out.push_str(t);
        }
    }
    out.trim().to_string()
}

fn pick_best_thumb(thumbs: Option<&Vec<serde_json::Value>>, target_px: u32) -> Option<String> {
    let url = thumbs?
        .last()
        .and_then(|t| t.get("url"))
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())?;
    Some(upgrade_ytm_thumb(url, target_px))
}

fn walk_ytm_responsive_items(
    node: &serde_json::Value,
    out: &mut Vec<Track>,
    limit: usize,
    source: TrackSourceKind,
) {
    if out.len() >= limit {
        return;
    }
    match node {
        serde_json::Value::Object(map) => {
            if let Some(it) = map.get("musicResponsiveListItemRenderer") {
                let vid = it
                    .pointer("/playlistItemData/videoId")
                    .and_then(|v| v.as_str())
                    .or_else(|| {
                        it.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                            .and_then(|v| v.as_str())
                    });
                if let Some(video_id) = vid.filter(|v| !v.is_empty()) {
                    let cols = it.get("flexColumns").and_then(|c| c.as_array());
                    let title = cols
                        .and_then(|c| c.first())
                        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
                        .map(join_runs_text)
                        .unwrap_or_default();
                    let sub_raw = cols
                        .and_then(|c| c.get(1))
                        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
                        .map(join_runs_text)
                        .unwrap_or_default();
                    let fixed_dur = it
                        .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
                        .map(join_runs_text)
                        .and_then(|s| parse_duration_text(&s));

                    if !title.is_empty() {
                        let parts: Vec<&str> = sub_raw
                            .split('•')
                            .map(str::trim)
                            .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("song"))
                            .collect();
                        let mut dur = fixed_dur;
                        let artist_album = if dur.is_none()
                            && parts.last().and_then(|p| parse_duration_text(p)).is_some()
                        {
                            dur = parts.last().and_then(|p| parse_duration_text(p));
                            parts[..parts.len().saturating_sub(1)].join(" · ")
                        } else {
                            parts.join(" · ")
                        };
                        let thumbs = it
                            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                            .and_then(|t| t.as_array());
                        let cover_url = pick_best_thumb(thumbs, 544);
                        let id = format!("ytm:{video_id}");
                        if !out.iter().any(|t| t.id == id) {
                            out.push(Track {
                                id,
                                title,
                                artist: if artist_album.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist_album
                                },
                                source,
                                origin_url: format!("https://music.youtube.com/watch?v={video_id}"),
                                stream_url: None,
                                duration_secs: dur,
                                is_live: false,
                                cover_url,
                                accent_rgb: Some(source.accent_hex()),
                                waveform: Vec::new(),
                                preview_url: None,
                                http_headers: Vec::new(),
                            });
                        }
                    }
                }
            }
            for v in map.values() {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_responsive_items(v, out, limit, source);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_responsive_items(v, out, limit, source);
            }
        }
        _ => {}
    }
}

pub(crate) fn parse_ytm_search_songs(root: &serde_json::Value, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    walk_ytm_responsive_items(root, &mut out, limit, TrackSourceKind::YouTubeMusic);
    out
}

pub async fn search_ytm_songs(query: &str, limit: usize) -> Result<Vec<Track>> {
    let root = post_ytm_innertube(
        "search",
        serde_json::json!({
            "query": query,
            "params": YTM_SONGS_PARAMS
        }),
    )
    .await?;
    let songs = parse_ytm_search_songs(&root, limit.clamp(1, 20));
    if songs.is_empty() {
        return Err(anyhow!("No YouTube Music songs found for \"{query}\""));
    }
    Ok(songs)
}

pub fn extract_playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "list" && !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    None
}

pub fn extract_video_id_from_track(track: &Track) -> Option<String> {
    if let Some(id) = track
        .id
        .strip_prefix("ytm:")
        .or_else(|| track.id.strip_prefix("yt:"))
    {
        if id.len() == 11 {
            return Some(id.to_string());
        }
    }
    let parsed = url::Url::parse(&track.origin_url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "v" && v.len() == 11 {
            return Some(v.to_string());
        }
    }
    if parsed.host_str().is_some_and(|h| h.contains("youtu.be")) {
        let seg = parsed.path_segments()?.next()?;
        if seg.len() == 11 {
            return Some(seg.to_string());
        }
    }
    None
}

pub async fn fetch_ytm_playlist(list_id: &str) -> Result<Vec<Track>> {
    let browse_id = if list_id.starts_with("VL") {
        list_id.to_string()
    } else {
        format!("VL{list_id}")
    };
    let root = post_ytm_innertube("browse", serde_json::json!({ "browseId": browse_id })).await?;
    let tracks = parse_ytm_search_songs(&root, 40);
    if tracks.is_empty() {
        return Err(anyhow!("Playlist empty or unavailable"));
    }
    Ok(tracks)
}

fn walk_ytm_autoplay_items(
    node: &serde_json::Value,
    seed_video_id: &str,
    out: &mut Vec<Track>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match node {
        serde_json::Value::Object(map) => {
            if let Some(it) = map.get("playlistPanelVideoRenderer") {
                if let Some(vid) = it.get("videoId").and_then(|v| v.as_str()) {
                    if !vid.is_empty() && vid != seed_video_id {
                        let title = it.get("title").map(join_runs_text).unwrap_or_default();
                        let artist = it
                            .get("shortBylineText")
                            .or_else(|| it.get("longBylineText"))
                            .map(join_runs_text)
                            .unwrap_or_default();
                        let dur = it
                            .get("lengthText")
                            .map(join_runs_text)
                            .and_then(|s| parse_duration_text(&s));
                        let thumbs = it.pointer("/thumbnail/thumbnails").and_then(|t| t.as_array());
                        let cover_url = pick_best_thumb(thumbs, 544);
                        let id = format!("ytm:{vid}");
                        if !title.is_empty() && !out.iter().any(|t| t.id == id) {
                            out.push(Track {
                                id,
                                title,
                                artist: if artist.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist
                                },
                                source: TrackSourceKind::YouTubeMusic,
                                origin_url: format!("https://music.youtube.com/watch?v={vid}"),
                                stream_url: None,
                                duration_secs: dur,
                                is_live: false,
                                cover_url,
                                accent_rgb: Some(TrackSourceKind::YouTubeMusic.accent_hex()),
                                waveform: Vec::new(),
                                preview_url: None,
                                http_headers: Vec::new(),
                            });
                        }
                    }
                }
            }
            for v in map.values() {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_autoplay_items(v, seed_video_id, out, limit);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_autoplay_items(v, seed_video_id, out, limit);
            }
        }
        _ => {}
    }
}

pub(crate) fn parse_ytm_autoplay_tracks(
    root: &serde_json::Value,
    seed_video_id: &str,
    limit: usize,
) -> Vec<Track> {
    let mut out = Vec::new();
    walk_ytm_autoplay_items(root, seed_video_id, &mut out, limit);
    out
}

pub async fn fetch_ytm_autoplay(video_id: &str, limit: usize) -> Result<Vec<Track>> {
    let root = post_ytm_innertube(
        "next",
        serde_json::json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true
        }),
    )
    .await?;
    let tracks = parse_ytm_autoplay_tracks(&root, video_id, limit.clamp(1, 20));
    if tracks.is_empty() {
        return Err(anyhow!("No autoplay recommendations returned"));
    }
    Ok(tracks)
}

// ---------------------------------------------------------------------------
// Fast Bounded `yt-dlp` Helper (strictly for YouTube URLs, with fast SoundCloud failover)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct YtDlpEntry {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    webpage_url: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    is_live: Option<bool>,
    #[serde(default)]
    http_headers: Option<HashMap<String, String>>,
}

struct ExtractedStream {
    stream_url: Option<String>,
    http_headers: Vec<(String, String)>,
    duration_secs: Option<u32>,
    cover_url: Option<String>,
}

async fn extract_ytdlp_stream(origin_url: &str) -> Result<ExtractedStream> {
    let ytdlp = ensure_ytdlp_binary().await?;
    let json = run_ytdlp_json(
        &ytdlp,
        &["--no-playlist", "-f", SYMPHONIA_FORMAT, origin_url],
    )
    .await?;
    let stream_url = json
        .url
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow!("Could not extract audio stream URL"))?;
    let http_headers: Vec<(String, String)> = json
        .http_headers
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| {
            let l = k.to_ascii_lowercase();
            l == "user-agent" || l == "referer" || l == "origin" || l == "cookie"
        })
        .collect();
    Ok(ExtractedStream {
        stream_url: Some(stream_url),
        http_headers,
        duration_secs: json.duration.map(|d| d.round().max(0.0) as u32),
        cover_url: json.thumbnail,
    })
}

async fn resolve_via_ytdlp(url: &str, source: TrackSourceKind) -> Result<Vec<Track>> {
    let ytdlp = ensure_ytdlp_binary().await?;
    let out = run_ytdlp_lines(
        &ytdlp,
        &[
            "--flat-playlist",
            "--dump-json",
            "--no-warnings",
            "--playlist-end",
            "30",
            "-f",
            SYMPHONIA_FORMAT,
            url,
        ],
    )
    .await?;

    let mut tracks = Vec::new();
    for line in out {
        if let Ok(entry) = serde_json::from_str::<YtDlpEntry>(&line) {
            if let Some(track) = ytdlp_entry_to_track(entry, url, source) {
                tracks.push(track);
            }
        }
    }
    if tracks.is_empty() {
        return Err(anyhow!("No playable audio found for URL"));
    }
    Ok(tracks)
}

fn ytdlp_entry_to_track(
    e: YtDlpEntry,
    fallback_url: &str,
    source: TrackSourceKind,
) -> Option<Track> {
    let title = e.title.filter(|t| !t.trim().is_empty())?;
    let artist = e
        .artist
        .or(e.channel)
        .or(e.uploader)
        .unwrap_or_else(|| source.short_badge().to_string());
    let origin = e
        .webpage_url
        .or_else(|| {
            e.id.as_deref().map(|id| match source {
                TrackSourceKind::YouTube => format!("https://www.youtube.com/watch?v={id}"),
                _ => fallback_url.to_string(),
            })
        })
        .unwrap_or_else(|| fallback_url.to_string());
    let stream_url = e.url.filter(|u| {
        u.starts_with("http")
            && !u.contains("youtube.com/watch")
            && !u.contains("soundcloud.com/")
    });
    let http_headers: Vec<(String, String)> = e
        .http_headers
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| {
            let l = k.to_ascii_lowercase();
            l == "user-agent" || l == "referer" || l == "origin" || l == "cookie"
        })
        .collect();
    let id = format!(
        "{}:{}",
        source.short_badge().to_ascii_lowercase(),
        e.id.unwrap_or_else(|| stream::cache_key_for_url(&origin))
    );
    Some(Track {
        id,
        title,
        artist,
        source,
        origin_url: origin,
        stream_url,
        duration_secs: e.duration.map(|d| d.round().max(0.0) as u32),
        is_live: e.is_live.unwrap_or(false),
        cover_url: e.thumbnail,
        accent_rgb: Some(source.accent_hex()),
        waveform: Vec::new(),
        preview_url: None,
        http_headers,
    })
}

fn managed_ytdlp_path() -> PathBuf {
    let bin_name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    crate::config::default_config_dir()
        .join("bin")
        .join(bin_name)
}

async fn download_managed_ytdlp_binary(local_bin: &Path) -> Result<PathBuf> {
    let asset = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    let dl_url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
    if let Some(parent) = local_bin.parent() {
        std::fs::create_dir_all(parent).context("create srv bin dir")?;
    }
    let bytes = stream::shared_http_client()
        .get(&dl_url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("download yt-dlp helper")?
        .error_for_status()
        .context("yt-dlp release HTTP error")?
        .bytes()
        .await?;
    let tmp = local_bin.with_extension("part");
    std::fs::write(&tmp, &bytes).context("write yt-dlp binary")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp, local_bin).context("install yt-dlp binary")?;
    Ok(local_bin.to_path_buf())
}

async fn maybe_refresh_managed_ytdlp(current_bin: &Path) -> Option<PathBuf> {
    static REFRESHED: OnceLock<AtomicBool> = OnceLock::new();
    let flag = REFRESHED.get_or_init(|| AtomicBool::new(false));
    let local_bin = managed_ytdlp_path();
    let is_stale_managed = current_bin == local_bin
        && local_bin
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|age| age > Duration::from_secs(24 * 3600));
    let should_install_fresh = is_stale_managed || current_bin != local_bin;
    if !should_install_fresh || flag.swap(true, Ordering::AcqRel) {
        return None;
    }
    download_managed_ytdlp_binary(&local_bin).await.ok()
}

pub async fn ensure_ytdlp_binary() -> Result<PathBuf> {
    let bin_name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let local_bin = managed_ytdlp_path();
    if local_bin.is_file() {
        return Ok(local_bin);
    }
    if let Some(found) = find_in_path(bin_name) {
        return Ok(found);
    }
    download_managed_ytdlp_binary(&local_bin).await
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

async fn run_ytdlp_json(bin: &Path, args: &[&str]) -> Result<YtDlpEntry> {
    let mut full_args = vec!["--dump-json", "--no-warnings"];
    full_args.extend_from_slice(args);
    let lines = run_ytdlp_lines(bin, &full_args).await?;
    let first = lines
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("yt-dlp returned no output"))?;
    serde_json::from_str(&first).context("parse yt-dlp json")
}

pub(crate) fn is_yt_auth_or_bot_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("sign in to confirm")
        || lower.contains("not a bot")
        || lower.contains("use --cookies")
        || lower.contains("cookies-from-browser")
        || lower.contains("age-restricted")
        || lower.contains("po token")
        || lower.contains("http error 403")
        || lower.contains("confirm your age")
        || lower.contains("login required")
}

fn detect_installed_cookie_browsers() -> Vec<&'static str> {
    // Delegate browser cookie lookup to yt-dlp by browser name only — never inspect
    // user browser profile directories directly from SRV Desktop.
    #[cfg(target_os = "macos")]
    {
        vec!["safari", "chrome", "firefox", "brave", "edge"]
    }
    #[cfg(target_os = "linux")]
    {
        // Prefer Firefox first on Linux (avoids GNOME keyring unlock prompts on Chromium).
        vec!["firefox", "chrome", "brave", "edge"]
    }
    #[cfg(target_os = "windows")]
    {
        vec!["firefox", "edge", "chrome", "brave"]
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        vec!["firefox", "chrome"]
    }
}

fn last_working_cookie_browser() -> &'static Mutex<Option<&'static str>> {
    static WORKING: OnceLock<Mutex<Option<&'static str>>> = OnceLock::new();
    WORKING.get_or_init(|| Mutex::new(None))
}

async fn run_ytdlp_lines(bin: &Path, args: &[&str]) -> Result<Vec<String>> {
    let run_with_cookies = |cookie_browser: Option<&str>, timeout_secs: u64| {
        let extra_args: Vec<String> = match cookie_browser {
            Some(b) => {
                let mut v = Vec::with_capacity(args.len() + 2);
                v.push("--cookies-from-browser".to_string());
                v.push(b.to_string());
                v.extend(args.iter().map(|s| s.to_string()));
                v
            }
            None => args.iter().map(|s| s.to_string()).collect(),
        };
        let bin = bin.to_path_buf();
        async move {
            let mut cmd = tokio::process::Command::new(&bin);
            cmd.args(&extra_args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(target_os = "windows")]
            {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
                .await
                .map_err(|_| (format!("YouTube extractor timed out ({timeout_secs}s)"), String::new()))?
                .map_err(|e| (format!("spawn yt-dlp: {e}"), String::new()))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).into_owned();
                let brief = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("extractor failed")
                    .to_string();
                return Err((brief, err));
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok(stdout
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with('{'))
                .map(str::to_string)
                .collect::<Vec<_>>())
        }
    };

    let mode = cookies_browser_mode();
    let explicit_browser = mode.ytdlp_arg();

    if let Some(browser) = explicit_browser {
        match run_with_cookies(Some(browser), 10).await {
            Ok(lines) => return Ok(lines),
            Err((brief, full_err)) => {
                let low = full_err.to_ascii_lowercase();
                if low.contains("could not find") || low.contains("cookie") {
                    if let Ok(lines) = run_with_cookies(None, 8).await {
                        return Ok(lines);
                    }
                }
                return Err(anyhow!("{brief}"));
            }
        }
    }

    // Fast cookieless first (10s max — never blocks for minutes!)
    let (first_brief, first_full) = match run_with_cookies(None, 10).await {
        Ok(lines) => return Ok(lines),
        Err(e) => e,
    };

    // Bounded Auto cookie fallback: try at most 1 best browser with 7s timeout so SoundCloud
    // failover triggers within seconds instead of stalling `Buffering…` for 2 minutes.
    if mode == CookiesBrowser::Auto && is_yt_auth_or_bot_error(&first_full) {
        let best_browser = last_working_cookie_browser()
            .lock()
            .ok()
            .and_then(|g| *g)
            .or_else(|| detect_installed_cookie_browsers().into_iter().next());
        if let Some(browser) = best_browser {
            if let Ok(lines) = run_with_cookies(Some(browser), 7).await {
                if let Ok(mut g) = last_working_cookie_browser().lock() {
                    *g = Some(browser);
                }
                return Ok(lines);
            }
        }
    }

    Err(anyhow!("{first_brief}"))
}

pub fn accent_from_str(s: &str) -> u32 {
    const PALETTE: &[u32] = &[
        0xF0B45A, 0x34D399, 0x60A5FA, 0xF472B6, 0xFB923C, 0x38BDF8, 0xA78BFA,
    ];
    let mut h: u32 = 2166136261;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16777619);
    }
    PALETTE[(h as usize) % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_unescape_and_meta_extract_work() {
        let html = r#"<meta property="og:description" content="Daft Punk &amp; Pharrell · Song · 2013">"#;
        assert_eq!(
            extract_meta_content(html, "og:description").as_deref(),
            Some("Daft Punk & Pharrell · Song · 2013")
        );
        assert!(is_yt_auth_or_bot_error(
            "ERROR: [youtube] Sign in to confirm you're not a bot. Use --cookies-from-browser"
        ));
        assert!(is_yt_auth_or_bot_error("HTTP Error 403: Forbidden"));
        assert!(!is_yt_auth_or_bot_error(
            "ERROR: Unable to download webpage: Name or service not known"
        ));

        // Multi-source input badge classifier
        assert_eq!(classify_input_badge("dark web").0, "ALL MUSIC");
        assert_eq!(
            classify_input_badge_for_provider("dark web", SearchProvider::SoundCloud).0,
            "SOUNDCLOUD"
        );
        assert_eq!(
            classify_input_badge_for_provider("dark web", SearchProvider::YouTubeMusic).0,
            "YTM SONGS"
        );
        assert_eq!(
            classify_input_badge_for_provider("dark web", SearchProvider::Deezer).0,
            "DEEZER"
        );
        assert_eq!(classify_input_badge("https://youtu.be/dQw4w9WgXcQ").0, "YT VIDEO URL");
        assert_eq!(
            classify_input_badge("https://www.youtube.com/watch?v=dQw4w9WgXcQ").0,
            "YT VIDEO URL"
        );
        assert_eq!(
            classify_input_badge("https://music.youtube.com/playlist?list=PL123").0,
            "YTM PLAYLIST"
        );
        assert_eq!(classify_input_badge("https://open.spotify.com/track/abc").0, "SPOTIFY");
        assert_eq!(classify_input_badge("https://soundcloud.com/a/b").0, "SOUNDCLOUD");
        assert_eq!(classify_input_badge("https://www.deezer.com/track/123").0, "DEEZER");
        assert_eq!(classify_input_badge("https://audius.co/artist/song").0, "AUDIUS");
        assert_eq!(classify_input_badge("~/Music/song.flac").0, "LOCAL FILE");

        assert_eq!(
            extract_sc_client_id(r#"foo={client_id:"wWpjnJprPZHR7iMxKjkXiVEcOEGPrC6t",bar:1}"#)
                .as_deref(),
            Some("wWpjnJprPZHR7iMxKjkXiVEcOEGPrC6t")
        );

        // Cross-source match scoring prefers exact full original over slowed remix
        let orig_score = score_cross_source_match(
            "Onion",
            "FOREVERT · Drknet",
            Some(403),
            "ONION",
            "FOREVERT",
            Some(403),
        );
        let remix_score = score_cross_source_match(
            "Onion",
            "FOREVERT · Drknet",
            Some(403),
            "ONION (Slowed + Reverb Remix)",
            "RandomUser",
            Some(403),
        );
        assert!(orig_score > remix_score + 100);

        assert_eq!(
            upgrade_ytm_thumb("https://lh3.googleusercontent.com/abc=w60-h60-l90-rj", 320),
            "https://lh3.googleusercontent.com/abc=w320-h320-l90-rj"
        );
        assert_eq!(parse_duration_text("3:22"), Some(202));
        assert_eq!(parse_duration_text("1:02:05"), Some(3725));

        let sample_search = serde_json::json!({
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "overlay": {
                        "musicItemThumbnailOverlayRenderer": {
                            "content": {
                                "musicPlayButtonRenderer": {
                                    "playNavigationEndpoint": {
                                        "watchEndpoint": { "videoId": "ASkI1HmRyHU" }
                                    }
                                }
                            }
                        }
                    },
                    "flexColumns": [
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{"text": "Outside"}] } } },
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{"text": "The Weeknd"}, {"text": " • "}, {"text": "Trilogy"}, {"text": " • "}, {"text": "4:21"}] } } }
                    ],
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": {
                                "thumbnails": [{"url": "https://lh3.googleusercontent.com/xyz=w60-h60-l90-rj"}]
                            }
                        }
                    }
                }
            }]
        });
        let parsed = parse_ytm_search_songs(&sample_search, 6);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "ytm:ASkI1HmRyHU");
        assert_eq!(parsed[0].title, "Outside");
        assert_eq!(parsed[0].artist, "The Weeknd · Trilogy");
        assert_eq!(parsed[0].duration_secs, Some(261));
        assert_eq!(parsed[0].source, TrackSourceKind::YouTubeMusic);
        assert_eq!(
            parsed[0].cover_url.as_deref(),
            Some("https://lh3.googleusercontent.com/xyz=w544-h544-l90-rj")
        );

        let sample_next = serde_json::json!({
            "items": [
                { "playlistPanelVideoRenderer": { "videoId": "ASkI1HmRyHU", "title": {"runs": [{"text": "Outside"}]} } },
                { "playlistPanelVideoRenderer": { "videoId": "uG7S7z-m6Z8", "title": {"runs": [{"text": "The Morning"}]}, "shortBylineText": {"runs": [{"text": "The Weeknd"}]}, "lengthText": {"runs": [{"text": "5:15"}]} } }
            ]
        });
        let auto = parse_ytm_autoplay_tracks(&sample_next, "ASkI1HmRyHU", 5);
        assert_eq!(auto.len(), 1);
        assert_eq!(auto[0].id, "ytm:uG7S7z-m6Z8");
        assert_eq!(auto[0].title, "The Morning");
        assert_eq!(auto[0].duration_secs, Some(315));
    }
}
